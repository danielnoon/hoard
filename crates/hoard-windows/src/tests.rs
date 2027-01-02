//! Each of what the design asks of the watching of the server (docs/design/windows.md,
//! "Starting and watching the server"). They run in CI's `windows` job alone.
//!
//! The server is the real `hoard-server.exe`, or for what that does not do this program run
//! again as [`another_program`].

use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use hoard_api::serve::ServeFailure;
use hoard_core::api::ApiClient;
use hoard_core::http::testing::HANG;
use hoard_core::http::{HttpClient, HttpError, HttpMethod, HttpRequest};
use hoard_core::runtime::Core;
use hoard_pipe::Listener;
use hoard_supervisor::{Action, Event, KEPT_LINES};
use tokio::io::AsyncReadExt;

use crate::library::{Message, lock};
use crate::process::{LIMITS, Limits};
use crate::{BundledLibrary, Failure, LibraryListener, LibraryState};

/// Tells this program, run again, which part it plays.
const PART: &str = "HOARD_WINDOWS_TEST_PART";

/// The library that part is given.
const LIBRARY: &str = "HOARD_WINDOWS_TEST_LIBRARY";

/// Limits that a test never reaches, where what they limit must come first.
const PATIENT: Limits = Limits {
    last_lines: Duration::from_secs(3600),
    killed: Duration::from_secs(3600),
};

/// An empty folder of one test's own, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("hoard-windows-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    /// Where a library can be made.
    fn library(&self) -> PathBuf {
        self.0.join("library")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What a listener is told.
#[derive(Debug, PartialEq)]
enum Told {
    Changed(LibraryState),
    Quit,
}

struct Tells(Mutex<Sender<Told>>);

impl LibraryListener for Tells {
    fn on_change(&self, state: LibraryState) {
        let _ = lock(&self.0).send(Told::Changed(state));
    }

    fn on_quit(&self) {
        let _ = lock(&self.0).send(Told::Quit);
    }
}

/// A library under test. However the test ends, its server is killed and waited for.
struct Watched {
    library: BundledLibrary,
    told: Receiver<Told>,
}

impl Watched {
    /// Starts the real server on `library`.
    fn real(library: &Path) -> Watched {
        Watched::start(|listener| {
            BundledLibrary::start(real_server(), library.to_owned(), listener)
        })
    }

    /// Starts this program as `part` in the server's place.
    fn fake(part: &'static str, library: &Path) -> Watched {
        Watched::fake_within(LIMITS, part, library)
    }

    /// [`Watched::fake`], its end waited for within `limits`.
    fn fake_within(limits: Limits, part: &'static str, library: &Path) -> Watched {
        let library = library.to_owned();
        let serve = {
            let library = library.clone();
            move || this_program_as(part, &library)
        };
        Watched::start(|listener| BundledLibrary::start_with(serve, limits, library, listener))
    }

    fn start(
        start: impl FnOnce(Arc<dyn LibraryListener>) -> io::Result<BundledLibrary>,
    ) -> Watched {
        let (tell, told) = mpsc::channel();
        let library = start(Arc::new(Tells(Mutex::new(tell)))).unwrap();
        Watched { library, told }
    }

    fn next(&self) -> Told {
        let log = || self.library.log().join("\n");
        self.told
            .recv_timeout(HANG)
            .unwrap_or_else(|error| panic!("{error}; the server wrote:\n{}", log()))
    }

    /// The states from now on to the next that is not a start.
    fn settles(&self) -> LibraryState {
        loop {
            match self.next() {
                Told::Changed(LibraryState::Starting { .. }) => {}
                Told::Changed(state) => return state,
                Told::Quit => panic!("it quit"),
            }
        }
    }

    fn is_ready(&self) {
        let state = self.settles();
        assert_eq!(state, LibraryState::Ready, "{:#?}", self.library.log());
    }

    fn send(&self, message: Message) {
        self.library.messages.send(message).unwrap();
    }

    fn last_status(&self) -> Option<i32> {
        *lock(&self.library.shared.last_status)
    }

    /// Kills the server as another program might, unknown to the supervisor.
    fn kill_server(&self) {
        let _ = self.library.messages.send(Message::Perform(Action::Kill));
    }

    fn has_quit(&self) {
        while self.next() != Told::Quit {}
        assert!(self.told.try_recv().is_err(), "told something after it");
    }

    /// Waits until the server has written `line`.
    fn has_written(&self, line: &str) {
        let deadline = Instant::now() + HANG;
        while !self.library.log().iter().any(|kept| kept == line) {
            assert!(Instant::now() < deadline, "{:#?}", self.library.log());
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces a line; the deadline above bounds it"
            )]
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.kill_server();
        self.library.quit();
        // Ends with `Quit`, or at once if that was told already.
        while let Ok(Told::Changed(_)) = self.told.recv_timeout(HANG) {}
    }
}

