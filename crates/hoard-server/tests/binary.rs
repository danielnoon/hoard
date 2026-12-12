//! The `hoard-server` binary, run as the desktop app will run it.

mod support;

use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use support::{Scratch, TestServer};

const BINARY: &str = env!("CARGO_BIN_EXE_hoard-server");

/// Given to the servers of tests that are not about the network, so that the default
/// port is never in their way.
const LOCAL_ONLY: &str = "--local-only";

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
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the state the test looks at; the deadline around it bounds the wait"
        )]
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn terminate(running: Running) -> Output {
    running.stop_with("TERM")
}

/// The library's ID as the start log line gives it.
fn logged_library_id(log: &str) -> &str {
    let start = log
        .find("library_id=")
        .unwrap_or_else(|| panic!("no library_id in the log: {log}"))
        + "library_id=".len();
    &log[start..start + 32]
}

/// The library's identity as its database holds it.
fn stored_identity(library: &Path) -> hoard_server::library::Identity {
    let database = rusqlite::Connection::open(library.join("hoard.db")).unwrap();
    hoard_server::library::identity(&database).unwrap()
}

#[tokio::test]
async fn serves_a_new_library_and_stops_cleanly_on_sigterm() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let mut child = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    wait_until_listening(&mut child, &socket);

    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info", None).await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["api_version"], hoard_api::API_VERSION);

    let output = terminate(child);
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {log}", output.status);
    assert!(!socket.exists(), "the socket outlived the server");
    assert!(log.contains(&socket.display().to_string()), "{log}");
    assert_eq!(logged_library_id(&log), stored_identity(&library).id);
    assert!(
        !library.join("hoard.db-wal").exists(),
        "the database was not closed before the server exited"
    );
}

#[tokio::test]
async fn sigint_stops_it_cleanly_too() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let mut child = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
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
    let mut first = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    wait_until_listening(&mut first, &socket);
    let output = first.stop_with("KILL");
    assert!(!output.status.success());
    assert!(socket.exists(), "a killed server leaves its socket behind");
    let first_id = logged_library_id(&String::from_utf8_lossy(&output.stderr)).to_owned();

    let mut second = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    wait_until_listening(&mut second, &socket);
    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info", None).await;
    assert_eq!(reply.status, 200);
    let output = terminate(second);
    assert!(output.status.success());
    // The database came through the kill: the same library, not a new one.
    assert_eq!(
        logged_library_id(&String::from_utf8_lossy(&output.stderr)),
        first_id
    );
}

#[test]
fn a_library_from_a_newer_hoard_is_refused() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    std::fs::create_dir(&library).unwrap();
    rusqlite::Connection::open(library.join("hoard.db"))
        .unwrap()
        .pragma_update(None, "user_version", 9999)
        .unwrap();
    let output = Command::new(BINARY)
        .arg("serve")
        .arg("--library")
        .arg(&library)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(5), "{log}");
    assert!(log.contains("newer Hoard"), "{log}");
    assert!(!library.join("server.sock").exists());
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
    assert_eq!(output.status.code(), Some(3), "{log}");
    assert!(log.contains("in use"), "{log}");
    assert_eq!(first.get("/api/server-info").await.status, 200);
}

#[test]
fn a_library_that_cannot_be_written_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new();
    let parent = scratch.path().join("read-only");
    std::fs::create_dir(&parent).unwrap();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o500)).unwrap();
    let output = Command::new(BINARY)
        .arg("serve")
        .arg("--library")
        .arg(parent.join("library"))
        .arg(LOCAL_ONLY)
        .output()
        .unwrap();
    // So the scratch directory can be removed.
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700)).unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(4), "{log}");
    assert!(log.contains("could not open the library"), "{log}");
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
        LOCAL_ONLY.as_ref(),
    ]);
    wait_until_listening(&mut child, &socket);
    assert!(!library.join("server.sock").exists());
    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info", None).await;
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

/// A port nothing listens on, as far as anyone can tell.
fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Waits until the network listener on `port` accepts connections. It opens just after
/// the socket.
fn wait_until_sharing(running: &mut Running, port: u16) {
    let child = running.child();
    let deadline = Instant::now() + Duration::from_secs(20);
    while TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err() {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("the server exited before it listened on port {port} ({status})");
        }
        assert!(
            Instant::now() < deadline,
            "port {port} did not open in time"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the state the test looks at; the deadline around it bounds the wait"
        )]
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test]
async fn serves_on_the_network_on_the_port_it_is_told() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let port = free_port().to_string();
    let mut child = serve(&[
        "--library".as_ref(),
        library.as_ref(),
        "--port".as_ref(),
        port.as_ref(),
    ]);
    wait_until_listening(&mut child, &socket);
    let port: u16 = port.parse().unwrap();
    wait_until_sharing(&mut child, port);
    let tcp = support::Tcp {
        port,
        authorization: None,
    };
    let reply = tcp.get("/api/server-info").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["api_version"], hoard_api::API_VERSION);
    assert_eq!(tcp.get("/api/me").await.status, 401);
    let output = terminate(child);
    assert!(output.status.success(), "{}", output.status);
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).expect("the port is free again");
}

