//! A scripted HTTP/1.1 server on loopback, and on Windows on a pipe too. It plays a route's
//! steps over a real socket or pipe and logs what it receives and when the client goes away.

use std::future::Future;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

use super::script::{self, RecordedRequest, Route, ServerState, Step};

/// The largest request head the server reads.
const MAX_HEAD: usize = 64 * 1024;

pub struct ScriptedServer {
    state: Arc<ServerState>,
    port: u16,
    accept: JoinHandle<()>,
    #[cfg(all(windows, feature = "local-pipe"))]
    accept_pipe: JoinHandle<()>,
}

/// The pipe of the scripted server of this process at `port`.
#[cfg(all(windows, feature = "local-pipe"))]
pub(super) fn pipe_name(port: u16) -> std::ffi::OsString {
    let process = std::process::id();
    format!("{}hoard-scripted-{process}-{port}", hoard_pipe::PREFIX).into()
}

impl ScriptedServer {
    /// Starts a server on `127.0.0.1` with a free port. A path with no route answers 404.
    pub async fn start(routes: Vec<Route>) -> io::Result<ScriptedServer> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        #[cfg(all(windows, feature = "local-pipe"))]
        let pipe = hoard_pipe::Listener::first(&pipe_name(port))?;
        let state = Arc::new(ServerState::new(routes));
        script::register(port, &state);
        let accept = tokio::spawn(accept_loop(listener, state.clone()));
        #[cfg(all(windows, feature = "local-pipe"))]
        let accept_pipe = tokio::spawn(accept_pipe_loop(pipe, state.clone()));
        Ok(ScriptedServer {
            state,
            port,
            accept,
            #[cfg(all(windows, feature = "local-pipe"))]
            accept_pipe,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The URL of a path on this server, such as `/stream?from=3`.
    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// Every request received so far, in order.
    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.state.read(|log| log.requests.clone())
    }

    pub async fn wait_for_requests(
        &self,
        count: usize,
        within: Duration,
    ) -> Result<Vec<RecordedRequest>, String> {
        self.state
            .wait_within(within, &format!("request {count}"), |log| {
                (log.requests.len() >= count).then(|| log.requests.clone())
            })
            .await
    }

    pub async fn wait_for_gate(&self, gate: u32, within: Duration) -> Result<(), String> {
        self.state
            .wait_within(within, &format!("reaching gate {gate}"), |log| {
                ServerState::gate_reached(log, gate).then_some(())
            })
            .await
    }

    pub fn open_gate(&self, gate: u32) {
        self.state.open_gate(gate);
    }

    /// Waits until the client closes or abandons the connection; returns when it did.
    pub async fn wait_for_close(
        &self,
        connection: u64,
        within: Duration,
    ) -> Result<Instant, String> {
        self.state
            .wait_within(
                within,
                &format!("the client closing connection {connection}"),
                |log| ServerState::closed_at(log, connection),
            )
            .await
    }

    pub fn is_closed(&self, connection: u64) -> bool {
        self.state
            .read(|log| ServerState::closed_at(log, connection).is_some())
    }
}

impl Drop for ScriptedServer {
    fn drop(&mut self) {
        script::unregister(self.port, &self.state);
        self.accept.abort();
        #[cfg(all(windows, feature = "local-pipe"))]
        self.accept_pipe.abort();
    }
}

async fn accept_loop(listener: TcpListener, state: Arc<ServerState>) {
    // Dropped with this task when the server is dropped, which aborts every connection.
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else {
                    // A persistent error such as too many open files would spin.
                    #[allow(clippy::disallowed_methods, reason = "the test server's pause after a failed accept, so a persistent error does not spin")]
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    continue;
                 };
                let connection = state.new_connection();
                connections.spawn(serve(Conn::new(stream), state.clone(), connection));
            }
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
}

