//! The `hoard-server` binary, run as the desktop app will run it.

mod support;

use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use hoard_api::serve::Upgrade;
use hoard_server::local_endpoint::default_path;
use support::{HANG, Scratch, TestServer, endpoint_answers, endpoint_is_gone};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use hoard_server::scratch::Unwritable;

const BINARY: &str = env!("CARGO_BIN_EXE_hoard-server");

/// Given to the servers of tests that are not about the network, so that the default
/// port is never in their way.
const LOCAL_ONLY: &str = "--local-only";

/// Has the server stop when its standard input closes.
const STOP_WITH_STDIN: &str = "--stop-when-stdin-closes";

/// A running `hoard-server serve`, killed if a test ends without stopping it.
struct Running(Option<Child>);

impl Running {
    fn child(&mut self) -> &mut Child {
        self.0.as_mut().unwrap()
    }

    /// Sends `signal` (as `kill` names it) and waits for the server to exit.
    #[cfg(unix)]
    fn stop_with(self, signal: &str) -> Output {
        let status = Command::new("kill")
            .args([
                &format!("-{signal}"),
                &self.0.as_ref().unwrap().id().to_string(),
            ])
            .status()
            .unwrap();
        assert!(status.success());
        self.output()
    }

    /// Closes the server's standard input and waits for it to exit.
    fn close_stdin(mut self) -> Output {
        drop(self.child().stdin.take().expect("its input is piped"));
        self.output()
    }

    /// Kills the server outright and waits for it to be gone.
    fn kill(mut self) -> Output {
        self.child().kill().unwrap();
        self.output()
    }

    /// Waits for the server to exit, however it was told to.
    fn output(mut self) -> Output {
        self.0.take().unwrap().wait_with_output().unwrap()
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

/// A server that [`terminate`] stops: by a signal, or on Windows, which has none for a
/// child, by closing its input.
fn serve(args: &[&std::ffi::OsStr]) -> Running {
    let mut command = command(args);
    if cfg!(windows) {
        command.arg(STOP_WITH_STDIN).stdin(Stdio::piped());
    }
    Running(Some(command.spawn().unwrap()))
}

/// `hoard-server serve` with `args`, its log piped.
fn command(args: &[&std::ffi::OsStr]) -> Command {
    let mut command = Command::new(BINARY);
    command
        .arg("serve")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

/// Waits until the endpoint of the library at `library` accepts connections, as the app
/// will, and returns where it is.
fn wait_until_serving(running: &mut Running, library: &Path) -> PathBuf {
    // On Windows a library has a name for its pipe only once it exists.
    wait_until_listening(running, || default_path(library).ok())
}

/// Waits until the endpoint that `socket` gives accepts connections, and returns it.
fn wait_until_listening(running: &mut Running, socket: impl Fn() -> Option<PathBuf>) -> PathBuf {
    let child = running.child();
    let deadline = Instant::now() + HANG;
    loop {
        if let Some(socket) = socket()
            && endpoint_answers(&socket)
        {
            return socket;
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
            reason = "a poll: nothing announces that the server listens; the deadline above bounds it"
        )]
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Stops a server made by [`serve`] cleanly.
fn terminate(running: Running) -> Output {
    #[cfg(unix)]
    return running.stop_with("TERM");
    #[cfg(windows)]
    return running.close_stdin();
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
async fn serves_a_new_library_and_stops_cleanly() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let mut child = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    let socket = wait_until_serving(&mut child, &library);

    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info", None).await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["api_version"], hoard_api::API_VERSION);

    let output = terminate(child);
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {log}", output.status);
    assert!(endpoint_is_gone(&socket), "the socket outlived the server");
    assert!(log.contains(&socket.display().to_string()), "{log}");
    assert_eq!(logged_library_id(&log), stored_identity(&library).id);
    assert!(
        !library.join("hoard.db-wal").exists(),
        "the database was not closed before the server exited"
    );
}

/// The app sets no time limit between these two lines of the log.
#[test]
fn it_says_when_it_upgrades_its_database_and_says_nothing_of_it_otherwise() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let said = || {
        let mut child = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
        wait_until_serving(&mut child, &library);
        let output = terminate(child);
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{}: {log}", output.status);
        log.lines().filter_map(Upgrade::of_line).collect::<Vec<_>>()
    };
    assert_eq!(said(), [], "a new library");

    // One version back, so that 0026 runs again, without the columns it adds.
    let database = rusqlite::Connection::open(library.join("hoard.db")).unwrap();
    let version: i64 = database
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        version, 26,
        "a migration was added: take out here what it makes, and set this library back past it"
    );
    database
        .execute_batch(
            "DROP INDEX pages_pending;
             DROP INDEX pages_by_pending_by;
             ALTER TABLE pages DROP COLUMN pending;
             ALTER TABLE pages DROP COLUMN pending_by;
             ALTER TABLE pages DROP COLUMN pending_device;",
        )
        .unwrap();
    database.pragma_update(None, "user_version", 25).unwrap();
    drop(database);

    assert_eq!(said(), [Upgrade::Begins, Upgrade::Ends]);
    assert_eq!(said(), [], "an up-to-date library");
}

/// The app's way to stop it, on every system.
#[tokio::test]
async fn it_stops_cleanly_when_its_input_closes_if_told_to() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let mut child = Running(Some(
        command(&[
            "--library".as_ref(),
            library.as_ref(),
            LOCAL_ONLY.as_ref(),
            STOP_WITH_STDIN.as_ref(),
        ])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap(),
    ));
    let socket = wait_until_serving(&mut child, &library);
    // What comes on the input is not a word to stop.
    std::io::Write::write_all(child.child().stdin.as_mut().unwrap(), b"go on\n").unwrap();
    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info", None).await;
    assert_eq!(reply.status, 200);

    let output = child.close_stdin();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {log}", output.status);
    assert!(log.contains("stopped"), "{log}");
    assert!(endpoint_is_gone(&socket));
    assert!(!library.join("hoard.db-wal").exists());
}

/// The end of the process must not cut off an answer that the client is still to read.
#[tokio::test]
async fn an_answer_not_read_yet_outlives_the_server_or_is_waited_for() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let mut child = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    let socket = wait_until_serving(&mut child, &library);
    // Tags of the longest names, for an answer of over 200 KiB. A pipe holds 64 KiB, and the
    // client's end reads as much ahead.
    for n in 100..500 {
        let name = format!("{n}{}", "\u{10000}".repeat(125));
        let tag = serde_json::json!({ "name": name });
        let made = support::request(&socket, hyper::Method::POST, "/api/tags", Some(tag)).await;
        assert_eq!(made.status, 201, "{made:?}");
    }
    let tags = "/api/tags?offset=0&limit=500";
    let whole = support::request(&socket, hyper::Method::GET, tags, None).await;
    assert_eq!(whole.status, 200);
    assert!(whole.body.len() > 200 * 1024, "{}", whole.body.len());