#[test]
fn a_port_in_use_fails_and_names_the_port() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let taken = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let output = Command::new(BINARY)
        .arg("serve")
        .arg("--library")
        .arg(&library)
        .args(["--port", &port])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    // A failure with no status of its own.
    assert_eq!(output.status.code(), Some(1), "{log}");
    assert!(log.contains(&format!("port {port}")), "{log}");
    assert!(!library.join("server.sock").exists());
}

#[tokio::test]
async fn local_only_leaves_the_network_closed() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let port = free_port();
    let mut child = serve(&[
        "--library".as_ref(),
        library.as_ref(),
        "--port".as_ref(),
        port.to_string().as_ref(),
        LOCAL_ONLY.as_ref(),
    ]);
    wait_until_listening(&mut child, &socket);
    let reply = support::request(&socket, hyper::Method::GET, "/api/sharing", None).await;
    assert_eq!(reply.json()["on"], false, "{reply:?}");
    TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap_err();
    assert!(terminate(child).status.success());
}

#[test]
fn openapi_prints_the_document() {
    let output = Command::new(BINARY).arg("openapi").output().unwrap();
    assert!(output.status.success());
    let printed = String::from_utf8(output.stdout).unwrap();
    let expected = hoard_server::api::openapi().to_pretty_json().unwrap() + "\n";
    assert_eq!(printed, expected);
}

/// Runs `hoard-server invite` on `library` for a user called Sam.
fn invite(library: &Path, extra: &[&str]) -> Output {
    Command::new(BINARY)
        .arg("invite")
        .arg("--library")
        .arg(library)
        .args(["--name", "Sam", "--role", "editor"])
        .args(extra)
        .output()
        .unwrap()
}

#[tokio::test]
async fn an_invite_from_the_command_line_pairs_a_device() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let port = free_port();
    let mut child = serve(&[
        "--library".as_ref(),
        library.as_ref(),
        "--port".as_ref(),
        port.to_string().as_ref(),
    ]);
    wait_until_listening(&mut child, &socket);
    wait_until_sharing(&mut child, port);

    let output = invite(&library, &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let link = stdout.trim();
    let rest = link.strip_prefix("hoard://pair?at=").expect(link);
    let (at, code) = rest.split_once("&code=").expect(link);
    assert_eq!(code.len(), 32, "{link}");
    // The address is one of this machine's, on the port served; follow it as a device
    // would, over loopback.
    assert!(at.ends_with(&format!("%3A{port}")), "{link}");

    let tcp = support::Tcp {
        port,
        authorization: None,
    };
    let read = tcp
        .send(
            hyper::Method::POST,
            "/api/codes/read",
            Some(serde_json::json!({"code": code})),
        )
        .await;
    assert_eq!(read.status, 200, "{read:?}");
    assert_eq!(read.json()["user_name"], "Sam");
    assert_eq!(read.json()["role"], "editor");
    let used = tcp
        .send(
            hyper::Method::POST,
            "/api/codes/use",
            Some(serde_json::json!({"code": code, "device_name": "Phone"})),
        )
        .await;
    assert_eq!(used.status, 200, "{used:?}");
    let token = used.json()["token"].as_str().unwrap().to_owned();
    let me = support::Tcp {
        port,
        authorization: Some(format!("Bearer {token}")),
    }
    .get("/api/me")
    .await;
    assert_eq!(me.json()["user"]["name"], "Sam", "{me:?}");

    // A name taken now is refused, with the API's message.
    let output = invite(&library, &[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("name"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(terminate(child).status.success());
}

#[test]
fn an_invite_with_no_server_running_says_so() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    std::fs::create_dir_all(&library).unwrap();
    let output = invite(&library, &[]);
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("No server is running"), "{message}");
}

#[tokio::test]
async fn an_invite_to_a_local_only_server_says_the_listener_is_closed() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = library.join("server.sock");
    let mut child = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    wait_until_listening(&mut child, &socket);
    let output = invite(&library, &[]);
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("listener is closed"), "{message}");
    assert!(output.stdout.is_empty());
    assert!(terminate(child).status.success());
}