/// `hoard-server.exe` of the same build: in the nearest folder above this program's.
fn real_server() -> PathBuf {
    env::current_exe()
        .unwrap()
        .ancestors()
        .map(|folder| folder.join("hoard-server.exe"))
        .find(|program| program.is_file())
        .expect("no hoard-server.exe: run `cargo build -p hoard-server` first")
}

/// Whether the library's server answers over `client`.
fn answers(client: Arc<dyn HttpClient>) -> bool {
    let client = ApiClient::local(client);
    let core = Core::new().unwrap();
    let info = core.block_on(async move { client.server_info().await });
    info.unwrap().is_ok()
}

/// What the client says while it has no server.
const NOT_RUNNING: &str = "the library's server is not running";

/// Why `client` could not connect, as it must not.
fn refusal(client: Arc<dyn HttpClient>) -> String {
    let request = HttpRequest::new(HttpMethod::Get, "http://localhost/api/server-info");
    let core = Core::new().unwrap();
    let answer = core.block_on(async move { client.send(request, HANG).await });
    match answer.unwrap() {
        Err(HttpError::Connect { detail }) => detail,
        other => panic!("{other:?}"),
    }
}

/// The file a test makes to let the server of `library` that leaves a child exit.
fn may_exit(library: &Path) -> PathBuf {
    library.with_extension("may-exit")
}

fn this_program_as(part: &str, library: &Path) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(["--exact", "tests::another_program"])
        .args(["--ignored", "--nocapture"])
        .env(PART, part)
        .env(LIBRARY, library);
    command
}

/// No test: what this program does when [`this_program_as`] runs it.
#[test]
#[ignore = "run by the other tests, as a program of its own"]
fn another_program() {
    // Every ignored test was asked for, and not this program.
    let Ok(part) = env::var(PART) else {
        return;
    };
    let library = PathBuf::from(env::var_os(LIBRARY).unwrap());
    let mut log = io::stderr();
    match part.as_str() {
        "writes" => {
            for n in 1..=60 {
                writeln!(log, "line {n}").unwrap();
            }
            write!(log, "last").unwrap();
            std::process::exit(7);
        }
        "leaves a child" => {
            // Waits for the end of the input it shares with this program, which the supervisor
            // closes only once it has handled the exit.
            Command::new("cmd")
                .args(["/c", "set /p line="])
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            for n in 1..=40 {
                writeln!(log, "line {n}").unwrap();
            }
            let deadline = Instant::now() + HANG;
            while !may_exit(&library).exists() {
                assert!(Instant::now() < deadline, "never let go");
                #[allow(
                    clippy::disallowed_methods,
                    reason = "a poll: nothing announces a file; the deadline above bounds it"
                )]
                thread::sleep(Duration::from_millis(10));
            }
            std::process::exit(7);
        }
        "will not stop" => {
            let _ = io::copy(&mut io::stdin(), &mut io::sink());
            writeln!(log, "input closed").unwrap();
            loop {
                thread::park();
            }
        }
        "supervises" => {
            let watched = Watched::real(&library);
            watched.is_ready();
            writeln!(log, "ready").unwrap();
            loop {
                thread::park();
            }
        }
        part => panic!("no such part: {part}"),
    }
}

#[test]
fn a_new_library_is_ready_and_answers_through_its_client() {
    let scratch = Scratch::new();
    let watched = Watched::real(&scratch.library());
    watched.is_ready();
    assert_eq!(watched.library.state(), LibraryState::Ready);
    assert!(answers(watched.library.client()));
    assert_eq!(watched.library.problem(), None);
}

#[test]
fn quitting_lets_the_server_stop_cleanly_and_then_says_so() {
    let scratch = Scratch::new();
    let watched = Watched::real(&scratch.library());
    watched.is_ready();
    watched.library.quit();
    assert_eq!(watched.next(), Told::Changed(LibraryState::Quitting));
    assert_eq!(watched.next(), Told::Quit);
    assert_eq!(watched.last_status(), Some(0));
    let log = watched.library.log();
    assert!(log.last().unwrap().ends_with("stopped"), "{log:#?}");
}

