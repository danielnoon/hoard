//! Stopping: requests in progress get a bounded time to finish, and event streams none.

mod support;

use std::time::Duration;

use hoard_api::{ItemId, Place, Role};
use hoard_server::events::{BUFFER, ItemsChange};
use hoard_server::library::Library;
use hoard_server::{DRAIN_DEADLINE, ServeOptions, Server, local_endpoint};
use support::{HANG, Scratch, TestServer};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpSocket;
use tokio::sync::oneshot;

#[tokio::test(start_paused = true)]
async fn a_stalled_request_does_not_hold_shutdown_past_the_deadline() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    let socket = server.socket().to_owned();
    let (stop, stopped) = oneshot::channel::<()>();
    // Shorter than the head timeout, which would otherwise end the stalled request first.
    let deadline = Duration::from_secs(10);
    let task = tokio::spawn(server.run_draining_for(
        async {
            let _ = stopped.await;
        },
        deadline,
    ));

    // A request whose headers never end, as a stalled or hostile client sends.
    let mut stream = local_endpoint::connect(&socket).await.unwrap();
    stream
        .write_all(b"GET /api/server-info HTTP/1.1\r\nHost: localhost\r\n")
        .await
        .unwrap();
    // A sentinel: answered on a connection made after, so the server has taken the
    // first and read what it sent.
    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info", None).await;
    assert_eq!(reply.status, 200);

    let stopping = tokio::time::Instant::now();
    stop.send(()).unwrap();
    tokio::time::timeout(HANG, task)
        .await
        .expect("the server stopped")
        .unwrap()
        .unwrap();
    // A test of the drain deadline itself, on the paused clock: the stalled request was
    // waited on up to the deadline, and not past it.
    let elapsed = stopping.elapsed();
    assert!(
        elapsed >= deadline && elapsed < deadline + Duration::from_secs(1),
        "{elapsed:?}"
    );
    assert!(
        support::endpoint_is_gone(&socket),
        "the socket outlived the server"
    );
    // The stalled request still holds the router, and with it a handle on the database,
    // yet every connection was closed before the library's lock was released.
    assert!(!library.join("hoard.db-wal").exists());
    Library::open(&library).expect("the library was released");
    // Ended already, since the server has returned: a hang bound, not a wait.
    let mut rest = Vec::new();
    let ended = tokio::time::timeout(HANG, stream.read_to_end(&mut rest))
        .await
        .expect("the server ended the connection");
    // A pipe the server gives up on ends in an error.
    assert!(ended.is_ok() || cfg!(windows), "{ended:?}");
    assert!(rest.is_empty(), "{:?}", String::from_utf8_lossy(&rest));
}

#[tokio::test]
async fn the_database_is_closed_before_the_library_is_released() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    let wal = library.join("hoard.db-wal");
    assert!(wal.exists(), "the database is not in WAL mode");
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(server.run(async {
        let _ = stopped.await;
    }));
    stop.send(()).unwrap();
    task.await.unwrap().unwrap();
    assert!(!wal.exists(), "a connection outlived the server");
}

#[tokio::test]
async fn an_idle_network_connection_does_not_hold_shutdown() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: false,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    let port = server.state().sharing.port();
    let (stop, stopped) = oneshot::channel::<()>();
    // Long past any hang bound, so that a stop which waited for it shows as a hang.
    let deadline = Duration::from_secs(3600);
    let task = tokio::spawn(server.run_draining_for(
        async {
            let _ = stopped.await;
        },
        deadline,
    ));

    // One request answered, and the connection kept open for the next, idle.
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream))
            .await
            .unwrap();
    let connection = tokio::spawn(connection);
    let request = hyper::Request::get("/api/server-info")
        .header(hyper::header::HOST, "localhost")
        .body(http_body_util::Empty::<hyper::body::Bytes>::new())
        .unwrap();
    let response = sender.send_request(request).await.unwrap();
    assert_eq!(response.status(), 200);
    http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap();

    // An idle connection must not be waited on up to the deadline.
    stop.send(()).unwrap();
    tokio::time::timeout(HANG, task)
        .await
        .expect("the server stopped without waiting on an idle connection")
        .unwrap()
        .unwrap();
    // The server closed the idle connection rather than leaving it to the deadline.
    tokio::time::timeout(HANG, connection)
        .await
        .expect("the connection was closed")
        .unwrap()
        .unwrap();
    drop(sender);
    std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port))
        .expect("the port is free again");
    Library::open(&library).expect("the library was released");
}

#[tokio::test]
async fn an_in_flight_task_does_not_hold_shutdown_past_the_deadline() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    let socket = server.socket().to_owned();
    let state = server.state();
    let guard = state.in_flight.enter();
    let mut draining = state.in_flight.draining();
    let (stop, stopped) = oneshot::channel::<()>();
    // A test of the drain deadline itself: the stuck in-flight task gets 50 ms, and
    // shutdown must finish promptly and close the database cleanly.
    let task = tokio::spawn(server.run_draining_for(
        async {
            let _ = stopped.await;
        },
        Duration::from_millis(50),
    ));

    stop.send(()).unwrap();
    tokio::time::timeout(HANG, draining.wait_for(|draining| *draining))
        .await
        .expect("shutdown entered the in-flight drain")
        .unwrap();
    drop(state);
    tokio::time::timeout(HANG, task)
        .await
        .expect("the server stopped at the drain deadline despite an in-flight task")
        .unwrap()
        .unwrap();
    assert!(
        support::endpoint_is_gone(&socket),
        "the socket outlived the server"
    );
    assert!(!library.join("hoard.db-wal").exists());
    Library::open(&library).expect("the library was released");
    drop(guard);
}

