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
