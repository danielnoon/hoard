//! How both listeners serve their connections (docs/design/server.md, "Listening"): each
//! with a time limit on a request head, no more than a cap open at once, and every one
//! ended from outside the task that serves it when the listener stops.
//!
//! A listener stops by closing its listening socket, then asks each open connection to
//! finish: an idle one closes at once, one mid-request after its response. A connection
//! that carries an event stream would never finish, so it is ended at once; any still
//! open at the deadline is ended then.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::{AbortHandle, JoinError, JoinSet};

use crate::auth::Peer;

/// How long a client may take to send a request head, counted from when the server
/// starts reading it: from the connection's start, or from the end of the response
/// before on a connection kept alive. A connection that takes longer is closed.
#[doc(hidden)]
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// How many connections a listener holds open at once. At the cap it accepts no more
/// until one ends; those waiting stay in the operating system's queue.
#[doc(hidden)]
pub const MAX_CONNECTIONS: usize = 256;

/// A listener's limits on its connections.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// [`HEADER_READ_TIMEOUT`] unless a test lowers it.
    pub header_read: Duration,
    /// [`MAX_CONNECTIONS`] unless a test lowers it.
    pub max_open: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            header_read: HEADER_READ_TIMEOUT,
            max_open: MAX_CONNECTIONS,
        }
    }
}

/// One connection, as each request on it carries it in its extensions. Public only
/// because the event stream's handler names it.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct ConnectionHandle {
    streaming: Arc<AtomicBool>,
    /// The listener's, shared by all its connections.
    stopping: Arc<AtomicBool>,
}

impl ConnectionHandle {
    /// Marks the connection as carrying an event stream until the returned mark is
    /// dropped: the listener ends a marked connection at once when it stops, rather than
    /// waiting for it to finish. `None` when the listener is stopping already: the
    /// stream is to end at once by itself.
    ///
    /// The handler stores `streaming` then reads `stopping`; the stop stores `stopping`
    /// then reads each `streaming`. Both are sequentially consistent, so at least one
    /// side sees the other's store: the stop ends the connection, or the stream ends.
    pub(crate) fn carries_stream(&self) -> Option<StreamMark> {
        self.streaming.store(true, Ordering::SeqCst);
        let mark = StreamMark(self.streaming.clone());
        (!self.stopping.load(Ordering::SeqCst)).then_some(mark)
    }

    fn is_streaming(&self) -> bool {
        self.streaming.load(Ordering::SeqCst)
    }
}

/// A connection's mark as carrying an event stream, held by the stream. Dropped when the
/// stream ends, so that a request the connection carries next is let finish when the
/// listener stops, as any other is.
#[derive(Debug)]
pub(crate) struct StreamMark(Arc<AtomicBool>);