/// Opens the event stream over `stream` from `last` and never reads from it, as a client
/// that has stopped reading. From `last`, it is sent what comes after whenever the
/// server takes it.
async fn unread_stream(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    token: Option<&str>,
    last: &str,
) {
    let authorization = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "GET /api/events HTTP/1.1\r\nHost: localhost\r\nLast-Event-ID: {last}\r\n\
         {authorization}\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    // Held open, unread, until the test ends.
    std::mem::forget(stream);
}

/// A notice of 10,000 items, about 390 kB as JSON.
fn big_notice() -> ItemsChange {
    ItemsChange {
        items: vec![ItemId::new_v7(0, [7; 10]); 10_000],
        many: false,
        places: vec![Place::All],
        device: None,
        hidden: false,
    }
}

/// How many [`big_notice`]s carry more than `bytes`, and never fewer than 64 (25 MB,
/// past what a Unix socket and hyper hold).
fn notices_past(bytes: usize) -> usize {
    let ItemsChange { items, places, .. } = big_notice();
    let one = serde_json::to_vec(&hoard_api::ServerEvent::ItemsChanged {
        items,
        many: false,
        places,
        device: None,
    })
    .unwrap()
    .len();
    let count = (bytes / one + 2).max(64);
    // A stream from before the flood is replayed it all from the hub's ring.
    assert!(count <= BUFFER, "{count} notices would not fit the ring");
    count
}

/// The most the kernel lets a TCP socket's send buffer grow to, from `tcp_wmem`.
fn tcp_send_buffer_max() -> usize {
    let wmem = std::fs::read_to_string("/proc/sys/net/ipv4/tcp_wmem").unwrap();
    wmem.split_whitespace().last().unwrap().parse().unwrap()
}

/// Publishes `count` [`big_notice`]s and reads them all on `reader`, a stream that
/// reads: by then the server has had as long to write to a stream that does not.
async fn flood(server: &TestServer, reader: &mut support::EventStream, count: usize) {
    for _ in 0..count {
        server.hub().items_changed(big_notice());
    }
    for _ in 0..count {
        assert_eq!(
            reader.data().await["items"].as_array().unwrap().len(),
            10_000
        );
    }
}

#[tokio::test]
async fn a_stream_that_is_not_read_does_not_hold_the_stop() {
    // How much TCP holds unread, which the test must exceed, is read from Linux.
    let ways: &[bool] = if cfg!(unix) { &[false, true] } else { &[false] };
    for &over_tcp in ways {
        let server = TestServer::sharing().await;
        let sam = server.pair("Sam", Role::Viewer).await;
        let last = server.hub().subscribe(None).latest_id().to_owned();
        let count = if over_tcp {
            // A small receive buffer, which the kernel then does not grow, so that what
            // fills the connection is the server's send buffer at its largest, hyper's
            // buffer and this; a megabyte more covers hyper's.
            let socket = TcpSocket::new_v4().unwrap();
            socket.set_recv_buffer_size(4096).unwrap();
            let held = socket.recv_buffer_size().unwrap() as usize;
            let stream = socket
                .connect(([127, 0, 0, 1], server.port()).into())
                .await
                .unwrap();
            unread_stream(stream, Some(&sam.token), &last).await;
            notices_past(tcp_send_buffer_max() + held + (1 << 20))
        } else {
            let stream = local_endpoint::connect(server.socket()).await.unwrap();
            unread_stream(stream, None, &last).await;
            notices_past(0)
        };
        let mut reader = server.events(None).await;
        flood(&server, &mut reader, count).await;
        // Paused only for the stop, which waits on no client: the clock would jump past a
        // limit if the kernel delivered something over TCP a moment late.
        tokio::time::pause();
        let stopping = tokio::time::Instant::now();
        server.stop().await;
        // A test against the drain deadline, on the paused clock.
        let elapsed = stopping.elapsed();
        assert!(elapsed < DRAIN_DEADLINE, "over TCP {over_tcp}: {elapsed:?}");
        tokio::time::resume();
    }
}

#[tokio::test]
async fn a_stream_asked_for_while_the_listener_stops_ends_at_once_with_nothing() {
    let mut server = TestServer::start().await;
    let mut stream = local_endpoint::connect(server.socket()).await.unwrap();
    stream
        .write_all(b"GET /api/events HTTP/1.1\r\nHost: localhost\r\n")
        .await
        .unwrap();
    // A sentinel: answered on a connection made after, so the server has taken the
    // first and read what it sent.
    assert_eq!(server.get("/api/server-info").await.status, 200);
    server.tell_stop();
    server.socket_closed().await;
    // The head ends now, after the listener began to stop.
    stream.write_all(b"\r\n").await.unwrap();
    let mut sent = String::new();
    tokio::time::timeout(HANG, stream.read_to_string(&mut sent))
        .await
        .expect("the stream ended at once")
        .unwrap();
    assert!(sent.starts_with("HTTP/1.1 200"), "{sent:?}");
    assert!(sent.contains("text/event-stream"), "{sent:?}");
    let body = &sent[sent.find("\r\n\r\n").unwrap() + 4..];
    assert_eq!(body, "0\r\n\r\n", "the stream sent something: {sent:?}");
    server.finished().await;
}
