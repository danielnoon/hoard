//! Stopping: requests in progress get a bounded time to finish, and event streams none.

mod support;

use std::time::Duration;

use hoard_api::{ItemId, Place, Role};
use hoard_server::events::ItemsChange;
use hoard_server::library::Library;
use hoard_server::{DRAIN_DEADLINE, ServeOptions, Server};
use support::{Scratch, TestServer};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::oneshot;

#[tokio::test]
async fn a_stalled_request_does_not_hold_shutdown_past_the_deadline() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
    })
    .await
    .unwrap();
    let socket = server.socket().to_owned();
    let mut accepted = server.accepted();
    let (stop, stopped) = oneshot::channel::<()>();
    // A test of the drain deadline: the stalled request gets 200 ms, and the server must
    // be stopped within the five seconds the hang bound allows.
    let task = tokio::spawn(server.run_draining_for(
        async {
            let _ = stopped.await;
        },
        Duration::from_millis(200),
    ));

    // A request whose headers never end, as a stalled or hostile client sends.
    let mut stream = UnixStream::connect(&socket).await.unwrap();
    stream
        .write_all(b"GET /api/server-info HTTP/1.1\r\nHost: localhost\r\n")
        .await
        .unwrap();
    // Until the server has accepted the connection.
    tokio::time::timeout(
        Duration::from_secs(5),
        accepted.wait_for(|count| *count == 1),
    )
    .await
    .expect("the server accepted the connection")
    .unwrap();

    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the server stopped within the deadline")
        .unwrap()
        .unwrap();
    assert!(!socket.exists(), "the socket outlived the server");
    // The stalled request still holds the router, and with it a handle on the database,
    // yet every connection was closed before the library's lock was released.
    assert!(!library.join("hoard.db-wal").exists());
    Library::open(&library).expect("the library was released");
    // Ended already, since the server has returned: a hang bound, not a wait.
    let mut rest = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut rest))
        .await
        .expect("the server ended the connection")
        .unwrap();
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
    })
    .await
    .unwrap();
    let port = server.state().sharing.port();
    let (stop, stopped) = oneshot::channel::<()>();
    let deadline = Duration::from_secs(3);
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

    // A test of the drain deadline itself: an idle connection must not be waited on up to
    // the 3 s deadline.
    let started = std::time::Instant::now();
    stop.send(()).unwrap();
    tokio::time::timeout(deadline, task)
        .await
        .expect("the server stopped within the deadline")
        .unwrap()
        .unwrap();
    assert!(
        started.elapsed() < deadline,
        "an idle connection was waited on"
    );
    // The server closed the idle connection rather than leaving it to the deadline.
    tokio::time::timeout(Duration::from_secs(5), connection)
        .await
        .expect("the connection was closed")
        .unwrap()
        .unwrap();
    drop(sender);
    std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port))
        .expect("the port is free again");
    Library::open(&library).expect("the library was released");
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

/// Publishes notices large enough to fill every buffer between the server and a client
/// that does not read, and reads them all on `reader`, a stream that does: by then the
/// server has had as long to write to the other.
async fn flood(server: &TestServer, reader: &mut support::EventStream) {
    // 64 notices of 10,000 items, about 390 kB each as JSON: 25 MB, past what the
    // sockets and hyper hold.
    let id = ItemId::new_v7(0, [7; 10]);
    for _ in 0..64 {
        server.hub().items_changed(ItemsChange {
            items: vec![id; 10_000],
            places: vec![Place::All],
            device: None,
            hidden: false,
        });
    }
    for _ in 0..64 {
        assert_eq!(
            reader.data().await["items"].as_array().unwrap().len(),
            10_000
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_stream_that_is_not_read_does_not_hold_the_stop() {
    for over_tcp in [false, true] {
        let server = TestServer::sharing().await;
        let sam = server.pair("Sam", Role::Viewer).await;
        let last = server.hub().subscribe(None).latest_id().to_owned();
        if over_tcp {
            let stream = server.tcp(None).connect().await;
            unread_stream(stream, Some(&sam.token), &last).await;
        } else {
            let stream = UnixStream::connect(server.socket()).await.unwrap();
            unread_stream(stream, None, &last).await;
        }
        let mut reader = server.events(None).await;
        flood(&server, &mut reader).await;
        let stopping = tokio::time::Instant::now();
        server.stop().await;
        // A test against the drain deadline, on the paused clock.
        let elapsed = stopping.elapsed();
        assert!(elapsed < DRAIN_DEADLINE, "over TCP {over_tcp}: {elapsed:?}");
    }
}