#[test]
fn a_killed_server_is_started_again_and_the_same_client_reaches_it() {
    let scratch = Scratch::new();
    let watched = Watched::real(&scratch.library());
    let client = watched.library.client();
    watched.is_ready();
    assert!(answers(client.clone()));
    watched.kill_server();
    assert_eq!(
        watched.next(),
        Told::Changed(LibraryState::Starting { shown: false })
    );
    watched.is_ready();
    assert!(answers(client));
}

#[test]
fn the_fourth_exit_in_a_row_stops_the_library_until_it_is_tried_again() {
    let scratch = Scratch::new();
    let watched = Watched::real(&scratch.library());
    for _ in 0..4 {
        watched.is_ready();
        watched.kill_server();
    }
    assert_eq!(watched.settles(), LibraryState::Stopped);
    assert_eq!(refusal(watched.library.client()), NOT_RUNNING);

    watched.library.try_again();
    watched.is_ready();
    // The count began anew.
    watched.kill_server();
    watched.is_ready();
}

#[test]
fn a_start_that_takes_a_second_is_shown() {
    let scratch = Scratch::new();
    // It never answers.
    let watched = Watched::fake("will not stop", &scratch.library());
    assert_eq!(
        watched.next(),
        Told::Changed(LibraryState::Starting { shown: true })
    );
}

#[test]
fn a_server_that_cannot_be_asked_could_not_start_and_the_problem_says_why() {
    let scratch = Scratch::new();
    let watched = Watched::fake("will not stop", &scratch.library());
    watched.send(Message::CoreFailed {
        generation: 1,
        problem: "no runtime".to_owned(),
    });
    assert_eq!(
        watched.settles(),
        LibraryState::CouldNotStart(Failure::Other)
    );
    assert_eq!(watched.library.problem().as_deref(), Some("no runtime"));
}

#[test]
fn a_server_not_ready_by_its_deadline_could_not_start_and_the_problem_says_so() {
    let scratch = Scratch::new();
    let watched = Watched::fake("will not stop", &scratch.library());
    watched.send(Message::Event(Event::AnswerDeadline {
        generation: 1,
        wait: 1,
    }));
    assert_eq!(
        watched.settles(),
        LibraryState::CouldNotStart(Failure::Other)
    );
    assert_eq!(
        watched.library.problem().as_deref(),
        Some("the server was not ready within 5 minutes")
    );
}

/// Sends `stop`, which brings `state`, and then an answer of the server that is stopping.
fn an_answer_after(stop: Message, state: LibraryState) {
    let scratch = Scratch::new();
    let watched = Watched::fake("will not stop", &scratch.library());
    watched.send(stop);
    assert_eq!(watched.settles(), state);
    watched.send(Message::Answered {
        generation: 1,
        pipe: format!("{}hoard-windows-test-none", hoard_pipe::PREFIX).into(),
    });
    // The sentinel: told once more when the answer has been handled.
    watched.send(Message::Perform(Action::Draw(state.clone())));
    assert_eq!(watched.settles(), state);
    // A client of that pipe could not connect either, and would say something else.
    assert_eq!(refusal(watched.library.client()), NOT_RUNNING);
}

#[test]
fn an_answer_while_quitting_leaves_no_client() {
    an_answer_after(Message::Event(Event::Quit), LibraryState::Quitting);
}

#[test]
fn an_answer_of_a_server_being_stopped_leaves_no_client() {
    let stop = Message::CoreFailed {
        generation: 1,
        problem: "no runtime".to_owned(),
    };
    an_answer_after(stop, LibraryState::CouldNotStart(Failure::Other));
}

#[test]
fn a_library_another_server_holds_could_not_start() {
    let scratch = Scratch::new();
    let first = Watched::real(&scratch.library());
    first.is_ready();
    let second = Watched::real(&scratch.library());
    let in_use = LibraryState::CouldNotStart(Failure::Serve(ServeFailure::InUse));
    assert_eq!(second.settles(), in_use);
    assert!(answers(first.library.client()));
}

#[test]
fn a_pipe_of_another_process_is_sent_nothing_and_makes_no_library_ready() {
    let scratch = Scratch::new();
    let library = scratch.library();
    fs::create_dir(&library).unwrap();
    let name = hoard_pipe::name(&library).unwrap();
    let core = Core::new().unwrap();
    // This process's, and not the server's.
    let mut listener = core
        .block_on(async move { Listener::first(&name) })
        .unwrap()
        .unwrap();
    let watched = Watched::fake("will not stop", &library);
    let read = core.block_on(async move {
        tokio::time::timeout(HANG, async {
            let mut first = listener.accept().await;
            // It asks again, so it is done with the first.
            let _second = listener.accept().await;
            let mut read = Vec::new();
            // An end and an error are both an end.
            let _ = first.read_to_end(&mut read).await;
            read
        })
        .await
    });
    assert_eq!(read.unwrap().expect("it connects twice"), b"");
    assert!(matches!(
        watched.library.state(),
        LibraryState::Starting { .. }
    ));
}

