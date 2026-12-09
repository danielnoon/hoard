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
    })
    .await
    .unwrap();
    let socket = server.socket().to_owned();
    let (stop, stopped) = oneshot::channel::<()>();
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
    // Let the server accept the connection and start reading it.
    tokio::time::sleep(Duration::from_millis(100)).await;

    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the server stopped within the deadline")
        .unwrap()
        .unwrap();
    assert!(!socket.exists(), "the socket outlived the server");
    Library::open(&library).expect("the library was released");
    drop(stream);
}