    let mut client = hoard_server::local_endpoint::connect(&socket)
        .await
        .unwrap();
    let request = format!("GET {tags} HTTP/1.1\r\nhost: localhost\r\n\r\n");
    client.write_all(request.as_bytes()).await.unwrap();
    // The answer is on its way. Nothing more is read before the process has ended.
    let mut answer = vec![0; 12];
    client.read_exact(&mut answer).await.unwrap();
    assert_eq!(answer, b"HTTP/1.1 200");
    let output = terminate(child);
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {log}", output.status);

    // An error where the server threw the rest away.
    let _ = client.read_to_end(&mut answer).await;
    let arrived = answer.ends_with(&whole.body);
    let waited_for = log.contains("connections still open");
    assert!(
        arrived || waited_for,
        "{} bytes arrived of an answer of {}: {log}",
        answer.len(),
        whole.body.len()
    );
}

#[tokio::test]
async fn an_input_closed_from_the_start_does_not_stop_it_unless_told_to() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let mut child = Running(Some(
        command(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()])
            .stdin(Stdio::null())
            .spawn()
            .unwrap(),
    ));
    let socket = wait_until_serving(&mut child, &library);
    // Told to stop, it would be so before it answered anything.
    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info", None).await;
    assert_eq!(reply.status, 200);
    assert!(child.child().try_wait().unwrap().is_none());
}

#[cfg(unix)] // Windows' own signal is tested below.
#[tokio::test]
async fn sigint_stops_it_cleanly_too() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let mut child = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    let socket = wait_until_serving(&mut child, &library);
    let output = child.stop_with("INT");
    assert!(output.status.success(), "{}", output.status);
    assert!(endpoint_is_gone(&socket));
}

