//! A Rust client's body closes its connection on release whatever a read in
//! progress does afterwards, including when that read's future is dropped without being
//! polled again. The contract suite cannot set this up from outside: it needs a read
//! polled exactly once. And for how long an idle connection is kept, and which one a request
//! after an early answer goes on.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

#[cfg(windows)]
use hoard_core::http::testing::local_over_pipe;
use hoard_core::http::testing::{
    HANG, Route, ScriptedServer, local_over_tcp, local_over_tcp_as_over_a_pipe,
};
use hoard_core::http::{
    HttpClient, HttpHeader, HttpMethod, HttpRequest, ReqwestHttpClient, StreamTimeouts,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn release_closes_even_when_the_waiting_read_is_dropped_unpolled() {
    release_closes_when_the_read_is_dropped_unpolled(Arc::new(ReqwestHttpClient::new())).await;
}

#[tokio::test]
async fn so_does_the_local_endpoints_client() {
    release_closes_when_the_read_is_dropped_unpolled(local_over_tcp()).await;
}

#[cfg(windows)]
#[tokio::test]
async fn so_does_the_local_endpoints_client_over_a_pipe() {
    release_closes_when_the_read_is_dropped_unpolled(local_over_pipe()).await;
}

async fn release_closes_when_the_read_is_dropped_unpolled(client: Arc<dyn HttpClient>) {
    let server = ScriptedServer::start(vec![Route::new("/s").head(200, &[]).hang()])
        .await
        .unwrap();
    let timeouts = StreamTimeouts {
        head: HANG,
        // Long past the hang bound, so that only the release can close the connection.
        idle: HANG * 60,
    };
    let opened = client
        .open(
            HttpRequest::new(HttpMethod::Get, server.url("/s")),
            timeouts,
        )
        .await
        .unwrap();
    let body = Arc::clone(&opened.body);
    {
        let mut read = pin!(body.next_chunk());
        let polled = read.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(
            matches!(polled, Poll::Pending),
            "a silent body's read should wait"
        );
        body.release();
        // The read is dropped here without seeing the release.
    }
    let connection = server.requests()[0].connection;
    server
        .wait_for_close(connection, HANG)
        .await
        .expect("release closes the connection");
    drop(opened);
}

/// The server closes a connection left idle for 30 seconds: one is not kept so long that a
/// request may be written to it just then.
#[tokio::test]
async fn a_connection_is_used_again_for_20_seconds_and_not_after() {
    let clients: [Arc<dyn HttpClient>; 2] = [Arc::new(ReqwestHttpClient::new()), local_over_tcp()];
    for client in clients {
        let server =
            ScriptedServer::start(vec![Route::new("/s").sized(200, 2).chunk("ok").finish()])
                .await
                .unwrap();
        for idle in [0, 19, 21] {
            // Paused only while no request is out, whose limits the clock would jump past. A
            // sleep, and not `advance`: it ends once every task has gone idle, and so after
            // the last connection was given back.
            tokio::time::pause();
            #[allow(
                clippy::disallowed_methods,
                reason = "idle time on the paused clock: the kept connection's limit is what the test checks"
            )]
            tokio::time::sleep(Duration::from_secs(idle)).await;
            tokio::time::resume();
            let request = HttpRequest::new(HttpMethod::Get, server.url("/s"));
            client.send(request, HANG).await.unwrap();
        }
        let on: Vec<u64> = server.requests().iter().map(|r| r.connection).collect();
        assert_eq!(on[0], on[1], "19 seconds after the last request");
        assert_ne!(on[1], on[2], "21 seconds after the last request");
    }
}

#[tokio::test]
async fn the_request_after_an_early_answer_to_a_large_patch_goes_on_a_new_connection() {
    let (listener, url) = over_tcp().await;
    early_answer_leaves_the_connection(Arc::new(ReqwestHttpClient::new()), listener, url).await;
}

#[cfg(unix)]
#[tokio::test]
async fn so_does_the_request_over_a_unix_socket() {
    let dir = SocketDir::new("early");
    let path = dir.0.join("s");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let client = Arc::new(ReqwestHttpClient::unix_socket(&path));
    let url = "http://localhost/api/uploads/1".to_owned();
    early_answer_leaves_the_connection(client, listener, url).await;
}

#[tokio::test]
async fn so_does_the_local_endpoints_client_that_writes_as_to_a_pipe() {
    let (listener, url) = over_tcp().await;
    early_answer_leaves_the_connection(local_over_tcp_as_over_a_pipe(), listener, url).await;
}

async fn over_tcp() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/uploads/1", listener.local_addr().unwrap());
    (listener, url)
}

/// What a test's server listens on.
trait Accept: Send + 'static {
    type Stream: AsyncRead + AsyncWrite + Unpin + Send;
    fn next(&self) -> impl Future<Output = Self::Stream> + Send;
}