impl Drop for StreamMark {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Serves `listener` with `router`, every connection as `peer`, until `stop` completes.
/// Then it stops accepting and drops the listener, asks each open connection to finish
/// (hyper's graceful shutdown: an idle one closes at once, one mid-request after its
/// response), ends at once each connection carrying an event stream, and at `deadline`
/// ends every one still open. Returns when all have ended.
///
/// `open` counts the connections open, for tests that wait for the server to have
/// taken theirs.
pub(crate) async fn serve<L>(
    mut listener: L,
    router: Router,
    peer: Peer,
    limits: Limits,
    stop: impl Future<Output = ()> + Send,
    deadline: Duration,
    open: watch::Sender<usize>,
) where
    L: axum::serve::Listener,
{
    let permits = Arc::new(Semaphore::new(limits.max_open));
    let stopping = Arc::new(AtomicBool::new(false));
    let (shutdown, shutting_down) = watch::channel(false);
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_read)
        .keep_alive(true);
    let mut tasks = JoinSet::new();
    let mut handles = HashMap::new();
    let mut stop = std::pin::pin!(stop);
    loop {
        // A permit before accepting: at the cap, the next connection waits in the queue.
        let accepting = async {
            let permit = permits
                .clone()
                .acquire_owned()
                .await
                .expect("the semaphore is never closed");
            let (io, _) = listener.accept().await;
            (permit, io)
        };
        tokio::select! {
            biased;
            () = &mut stop => break,
            Some(joined) = tasks.join_next_with_id() => forget(&mut handles, joined),
            (permit, io) = accepting => {
                let handle = ConnectionHandle {
                    streaming: Arc::default(),
                    stopping: stopping.clone(),
                };
                let connection = connection(
                    builder.clone(),
                    io,
                    router.clone(),
                    peer,
                    handle.clone(),
                    shutting_down.clone(),
                    Open::new(permit, open.clone()),
                );
                let abort = tasks.spawn(connection);
                handles.insert(abort.id(), (abort, handle));
            }
        }
    }
    // Closes the listening socket, so that the port or path is free from here on.
    drop(listener);
    stopping.store(true, Ordering::SeqCst);
    shutdown.send_replace(true);
    for (abort, handle) in handles.values() {
        if handle.is_streaming() {
            abort.abort();
        }
    }
    let drained = async {
        while let Some(joined) = tasks.join_next_with_id().await {
            forget(&mut handles, joined);
        }
    };
    let gave_up = async {
        #[allow(
            clippy::disallowed_methods,
            reason = "the shutdown deadline of a listener"
        )]
        tokio::time::sleep(deadline).await;
    };
    tokio::select! {
        () = drained => {}
        () = gave_up => {
            let ended = tasks.len();
            // Aborting a connection's task drops its socket, which ends it.
            tasks.shutdown().await;
            let listener = match peer {
                Peer::Local => "local socket",
                Peer::Network => "network",
            };
            tracing::warn!(
                "{ended} {listener} connections still open {}s after closing were ended",
                deadline.as_secs_f32()
            );
        }
    }
}

/// Serves one connection until it ends, or until it is told to finish and has.
async fn connection<I>(
    builder: http1::Builder,
    io: I,
    router: Router,
    peer: Peer,
    handle: ConnectionHandle,
    mut shutting_down: watch::Receiver<bool>,
    _open: Open,
) where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let router = TowerToHyperService::new(router);
    let service = hyper::service::service_fn(move |mut request: hyper::Request<Incoming>| {
        request.extensions_mut().insert(ConnectInfo(peer));
        request.extensions_mut().insert(handle.clone());
        hyper::service::Service::call(&router, request)
    });
    let connection = builder.serve_connection(TokioIo::new(io), service);
    let mut connection = std::pin::pin!(connection);
    let served = tokio::select! {
        served = connection.as_mut() => served,
        // A sender dropped without a word is told too.
        () = async {
            let _ = shutting_down.wait_for(|shutting_down| *shutting_down).await;
        } => {
            connection.as_mut().graceful_shutdown();
            connection.await
        }
    };
    if let Err(error) = served {
        // A client that went away, or one too slow with its request head.
        tracing::debug!("a connection ended: {error}");
    }
}

/// Takes an ended connection out of `handles`.
fn forget(
    handles: &mut HashMap<tokio::task::Id, (AbortHandle, ConnectionHandle)>,
    joined: Result<(tokio::task::Id, ()), JoinError>,
) {
    let id = match joined {
        Ok((id, ())) => id,
        Err(error) => {
            if error.is_panic() {
                tracing::error!("serving a connection panicked");
            }
            error.id()
        }
    };
    handles.remove(&id);
}

/// A connection counted open, holding its place under the cap, until it is dropped.
struct Open {
    _permit: OwnedSemaphorePermit,
    count: watch::Sender<usize>,
}

