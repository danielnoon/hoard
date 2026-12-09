//! The `hoard-server` binary, run as the desktop app will run it.

mod support;

use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use support::{Scratch, TestServer};

const BINARY: &str = env!("CARGO_BIN_EXE_hoard-server");

/// A running `hoard-server serve`, killed if a test ends without stopping it.
struct Running(Option<Child>);

impl Running {
    fn child(&mut self) -> &mut Child {
        self.0.as_mut().unwrap()
    }

    /// Sends `signal` (as `kill` names it) and waits for the server to exit.
    fn stop_with(mut self, signal: &str) -> Output {
        let child = self.0.take().unwrap();
        let status = Command::new("kill")
            .args([&format!("-{signal}"), &child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        child.wait_with_output().unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn serve(args: &[&std::ffi::OsStr]) -> Running {
    Running(Some(
        Command::new(BINARY)
            .arg("serve")
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    ))
}

/// Waits until the socket at `socket` accepts connections, as the app will.
fn wait_until_listening(running: &mut Running, socket: &Path) {
    let child = running.child();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if std::os::unix::net::UnixStream::connect(socket).is_ok() {
            return;
        }
        if let Some(status) = child.try_wait().unwrap() {
            panic!("the server exited before it listened ({status})");
        }
        assert!(
            Instant::now() < deadline,
            "the server did not listen in time"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn terminate(running: Running) -> Output {
    running.stop_with("TERM")
}

#[tokio::test]
async fn serves_a_new_library_and_stops_cleanly_on_sigterm() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let mut child = serve(&["--library".as_ref(), library.as_ref()]);
    wait_until_listening(&mut child, &socket);

    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info").await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["api_version"], hoard_api::API_VERSION);

    let output = terminate(child);
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {log}", output.status);
    assert!(!socket.exists(), "the socket outlived the server");
    assert!(log.contains(&socket.display().to_string()), "{log}");
}

#[tokio::test]
async fn sigint_stops_it_cleanly_too() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let mut child = serve(&["--library".as_ref(), library.as_ref()]);
    wait_until_listening(&mut child, &socket);
    let output = child.stop_with("INT");
    assert!(output.status.success(), "{}", output.status);
    assert!(!socket.exists());
}

#[tokio::test]
async fn a_killed_server_is_replaced_by_the_next_start() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let mut first = serve(&["--library".as_ref(), library.as_ref()]);
    wait_until_listening(&mut first, &socket);
    let output = first.stop_with("KILL");
    assert!(!output.status.success());
    assert!(socket.exists(), "a killed server leaves its socket behind");

    let mut second = serve(&["--library".as_ref(), library.as_ref()]);
    wait_until_listening(&mut second, &socket);
    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info").await;
    assert_eq!(reply.status, 200);
    assert!(terminate(second).status.success());
}

#[tokio::test]
async fn a_second_server_on_the_same_library_is_refused() {
    let first = TestServer::start().await;
    let output = Command::new(BINARY)
        .arg("serve")
        .arg("--library")
        .arg(first.library())
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{log}");
    assert!(log.contains("in use"), "{log}");
    assert_eq!(first.get("/api/server-info").await.status, 200);
}

#[tokio::test]
async fn the_socket_goes_where_it_is_told() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = scratch.path().join("elsewhere.sock");
    let mut child = serve(&[
        "--library".as_ref(),
        library.as_ref(),
        "--socket".as_ref(),
        socket.as_ref(),
    ]);
    wait_until_listening(&mut child, &socket);
    assert!(!library.join("server.sock").exists());
    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info").await;
    assert_eq!(reply.status, 200);
    assert!(terminate(child).status.success());
    assert!(!socket.exists());
}

#[test]
fn a_socket_path_too_long_fails_and_names_the_option() {
    let scratch = Scratch::new();
    let socket = scratch.path().join("s".repeat(120));
    let output = Command::new(BINARY)
        .arg("serve")
        .arg("--library")
        .arg(scratch.path().join("library"))
        .arg("--socket")
        .arg(&socket)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{log}");
    assert!(log.contains("--socket"), "{log}");
}

#[test]
fn openapi_prints_the_document() {
    let output = Command::new(BINARY).arg("openapi").output().unwrap();
    assert!(output.status.success());
    let printed = String::from_utf8(output.stdout).unwrap();
    let expected = hoard_server::api::openapi().to_pretty_json().unwrap() + "\n";
    assert_eq!(printed, expected);
}