/// What Ctrl-Break in its console does; a program can send it to another only by the group
/// that one leads.
#[cfg(windows)]
#[tokio::test]
async fn ctrl_break_stops_it_cleanly_too() {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Console::{
        AllocConsole, CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent,
    };
    use windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP;

    // The event reaches only processes on this one's console, which it may lack.
    // SAFETY: takes nothing, and fails, changing nothing, where there is one.
    unsafe { AllocConsole() };
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let mut child = Running(Some(
        command(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()])
            .stdin(Stdio::null())
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .unwrap(),
    ));
    let socket = wait_until_serving(&mut child, &library);
    // SAFETY: takes two numbers. The child leads the group of its own number, and is not
    // waited for yet, so the number is still its.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.child().id()) };
    assert_ne!(sent, 0, "{}", std::io::Error::last_os_error());
    let output = child.output();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{}: {log}", output.status);
    assert!(log.contains("stopped"), "{log}");
    assert!(endpoint_is_gone(&socket));
}

#[tokio::test]
async fn a_killed_server_is_replaced_by_the_next_start() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let mut first = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    let socket = wait_until_serving(&mut first, &library);
    let output = first.kill();
    assert!(!output.status.success());
    // A pipe goes with the process that made it.
    assert_eq!(
        endpoint_is_gone(&socket),
        cfg!(windows),
        "a killed server leaves its socket"
    );
    let first_id = logged_library_id(&String::from_utf8_lossy(&output.stderr)).to_owned();

    let mut second = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    let socket = wait_until_serving(&mut second, &library);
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
    assert!(endpoint_is_gone(&default_path(&library).unwrap()));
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
    let scratch = Scratch::new();
    let parent = scratch.path().join("read-only");
    std::fs::create_dir(&parent).unwrap();
    let _unwritable =
        Unwritable::new(&parent).expect("the tests run as a user whom permissions stop");
    let output = Command::new(BINARY)
        .arg("serve")
        .arg("--library")
        .arg(parent.join("library"))
        .arg(LOCAL_ONLY)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(4), "{log}");
    assert!(log.contains("could not open the library"), "{log}");
}

#[tokio::test]
async fn the_socket_goes_where_it_is_told() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let socket = support::an_endpoint(&scratch);
    let mut child = serve(&[
        "--library".as_ref(),
        library.as_ref(),
        "--socket".as_ref(),
        socket.as_ref(),
        LOCAL_ONLY.as_ref(),
    ]);
    wait_until_listening(&mut child, || Some(socket.clone()));
    assert!(endpoint_is_gone(&default_path(&library).unwrap()));
    let reply = support::request(&socket, hyper::Method::GET, "/api/server-info", None).await;
    assert_eq!(reply.status, 200);
    assert!(terminate(child).status.success());
    assert!(endpoint_is_gone(&socket));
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
    let deadline = Instant::now() + HANG;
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
            reason = "a poll: nothing announces that the port opened; the deadline above bounds it"
        )]
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test]
async fn serves_on_the_network_on_the_port_it_is_told() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let port = free_port().to_string();
    let mut child = serve(&[
        "--library".as_ref(),
        library.as_ref(),
        "--port".as_ref(),
        port.as_ref(),
    ]);
    wait_until_serving(&mut child, &library);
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
    assert!(endpoint_is_gone(&default_path(&library).unwrap()));
}

#[tokio::test]
async fn local_only_leaves_the_network_closed() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let port = free_port();
    let mut child = serve(&[
        "--library".as_ref(),
        library.as_ref(),
        "--port".as_ref(),
        port.to_string().as_ref(),
        LOCAL_ONLY.as_ref(),
    ]);
    let socket = wait_until_serving(&mut child, &library);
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
    let port = free_port();
    let advertised = format!("http://127.0.0.1:{port}");
    let mut child = serve(&[
        "--library".as_ref(),
        library.as_ref(),
        "--port".as_ref(),
        port.to_string().as_ref(),
        "--advertise-address".as_ref(),
        advertised.as_ref(),
    ]);
    wait_until_serving(&mut child, &library);
    wait_until_sharing(&mut child, port);

    let output = invite(&library, &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let link = stdout.trim();
    let rest = link.strip_prefix("hoard://pair?to=").expect(link);
    let (at, code) = rest.split_once("&code=").expect(link);
    assert_eq!(code.len(), 32, "{link}");
    assert_eq!(at, format!("http%3A%2F%2F127.0.0.1%3A{port}"), "{link}");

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
    let mut child = serve(&["--library".as_ref(), library.as_ref(), LOCAL_ONLY.as_ref()]);
    wait_until_serving(&mut child, &library);
    let output = invite(&library, &[]);
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("listener is closed"), "{message}");
    assert!(output.stdout.is_empty());
    assert!(terminate(child).status.success());
}