#[test]
fn a_program_that_cannot_be_run_is_named() {
    let scratch = Scratch::new();
    let program = scratch.0.join("no-server.exe");
    let watched = Watched::start(|listener| {
        BundledLibrary::start(program.clone(), scratch.library(), listener)
    });
    assert_eq!(
        watched.settles(),
        LibraryState::CouldNotStart(Failure::Other)
    );
    let problem = watched.library.problem().unwrap();
    assert!(
        problem.contains(&program.display().to_string()),
        "{problem}"
    );
    // With no server there is nothing to wait for.
    watched.library.quit();
    assert_eq!(watched.next(), Told::Quit);
}

#[test]
fn the_last_lines_of_a_server_that_exits_are_kept() {
    let scratch = Scratch::new();
    let watched = Watched::fake_within(PATIENT, "writes", &scratch.library());
    assert_eq!(
        watched.settles(),
        LibraryState::CouldNotStart(Failure::Other)
    );
    assert_eq!(watched.last_status(), Some(7));
    let mut last: Vec<String> = (62 - KEPT_LINES..=60)
        .map(|n| format!("line {n}"))
        .collect();
    last.push("last".to_owned());
    assert_eq!(watched.library.log(), last);
}

#[test]
fn a_child_that_holds_standard_error_open_does_not_hold_up_the_exit() {
    let scratch = Scratch::new();
    let library = scratch.library();
    let watched = Watched::fake("leaves a child", &library);
    // Read before it exits, since after that its lines are waited for only so long.
    watched.has_written("line 40");
    fs::write(may_exit(&library), "").unwrap();
    assert_eq!(
        watched.settles(),
        LibraryState::CouldNotStart(Failure::Other)
    );
    assert_eq!(watched.last_status(), Some(7));
    let written: Vec<String> = (1..=40).map(|n| format!("line {n}")).collect();
    assert_eq!(watched.library.log(), written);
}

#[test]
fn a_server_that_ignores_its_closed_input_is_killed_at_the_deadline() {
    let scratch = Scratch::new();
    let watched = Watched::fake_within(PATIENT, "will not stop", &scratch.library());
    watched.library.quit();
    watched.has_written("input closed");
    assert_eq!(watched.library.state(), LibraryState::Quitting);
    assert_eq!(watched.last_status(), None);
    watched.send(Message::Event(Event::QuitDeadline));
    watched.has_quit();
    // What `Child::kill` ends a process with.
    assert_eq!(watched.last_status(), Some(1));
}

#[test]
fn a_dropped_library_stops_its_server() {
    let scratch = Scratch::new();
    let (tell, told) = mpsc::channel();
    let listener = Arc::new(Tells(Mutex::new(tell)));
    let library = BundledLibrary::start(real_server(), scratch.library(), listener).unwrap();
    let shared = library.shared.clone();
    while told.recv_timeout(HANG).expect("it starts") != Told::Changed(LibraryState::Ready) {}
    drop(library);
    while told.recv_timeout(HANG).expect("it quits") != Told::Quit {}
    // Not by the kill at the deadline.
    assert_eq!(*lock(&shared.last_status), Some(0));
}

#[test]
fn the_server_of_an_app_that_is_killed_stops_by_itself() {
    /// Killed however the test ends.
    struct App(Child);
    impl Drop for App {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let scratch = Scratch::new();
    let library = scratch.library();
    let mut app = App(this_program_as("supervises", &library)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap());
    let stderr = app.0.stderr.take().unwrap();
    let (tell, ready) = mpsc::channel();
    thread::spawn(move || {
        let mut said = String::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line == "ready" {
                let _ = tell.send(Ok(()));
                return;
            }
            said.push_str(&line);
        }
        let _ = tell.send(Err(said));
    });
    ready.recv_timeout(HANG).unwrap().unwrap();

    // Its server holds the library while the app runs, and lets it go once that is killed.
    let next = Watched::real(&library);
    let in_use = LibraryState::CouldNotStart(Failure::Serve(ServeFailure::InUse));
    assert_eq!(next.settles(), in_use);
    drop(app);
    let deadline = Instant::now() + HANG;
    loop {
        next.library.try_again();
        match next.settles() {
            LibraryState::Ready => break,
            state => assert_eq!(state, in_use),
        }
        assert!(Instant::now() < deadline, "its server goes on");
    }
}