/// As [`accept_loop`], for the server's pipe.
#[cfg(all(windows, feature = "local-pipe"))]
async fn accept_pipe_loop(mut listener: hoard_pipe::Listener, state: Arc<ServerState>) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            stream = listener.accept() => {
                let connection = state.new_connection();
                connections.spawn(serve(Conn::new(stream), state.clone(), connection));
            }
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
}

enum Outcome {
    /// The response is done; read the next request.
    Next,
    /// The client went away.
    ClientClosed,
    /// The script closed the connection.
    ServerClosed,
}

async fn serve(mut conn: Conn, state: Arc<ServerState>, connection: u64) {
    loop {
        let request = match conn.read_request(connection).await {
            Ok(Some(request)) => request,
            Ok(None) | Err(_) => {
                state.mark_closed(connection);
                return;
            }
        };
        let steps = state.steps_for(&request.target);
        let head_only = request.method == "HEAD";
        let accepts_gzip = request
            .header_values("accept-encoding")
            .any(|v| v.split(',').any(|e| e.trim().starts_with("gzip")));
        state.record(request);
        match play(&mut conn, &state, &steps, head_only, accepts_gzip).await {
            Outcome::Next => {}
            Outcome::ClientClosed => {
                state.mark_closed(connection);
                return;
            }
            Outcome::ServerClosed => return,
        }
    }
}

async fn play(
    conn: &mut Conn,
    state: &ServerState,
    steps: &[Step],
    head_only: bool,
    accepts_gzip: bool,
) -> Outcome {
    let mut chunked = false;
    for step in steps {
        let written = match step {
            Step::Head { status, headers } => {
                let sized = headers
                    .iter()
                    .any(|(n, _)| n.eq_ignore_ascii_case("content-length"));
                chunked = !sized && !head_only && *status != 204 && *status != 304;
                let mut head = format!("HTTP/1.1 {status} {}\r\n", reason(*status));
                for (name, value) in headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                if chunked {
                    head.push_str("transfer-encoding: chunked\r\n");
                }
                head.push_str("\r\n");
                conn.write(head.as_bytes()).await
            }
            Step::Chunk(bytes) if bytes.is_empty() || head_only => Ok(()),
            Step::Chunk(bytes) if chunked => {
                let mut frame = format!("{:x}\r\n", bytes.len()).into_bytes();
                frame.extend_from_slice(bytes);
                frame.extend_from_slice(b"\r\n");
                conn.write(&frame).await
            }
            Step::Chunk(bytes) => conn.write(bytes).await,
            Step::Finish if chunked => conn.write(b"0\r\n\r\n").await,
            Step::Finish => Ok(()),
            #[allow(
                clippy::disallowed_methods,
                reason = "a scripted Step::Wait: the delay a time-limit case asks of the test server"
            )]
            Step::Wait(duration) => {
                if conn.until_closed(tokio::time::sleep(*duration)).await {
                    return Outcome::ClientClosed;
                }
                Ok(())
            }
            Step::Gate(gate) => {
                state.reach_gate(*gate);
                if conn.until_closed(state.gate_opened(*gate)).await {
                    return Outcome::ClientClosed;
                }
                Ok(())
            }
            Step::Drop => {
                conn.close().await;
                return Outcome::ServerClosed;
            }
            Step::Hang => {
                conn.until_closed(std::future::pending::<()>()).await;
                return Outcome::ClientClosed;
            }
            Step::Encoded { identity, gzip } => {
                let (encoding, body) = if accepts_gzip {
                    ("content-encoding: gzip\r\n", gzip)
                } else {
                    ("", identity)
                };
                let mut response = format!(
                    "HTTP/1.1 200 OK\r\n{encoding}content-length: {}\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                if !head_only {
                    response.extend_from_slice(body);
                }
                conn.write(&response).await
            }
        };
        if written.is_err() {
            return Outcome::ClientClosed;
        }
    }
    Outcome::Next
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        404 => "Not Found",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<S: AsyncRead + AsyncWrite + Send + Unpin> Stream for S {}

