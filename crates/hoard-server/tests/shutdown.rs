//! Stopping: requests in progress get a bounded time to finish.

mod support;

use std::time::Duration;

use hoard_server::library::Library;
use hoard_server::{ServeOptions, Server};
use support::Scratch;
use tokio::io::AsyncWriteExt;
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
        fixed_addresses: None,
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
    drop(stream);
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
    tokio::time::timeout(
        Duration::from_secs(5),
        draining.wait_for(|draining| *draining),
    )
    .await
    .expect("shutdown entered the in-flight drain")
    .unwrap();
    drop(state);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the server stopped at the drain deadline despite an in-flight task")
        .unwrap()
        .unwrap();
    assert!(!socket.exists(), "the socket outlived the server");
    assert!(!library.join("hoard.db-wal").exists());
    Library::open(&library).expect("the library was released");
    drop(guard);
}
