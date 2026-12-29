//! `LocalHttpClient::named_pipe`: whose pipe it reaches, one that is busy or not there, and
//! how it ends a connection (docs/design/windows.md, "The local pipe"). What it does with an
//! exchange is the contract suite's.
#![cfg(windows)]

use std::ffi::{OsStr, OsString};
use std::os::windows::io::{BorrowedHandle, OwnedHandle};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use hoard_core::http::testing::HANG;
use hoard_core::http::{
    CONNECT_TIMEOUT, HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse,
    LocalHttpClient, PipeServer,
};
use hoard_pipe::{Listener, PREFIX, Server};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// A pipe's name that no other test has.
fn a_name() -> OsString {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{PREFIX}hoard-core-test-{}-{n}", std::process::id()).into()
}

/// Asks `server`'s pipe `name` for `/api/me`, whatever the URL's host.
async fn ask(name: &OsStr, server: PipeServer) -> Result<HttpResponse, HttpError> {
    let request = HttpRequest::new(HttpMethod::Get, "http://localhost/api/me");
    LocalHttpClient::named_pipe(name, server)
        .send(request, HANG)
        .await
}

/// Reads a request's head from the next connection.
async fn next_head(listener: &mut Listener) -> (Server, String) {
    let mut server = listener.accept().await;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(server.read_u8().await.unwrap());
    }
    (server, String::from_utf8(head).unwrap())
}

async fn is_answered(expected: PipeServer) {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    let serve = async {
        let (mut server, head) = next_head(&mut listener).await;
        assert!(head.starts_with("GET /api/me HTTP/1.1\r\n"), "{head}");
        let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
        server.write_all(answer).await.unwrap();
        server
    };
    let (response, server) = tokio::join!(ask(&name, expected), tokio::time::timeout(HANG, serve));
    let _server = server.expect("the client asked");
    let response = response.unwrap();
    assert_eq!((response.head.status, response.body), (200, b"ok".to_vec()));
}

#[tokio::test]
async fn the_pipe_of_the_process_expected_is_answered() {
    // SAFETY: the pseudo-handle of this process is always valid; the clone is a real one.
    let this = unsafe { BorrowedHandle::borrow_raw(GetCurrentProcess()) };
    is_answered(PipeServer::Process(this.try_clone_to_owned().unwrap())).await;
}

#[tokio::test]
async fn the_pipe_of_the_same_user_is_answered() {
    is_answered(PipeServer::SameUser).await;
}

#[tokio::test]
async fn the_pipe_of_another_process_is_connect_and_is_sent_nothing() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    // A process that waits for its input, which ends with the test.
    let mut other = Command::new("cmd")
        .args(["/c", "set /p line="])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let _input = other.stdin.take();
    let mut read = Vec::new();
    let serve = async {
        let mut server = listener.accept().await;
        // An end and an error are both an end.
        let _ = server.read_to_end(&mut read).await;
    };
    // Together and the server first, so that its end is waiting when the client connects, and
    // would read what the client sent.
    let (served, answer) = tokio::join!(
        tokio::time::timeout(HANG, serve),
        ask(&name, PipeServer::Process(OwnedHandle::from(other)))
    );
    let error = answer.unwrap_err();
    assert!(matches!(error, HttpError::Connect { .. }), "{error:?}");
    served.expect("the client connected and ended the connection");
    assert_eq!(read, b"");
}

#[tokio::test]
async fn a_pipe_that_is_not_there_is_connect() {
    let error = ask(&a_name(), PipeServer::SameUser).await.unwrap_err();
    assert!(matches!(error, HttpError::Connect { .. }), "{error:?}");
}

#[tokio::test(start_paused = true)]
async fn a_pipe_that_stays_busy_is_a_timeout_after_the_connect_limit() {
    let name = a_name();
    let _listener = Listener::first(&name).unwrap();
    // Takes the one instance, since the listener accepts nothing.
    let _first = hoard_pipe::open(&name, &PipeServer::SameUser, Duration::ZERO)
        .await
        .unwrap();
    // Measures the connect limit, on the paused clock.
    let started = Instant::now();
    let error = ask(&name, PipeServer::SameUser).await.unwrap_err();
    let elapsed = started.elapsed();
    assert!(matches!(error, HttpError::Timeout { .. }), "{error:?}");
    // The call's own limit, HANG, is not what ended it.
    assert!(
        elapsed >= CONNECT_TIMEOUT && elapsed < CONNECT_TIMEOUT * 2,
        "{elapsed:?}"
    );
}

/// Closing a pipe does not by itself cancel a write in progress: the connection would stay
/// until the server had read the whole request.
#[tokio::test]
async fn a_request_given_up_on_while_it_is_written_ends_its_connection_though_nobody_reads_it() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    let client = LocalHttpClient::named_pipe(&name, PipeServer::SameUser);
    let request = HttpRequest {
        // Far more than the pipe holds.
        body: vec![7; 8 << 20],
        ..HttpRequest::new(HttpMethod::Patch, "http://localhost/api/uploads/1")
    };
    let call = tokio::spawn(async move { client.send(request, HANG).await });
    // The rest of the write is in progress from here on.
    let (mut server, _) = tokio::time::timeout(HANG, next_head(&mut listener))
        .await
        .expect("the client asked");
    call.abort();
    assert!(call.await.unwrap_err().is_cancelled());
    let ended = async {
        // Fails once the client's end is closed.
        while server.write_all(b"x").await.is_ok() {
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: a server that reads nothing is not told that its client is gone; HANG bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(HANG, ended)
        .await
        .expect("the connection ended");
}

/// The server answers a `PATCH` at a wrong offset before it reads the body, and closes. The
/// client takes a pipe's write whole, so it may hold the request as sent and keep the
/// connection, which only an upload's next bytes are then written to (#386).
#[tokio::test]
async fn a_request_made_at_once_after_an_early_answer_to_a_large_patch_is_answered() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    let serve = tokio::spawn(async move {
        let (mut first, head) = next_head(&mut listener).await;
        assert!(head.starts_with("PATCH "), "{head}");
        let refusal = b"HTTP/1.1 409 Conflict\r\ncontent-length: 0\r\n\r\n";
        first.write_all(refusal).await.unwrap();
        // As the server's end of a connection does: the answer is left to be read, and the
        // request's body is never read.
        first.shutdown().await.unwrap();
        drop(first);
        let (mut second, head) = next_head(&mut listener).await;
        assert!(head.starts_with("HEAD "), "{head}");
        let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n";
        second.write_all(answer).await.unwrap();
        second
    });
    let client = LocalHttpClient::named_pipe(&name, PipeServer::SameUser);
    let url = "http://localhost/api/uploads/1";
    let patch = HttpRequest {
        headers: vec![HttpHeader::new(
            "content-type",
            "application/offset+octet-stream",
        )],
        // Far more than the pipe holds.
        body: vec![7; 8 << 20],
        ..HttpRequest::new(HttpMethod::Patch, url)
    };
    let refused = client.send(patch, HANG).await.unwrap();
    assert_eq!(refused.head.status, 409);
    let next = client
        .send(HttpRequest::new(HttpMethod::Head, url), HANG)
        .await;
    assert_eq!(next.expect("the next request is not lost").head.status, 200);
    let _second = tokio::time::timeout(HANG, serve)
        .await
        .expect("the server was asked twice")
        .unwrap();
}
