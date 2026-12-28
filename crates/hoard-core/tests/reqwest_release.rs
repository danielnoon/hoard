//! A Rust client's body closes its connection on release whatever a read in
//! progress does afterwards, including when that read's future is dropped without being
//! polled again. The contract suite cannot set this up from outside: it needs a read
//! polled exactly once. And for how long an idle connection is kept.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

#[cfg(windows)]
use hoard_core::http::testing::local_over_pipe;
use hoard_core::http::testing::{HANG, Route, ScriptedServer, local_over_tcp};
use hoard_core::http::{HttpClient, HttpMethod, HttpRequest, ReqwestHttpClient, StreamTimeouts};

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

/// A request reaches a server listening on a Unix socket, whatever host its URL names.
#[cfg(unix)]
#[tokio::test]
async fn a_unix_socket_client_reaches_a_server_on_the_socket() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Removes the directory when dropped, so a failing assertion cleans up too.
    struct Remove(std::path::PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let dir = std::env::temp_dir().join(format!("hoard-core-uds-{}", std::process::id()));
    // A stale directory of an earlier run that was killed.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _remove = Remove(dir.clone());
    let path = dir.join("s");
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