impl Open {
    fn new(permit: OwnedSemaphorePermit, count: watch::Sender<usize>) -> Open {
        count.send_modify(|open| *open += 1);
        Open {
            _permit: permit,
            count,
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.count.send_modify(|open| *open -= 1);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use axum::Extension;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::{mpsc, oneshot};
    use tokio::task::JoinHandle;
    use tokio::time::Instant;

    use super::*;
    use crate::local_endpoint::{self, LocalListener};
    use crate::scratch::Scratch;

    /// Far past every limit here: a bound that turns a hang into a failure.
    const HANG: Duration = Duration::from_secs(600);

    trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
    impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

    #[derive(Clone, Copy, Debug)]
    enum Transport {
        Tcp,
        Socket,
        /// In process, for a test on the paused clock. The kernel may deliver what a real
        /// socket carries, its close included, a moment late; the runtime is idle
        /// meanwhile, so the clock would jump to the next timer.
        Memory,
    }

    enum Address {
        Tcp(u16),
        /// Its path, and what closes with the listener ([`LocalListener::accepted`]).
        Socket(PathBuf, watch::Receiver<u64>),
        Memory(mpsc::UnboundedSender<DuplexStream>),
    }

    /// Takes the server's ends of the connections made to [`Address::Memory`].
    struct MemoryListener(mpsc::UnboundedReceiver<DuplexStream>);

    impl axum::serve::Listener for MemoryListener {
        type Io = DuplexStream;
        type Addr = ();

        async fn accept(&mut self) -> (DuplexStream, ()) {
            match self.0.recv().await {
                Some(io) => (io, ()),
                None => std::future::pending().await,
            }
        }

        fn local_addr(&self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A listener served by `serve` with a router that answers `GET /` with `hello`,
    /// `GET /stream` with one chunk on a connection it marks as carrying a stream, and
    /// `POST /echo` with its body, telling `entered` when its handler starts.
    struct Served {
        address: Address,
        open: watch::Receiver<usize>,
        entered: mpsc::UnboundedReceiver<()>,
        stop: Option<oneshot::Sender<()>>,
        task: JoinHandle<()>,
        _scratch: Scratch,
    }

    /// What `GET /stream` answers: a stream of one chunk, holding the connection's mark
    /// until it ends.
    async fn one_chunk(Extension(connection): Extension<ConnectionHandle>) -> axum::body::Body {
        let mark = connection.carries_stream();
        let chunk = futures_util::stream::once(async move {
            let _mark = mark;
            Ok::<_, std::convert::Infallible>("streamed")
        });
        axum::body::Body::from_stream(chunk)
    }

    impl Served {
        async fn start(transport: Transport, limits: Limits) -> Served {
            let scratch = Scratch::new();
            let (entered_tx, entered) = mpsc::unbounded_channel();
            let echo = move |body: axum::body::Body| async move {
                entered_tx.send(()).unwrap();
                axum::body::to_bytes(body, 1024).await.unwrap()
            };
            let router = Router::new()
                .route("/", axum::routing::get(|| async { "hello" }))
                .route("/stream", axum::routing::get(one_chunk))
                .route("/echo", axum::routing::post(echo));
            let (stop, stopped) = oneshot::channel::<()>();
            let stopped = async {
                let _ = stopped.await;
            };
            let (count, open) = watch::channel(0);
            let deadline = crate::DRAIN_DEADLINE;
            let (address, task) = match transport {
                Transport::Tcp => {
                    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let port = listener.local_addr().unwrap().port();
                    let task = tokio::spawn(serve(
                        listener,
                        router,
                        Peer::Network,
                        limits,
                        stopped,
                        deadline,
                        count,
                    ));
                    (Address::Tcp(port), task)
                }
                Transport::Socket => {
                    let path = local_endpoint::default_path(scratch.path()).unwrap();
                    let listener = LocalListener::bind(&path).await.unwrap();
                    let accepted = listener.accepted();
                    let task = tokio::spawn(serve(
                        listener,
                        router,
                        Peer::Local,
                        limits,
                        stopped,
                        deadline,
                        count,
                    ));
                    (Address::Socket(path, accepted), task)
                }
                Transport::Memory => {
                    let (dial, dialled) = mpsc::unbounded_channel();
                    let task = tokio::spawn(serve(
                        MemoryListener(dialled),
                        router,
                        Peer::Local,
                        limits,
                        stopped,
                        deadline,
                        count,
                    ));
                    (Address::Memory(dial), task)
                }
            };
            Served {
                address,
                open,
                entered,
                stop: Some(stop),
                task,
                _scratch: scratch,
            }
        }

        /// A new connection, not yet waited on.
        async fn dial(&self) -> Box<dyn Io> {
            match &self.address {
                Address::Tcp(port) => {
                    Box::new(TcpStream::connect(("127.0.0.1", *port)).await.unwrap())
                }
                Address::Socket(path, _) => Box::new(local_endpoint::connect(path).await.unwrap()),
                Address::Memory(dial) => {
                    let (ours, servers) = tokio::io::duplex(1024);
                    dial.send(servers).unwrap();
                    Box::new(ours)
                }
            }
        }

        /// A new connection, once the server has taken it.
        async fn connect(&mut self) -> Box<dyn Io> {
            let before = *self.open.borrow_and_update();
            let stream = self.dial().await;
            tokio::time::timeout(HANG, self.open.wait_for(|open| *open > before))
                .await
                .expect("the server took the connection")
                .unwrap();
            stream
        }

        async fn stop(mut self) {
            self.tell_stop();
            self.finished().await;
        }

        fn tell_stop(&mut self) {
            self.stop.take().expect("told once").send(()).unwrap();
        }

        /// Until the listening socket is closed, which `serve` does just before it asks
        /// its connections to finish and ends those carrying a stream.
        async fn closed(&self) {
            let started = Instant::now();
            loop {
                let refused = match &self.address {
                    Address::Tcp(port) => TcpStream::connect(("127.0.0.1", *port)).await.is_err(),
                    Address::Socket(_, accepted) => accepted.has_changed().is_err(),
                    Address::Memory(dial) => dial.is_closed(),
                };
                if refused {
                    return;
                }
                assert!(started.elapsed() < HANG, "the listener stayed open");
                #[allow(
                    clippy::disallowed_methods,
                    reason = "a poll: nothing announces that the listener closed; HANG bounds it"
                )]
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        /// Until `serve` has returned.
        async fn finished(self) {
            tokio::time::timeout(HANG, self.task)
                .await
                .expect("serving stopped")
                .unwrap();
        }

        /// Starts `POST /echo` on `stream` with part of its body, and waits for its
        /// handler to start.
        async fn half_an_echo(&mut self, stream: &mut Box<dyn Io>) {
            stream
                .write_all(b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\nhe")
                .await
                .unwrap();
            tokio::time::timeout(HANG, self.entered.recv())
                .await
                .expect("the handler started")
                .unwrap();
        }
    }

    /// Sends the rest of [`Served::half_an_echo`]'s body, and asserts that the answer
    /// comes, then the end of the connection.
    async fn the_rest_is_answered(stream: &mut Box<dyn Io>) {
        stream.write_all(b"llo").await.unwrap();
        let sent = read_to_end(stream).await;
        assert!(sent.starts_with("HTTP/1.1 200"), "{sent:?}");
        assert!(sent.ends_with("hello"), "{sent:?}");
    }

    /// Reads until the server ends `stream`, and returns everything it sent.
    async fn read_to_end(stream: &mut Box<dyn Io>) -> String {
        let mut received = Vec::new();
        tokio::time::timeout(HANG, async {
            let mut buffer = [0; 256];
            loop {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => received.extend_from_slice(&buffer[..n]),
                }
            }
        })
        .await
        .expect("the server ended the connection");
        String::from_utf8_lossy(&received).into_owned()
    }

    /// Reads until `stream` has carried a whole answer to `GET /`.
    async fn read_hello(stream: &mut Box<dyn Io>) -> String {
        read_until(stream, b"hello").await
    }

    /// Reads until what `stream` has carried ends with `end`.
    async fn read_until(stream: &mut Box<dyn Io>, end: &[u8]) -> String {
        let mut received = Vec::new();
        tokio::time::timeout(HANG, async {
            let mut buffer = [0; 256];
            while !received.ends_with(end) {
                let n = stream.read(&mut buffer).await.unwrap();
                assert_ne!(n, 0, "the connection ended before the answer");
                received.extend_from_slice(&buffer[..n]);
            }
        })
        .await
        .expect("the server answered");
        String::from_utf8_lossy(&received).into_owned()
    }

    const GET: &[u8] = b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n";

    fn about_the_timeout(elapsed: Duration) -> bool {
        elapsed >= HEADER_READ_TIMEOUT && elapsed < HEADER_READ_TIMEOUT + Duration::from_secs(1)
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_request_head_is_closed_after_the_timeout() {
        let mut served = Served::start(Transport::Memory, Limits::default()).await;
        let mut stream = served.connect().await;
        let started = Instant::now();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n")
            .await
            .unwrap();
        let sent = read_to_end(&mut stream).await;
        // A test of the time limit itself, on the paused clock.
        let elapsed = started.elapsed();
        assert!(about_the_timeout(elapsed), "{elapsed:?}");
        // Closed with no response at all.
        assert!(sent.is_empty(), "{sent:?}");
        served.stop().await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_idle_keep_alive_connection_is_closed_after_the_timeout() {
        let mut served = Served::start(Transport::Memory, Limits::default()).await;
        let mut stream = served.connect().await;
        stream.write_all(GET).await.unwrap();
        let answer = read_hello(&mut stream).await;
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer:?}");
        let answered = Instant::now();
        let after = read_to_end(&mut stream).await;
        let elapsed = answered.elapsed();
        assert!(about_the_timeout(elapsed), "{elapsed:?}");
        assert!(!after.contains("hello"), "{after:?}");
        served.stop().await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_cap_holds_the_next_connection_until_one_ends() {
        let limits = Limits {
            max_open: 2,
            ..Limits::default()
        };
        let mut served = Served::start(Transport::Memory, limits).await;
        // Two connections that send nothing: the head timeout ends them.
        let _first = served.connect().await;
        let _second = served.connect().await;
        let started = Instant::now();
        let mut third = served.dial().await;
        third.write_all(GET).await.unwrap();
        let answer = read_hello(&mut third).await;
        // A test of the cap against the time limit that frees a place under it: the
        // third is answered only once the others have been closed.
        let elapsed = started.elapsed();
        assert!(about_the_timeout(elapsed), "{elapsed:?}");
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer:?}");
        served.stop().await;
    }

    #[test]
    fn a_stream_marks_its_connection_until_it_ends() {
        let handle = ConnectionHandle {
            streaming: Arc::default(),
            stopping: Arc::default(),
        };
        let mark = handle
            .carries_stream()
            .expect("the listener is not stopping");
        assert!(handle.is_streaming());
        drop(mark);
        assert!(!handle.is_streaming());
    }

    #[test]
    fn a_handle_of_a_stopping_listener_carries_no_stream() {
        let handle = ConnectionHandle {
            streaming: Arc::default(),
            stopping: Arc::new(AtomicBool::new(true)),
        };
        assert!(handle.carries_stream().is_none());
        assert!(!handle.is_streaming());
    }

    #[tokio::test]
    async fn a_stop_at_the_cap_returns() {
        let limits = Limits {
            max_open: 1,
            ..Limits::default()
        };
        for transport in [Transport::Tcp, Transport::Socket] {
            let mut served = Served::start(transport, limits).await;
            let _idle = served.connect().await;
            // One more, waiting in the queue for a place.
            let _waiting = served.dial().await;
            served.stop().await;
        }
    }

    #[tokio::test]
    async fn a_stop_lets_a_request_in_progress_finish() {
        for transport in [Transport::Tcp, Transport::Socket] {
            let mut served = Served::start(transport, Limits::default()).await;
            let mut stream = served.connect().await;
            served.half_an_echo(&mut stream).await;
            served.tell_stop();
            served.closed().await;
            the_rest_is_answered(&mut stream).await;
            served.finished().await;
        }
    }

    #[tokio::test]
    async fn a_connection_whose_stream_has_ended_finishes_its_next_request() {
        for transport in [Transport::Tcp, Transport::Socket] {
            let mut served = Served::start(transport, Limits::default()).await;
            let mut stream = served.connect().await;
            stream
                .write_all(b"GET /stream HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .await
                .unwrap();
            // The chunk, then the end of the chunked body.
            let streamed = read_until(&mut stream, b"0\r\n\r\n").await;
            assert!(streamed.contains("streamed"), "{transport:?}: {streamed:?}");
            served.half_an_echo(&mut stream).await;
            served.tell_stop();
            served.closed().await;
            the_rest_is_answered(&mut stream).await;
            served.finished().await;
        }
    }
}