impl Accept for TcpListener {
    type Stream = tokio::net::TcpStream;
    async fn next(&self) -> Self::Stream {
        self.accept().await.unwrap().0
    }
}

#[cfg(unix)]
impl Accept for tokio::net::UnixListener {
    type Stream = tokio::net::UnixStream;
    async fn next(&self) -> Self::Stream {
        self.accept().await.unwrap().0
    }
}

/// An upload's bytes, sent as the core sends them.
fn chunk(url: String) -> HttpRequest {
    HttpRequest {
        // Header names are matched without regard to case.
        headers: vec![HttpHeader::new(
            "Content-Type",
            "application/offset+octet-stream",
        )],
        body: b"chunk".to_vec(),
        ..HttpRequest::new(HttpMethod::Patch, url)
    }
}

/// Uploads keep a connection of their own, on which no other request can follow a chunk that
/// was refused (#386).
#[tokio::test]
async fn an_uploads_bytes_have_a_connection_no_other_request_uses() {
    let clients: [Arc<dyn HttpClient>; 2] = [Arc::new(ReqwestHttpClient::new()), local_over_tcp()];
    for client in clients {
        let server = ScriptedServer::start(vec![
            Route::new("/u").sized(200, 2).chunk("ok").finish(),
            Route::new("/s").sized(200, 2).chunk("ok").finish(),
        ])
        .await
        .unwrap();
        let other = HttpRequest::new(HttpMethod::Get, server.url("/s"));
        for request in [chunk(server.url("/u")), other, chunk(server.url("/u"))] {
            client.send(request, HANG).await.unwrap();
        }
        let on: Vec<u64> = server.requests().iter().map(|r| r.connection).collect();
        assert_eq!(on[0], on[2], "the two chunks");
        assert_ne!(on[0], on[1], "a chunk and another request");
    }
}

/// Reads a request's head, and no byte after it.
async fn read_head(stream: &mut (impl AsyncRead + Unpin)) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    String::from_utf8(head).unwrap().to_lowercase()
}

/// The server answers a `PATCH` at a wrong offset before it reads the body, and reads no
/// more: a request written to that connection would be lost (#386).
async fn early_answer_leaves_the_connection(
    client: Arc<dyn HttpClient>,
    listener: impl Accept,
    url: String,
) {
    let serve = tokio::spawn(async move {
        let mut first = listener.next().await;
        let head = read_head(&mut first).await;
        assert!(head.starts_with("patch "), "{head}");
        assert!(head.contains("\r\ncontent-length: 8388608\r\n"), "{head}");
        let refusal = b"HTTP/1.1 409 Conflict\r\ncontent-length: 0\r\n\r\n";
        first.write_all(refusal).await.unwrap();
        let mut second = listener.next().await;
        let head = read_head(&mut second).await;
        assert!(head.starts_with("head "), "{head}");
        let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n";
        second.write_all(answer).await.unwrap();
        (first, second)
    });
    let patch = HttpRequest {
        // Far more than the sockets between them hold.
        body: vec![7; 8 << 20],
        ..chunk(url.clone())
    };
    let refused = client.send(patch, HANG).await.unwrap();
    assert_eq!(refused.head.status, 409);
    let next = client
        .send(HttpRequest::new(HttpMethod::Head, url), HANG)
        .await;
    assert_eq!(next.expect("the next request is not lost").head.status, 200);
    let _held = tokio::time::timeout(HANG, serve)
        .await
        .expect("the server was asked twice")
        .unwrap();
}

/// A new directory for a Unix socket, removed when dropped, so a failing assertion cleans up
/// too.
#[cfg(unix)]
struct SocketDir(std::path::PathBuf);

#[cfg(unix)]
impl SocketDir {
    fn new(name: &str) -> Self {
        let id = std::process::id();
        let dir = std::env::temp_dir().join(format!("hoard-core-uds-{id}-{name}"));
        // A stale directory of an earlier run that was killed.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        SocketDir(dir)
    }
}

#[cfg(unix)]
impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A request reaches a server listening on a Unix socket, whatever host its URL names.
#[cfg(unix)]
#[tokio::test]
async fn a_unix_socket_client_reaches_a_server_on_the_socket() {
    let dir = SocketDir::new("reach");
    let path = dir.0.join("s");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let serve = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut head = vec![0u8; 1024];
        let n = stream.read(&mut head).await.unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
            .await
            .unwrap();
        String::from_utf8_lossy(&head[..n]).into_owned()
    });
    let response = ReqwestHttpClient::unix_socket(&path)
        .send(
            HttpRequest::new(HttpMethod::Get, "http://localhost/api/me"),
            HANG,
        )
        .await
        .unwrap();
    assert_eq!((response.head.status, response.body), (200, b"ok".to_vec()));
    assert!(serve.await.unwrap().starts_with("GET /api/me HTTP/1.1"));
}
