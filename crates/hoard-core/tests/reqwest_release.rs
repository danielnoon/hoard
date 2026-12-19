//! `ReqwestHttpClient`'s body closes its connection on release whatever a read in
//! progress does afterwards, including when that read's future is dropped without being
//! polled again. The contract suite cannot set this up from outside: it needs a read
//! polled exactly once.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use hoard_core::http::testing::{Route, ScriptedServer};
use hoard_core::http::{HttpClient, HttpMethod, HttpRequest, ReqwestHttpClient, StreamTimeouts};

#[tokio::test]
async fn release_closes_even_when_the_waiting_read_is_dropped_unpolled() {
    let server = ScriptedServer::start(vec![Route::new("/s").head(200, &[]).hang()])
        .await
        .unwrap();
    let timeouts = StreamTimeouts {
        head: Duration::from_secs(10),
        idle: Duration::from_secs(10),
    };
    let opened = ReqwestHttpClient::new()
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
        .wait_for_close(connection, Duration::from_secs(2))
        .await
        .expect("release closes the connection");
    drop(opened);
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
            Duration::from_secs(5),
        )
        .await
        .unwrap();
    assert_eq!((response.head.status, response.body), (200, b"ok".to_vec()));
    assert!(serve.await.unwrap().starts_with("GET /api/me HTTP/1.1"));
}