/// A connection, with what has been read from it and not yet parsed.
struct Conn {
    stream: Box<dyn Stream>,
    pending: Vec<u8>,
}

impl Conn {
    fn new(stream: impl Stream + 'static) -> Self {
        Conn {
            stream: Box::new(stream),
            pending: Vec::new(),
        }
    }

    async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes).await?;
        self.stream.flush().await
    }

    async fn close(&mut self) {
        let _ = self.stream.shutdown().await;
    }

    /// Reads more into `pending`. False once the client has closed.
    async fn fill(&mut self) -> bool {
        let mut buf = [0u8; 16 * 1024];
        match self.stream.read(&mut buf).await {
            Ok(0) | Err(_) => false,
            Ok(n) => {
                self.pending.extend_from_slice(&buf[..n]);
                true
            }
        }
    }

    /// Runs `work` while watching the connection. True if the client closed it first.
    async fn until_closed(&mut self, work: impl Future<Output = ()>) -> bool {
        tokio::pin!(work);
        loop {
            tokio::select! {
                _ = &mut work => return false,
                open = self.fill() => if !open { return true },
            }
        }
    }

    /// The next request, or `None` if the client closed the connection between requests.
    async fn read_request(&mut self, connection: u64) -> io::Result<Option<RecordedRequest>> {
        let head_end = loop {
            if let Some(i) = find(&self.pending, b"\r\n\r\n") {
                break i;
            }
            if self.pending.len() > MAX_HEAD {
                return Err(invalid("request head too large"));
            }
            if !self.fill().await {
                return if self.pending.is_empty() {
                    Ok(None)
                } else {
                    Err(invalid("closed inside a request head"))
                };
            }
        };
        let head = String::from_utf8(self.pending[..head_end].to_vec())
            .map_err(|_| invalid("request head is not UTF-8"))?;
        self.pending.drain(..head_end + 4);
        let mut lines = head.split("\r\n");
        let mut request_line = lines.next().unwrap_or("").split(' ');
        let method = request_line.next().unwrap_or("").to_owned();
        let target = request_line.next().unwrap_or("").to_owned();
        let headers: Vec<(String, String)> = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
            .collect();
        let value = |name: &str| {
            headers
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
        };
        let body = if value("transfer-encoding").is_some_and(|v| v.contains("chunked")) {
            self.read_chunked().await?
        } else {
            let length = value("content-length")
                .map(|v| {
                    v.parse::<usize>()
                        .map_err(|_| invalid("bad content-length"))
                })
                .transpose()?
                .unwrap_or(0);
            self.read_exact(length).await?
        };
        Ok(Some(RecordedRequest {
            method,
            target,
            headers,
            body,
            connection,
        }))
    }

    async fn read_exact(&mut self, length: usize) -> io::Result<Vec<u8>> {
        while self.pending.len() < length {
            if !self.fill().await {
                return Err(invalid("closed inside a request body"));
            }
        }
        Ok(self.pending.drain(..length).collect())
    }

    async fn read_line(&mut self) -> io::Result<String> {
        loop {
            if let Some(i) = find(&self.pending, b"\r\n") {
                let line = String::from_utf8_lossy(&self.pending[..i]).into_owned();
                self.pending.drain(..i + 2);
                return Ok(line);
            }
            if !self.fill().await {
                return Err(invalid("closed inside a chunked body"));
            }
        }
    }

    async fn read_chunked(&mut self) -> io::Result<Vec<u8>> {
        let mut body = Vec::new();
        loop {
            let size = self.read_line().await?;
            let size = size.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size, 16).map_err(|_| invalid("bad chunk size"))?;
            if size == 0 {
                // Trailers, up to the empty line.
                while !self.read_line().await?.is_empty() {}
                return Ok(body);
            }
            body.extend(self.read_exact(size).await?);
            self.read_line().await?;
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}
