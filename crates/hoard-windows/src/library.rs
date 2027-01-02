//! The library on this PC: one thread that owns the supervisor, the present server and the
//! timers, and does what the supervisor answers (docs/design/windows.md, "Starting and
//! watching the server").

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use hoard_core::http::{HttpClient, LocalHttpClient, PipeServer};
use hoard_supervisor::{ANSWER_DEADLINE, Action, Event, LibraryState, Lines, Supervisor};

use crate::client::{BundledClient, wait_for_answer};
use crate::process::{LIMITS, Limits, Process};

/// Told what the bundled library does, on the supervising thread. Must not block, and must
/// not panic: that ends the supervising thread, and with it the server.
pub trait LibraryListener: Send + Sync {
    fn on_change(&self, state: LibraryState);
    /// The server is gone after `quit`: the app may exit. Called once, last.
    fn on_quit(&self);
}

/// The library on this PC: `hoard-server.exe` as a child, watched. Dropping it is
/// [`BundledLibrary::quit`], without waiting.
pub struct BundledLibrary {
    pub(crate) shared: Arc<Shared>,
    pub(crate) messages: Sender<Message>,
}

impl BundledLibrary {
    /// Starts `program` on `library`. An error only if no thread could be made.
    pub fn start(
        program: PathBuf,
        library: PathBuf,
        listener: Arc<dyn LibraryListener>,
    ) -> io::Result<BundledLibrary> {
        let serve = {
            let library = library.clone();
            move || {
                let mut command = Command::new(&program);
                command.arg("serve").arg("--library").arg(&library);
                command.args(["--local-only", "--stop-when-stdin-closes"]);
                command
            }
        };
        BundledLibrary::start_with(serve, LIMITS, library, listener)
    }

    /// [`BundledLibrary::start`], with the server that `serve` says how to run and `limits` of
    /// its end.
    pub(crate) fn start_with(
        serve: impl Fn() -> Command + Send + 'static,
        limits: Limits,
        library: PathBuf,
        listener: Arc<dyn LibraryListener>,
    ) -> io::Result<BundledLibrary> {
        let shared = Arc::new(Shared {
            state: Mutex::new(Supervisor::new().state().clone()),
            problem: Mutex::default(),
            lines: Arc::default(),
            client: Arc::default(),
            #[cfg(test)]
            last_status: Mutex::default(),
        });
        let (messages, received) = mpsc::channel();
        let supervising = Supervising {
            supervisor: Supervisor::new(),
            process: None,
            timers: Vec::new(),
            queue: VecDeque::new(),
            over: false,
            serve: Box::new(serve),
            limits,
            library,
            listener,
            shared: shared.clone(),
            messages: messages.clone(),
        };
        thread::Builder::new()
            .name("library".to_owned())
            .spawn(move || supervising.run(&received))?;
        Ok(BundledLibrary { shared, messages })
    }

    pub fn state(&self) -> LibraryState {
        lock(&self.shared.state).clone()
    }

    /// Reaches the present server and no other process, across restarts;
    /// [`hoard_core::http::HttpError::Connect`] while there is none.
    pub fn client(&self) -> Arc<dyn HttpClient> {
        self.shared.client.clone()
    }

    /// Starts afresh a library that could not start or stopped.
    pub fn try_again(&self) {
        self.tell(Event::TryAgain);
    }

    /// Stops the server; [`LibraryListener::on_quit`] says when it is gone.
    pub fn quit(&self) {
        self.tell(Event::Quit);
    }

    /// The last lines the servers wrote, oldest first, across restarts.
    pub fn log(&self) -> Vec<String> {
        lock(&self.shared.lines).iter().map(str::to_owned).collect()
    }

    /// Why the last start failed, where the app knows more than the server said.
    pub fn problem(&self) -> Option<String> {
        lock(&self.shared.problem).clone()
    }

    fn tell(&self, event: Event) {
        // Fails only once it has quit.
        let _ = self.messages.send(Message::Event(event));
    }
}

impl Drop for BundledLibrary {
    fn drop(&mut self) {
        self.quit();
    }
}

impl fmt::Debug for BundledLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BundledLibrary")
            .field("state", &self.state())
            .finish_non_exhaustive()
    }
}

/// What the supervising thread writes and everyone may read.
pub(crate) struct Shared {
    state: Mutex<LibraryState>,
    problem: Mutex<Option<String>>,
    lines: Arc<Mutex<Lines>>,
    client: Arc<BundledClient>,
    /// The status of the last server whose end was seen.
    #[cfg(test)]
    pub(crate) last_status: Mutex<Option<i32>>,
}

/// What the supervising thread is told.
#[derive(Debug)]
pub enum Message {
    Event(Event),
    /// The server of `generation` exited, after running for `ran_for`.
    Exited {
        generation: u64,
        ran_for: Duration,
    },
    /// The server of `generation` answered, on `pipe`.
    Answered {
        generation: u64,
        pipe: OsString,
    },
    /// The server of `generation` could not be asked.
    CoreFailed {
        generation: u64,
        problem: String,
    },
    /// Does `Action` unasked, as something outside the app might.
    #[cfg(test)]
    Perform(Action),
}

/// The supervising thread's own: everything that changes.
struct Supervising {
    supervisor: Supervisor,
    /// The present server, until its exit is handled.
    process: Option<Process>,
    timers: Vec<(Instant, Event)>,
    /// Events that arose while others were being handled.
    queue: VecDeque<Event>,
    /// Whether the supervisor has said to quit.
    over: bool,
    /// How the server is run.
    serve: Box<dyn Fn() -> Command + Send>,
    limits: Limits,
    library: PathBuf,
    listener: Arc<dyn LibraryListener>,
    shared: Arc<Shared>,
    /// Given to the threads around a server.
    messages: Sender<Message>,
}

impl Supervising {
    fn run(mut self, messages: &Receiver<Message>) {
        let actions = self.supervisor.start();
        self.perform_all(actions);
        while !self.over {
            match self.next(messages) {
                Message::Event(event) => self.handle(event),
                Message::Exited {
                    generation,
                    ran_for,
                } => self.exited(generation, ran_for),
                Message::Answered { generation, pipe } => self.answered(generation, pipe),
                Message::CoreFailed {
                    generation,
                    problem,
                } => self.core_failed(generation, problem),
                #[cfg(test)]
                Message::Perform(action) => self.perform(action),
            }
        }
        self.listener.on_quit();
    }

    /// Waits for the next message, or the event of the next timer. A message that is there
    /// already comes before a timer that is due.
    fn next(&mut self, messages: &Receiver<Message>) -> Message {
        let next = (0..self.timers.len()).min_by_key(|&timer| self.timers[timer].0);
        let Some(next) = next else {
            return messages.recv().expect("this thread holds a sender");
        };
        let left = self.timers[next]
            .0
            .saturating_duration_since(Instant::now());
        messages
            .recv_timeout(left)
            .unwrap_or_else(|_| Message::Event(self.timers.swap_remove(next).1))
    }

    fn handle(&mut self, event: Event) {
        self.queue.push_back(event);
        self.perform_all(Vec::new());
    }

    /// Does `actions`, then handles the events queued meanwhile.
    fn perform_all(&mut self, actions: Vec<Action>) {
        for action in actions {
            self.perform(action);
        }
        while let Some(event) = self.queue.pop_front() {
            for action in self.supervisor.handle(event) {
                self.perform(action);
            }
        }
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::Spawn { generation } => self.spawn(generation),
            Action::MakeCore { generation } => self.wait_for_answer(generation),
            Action::NoAnswer => self.problem(format!(
                "the server was not ready within {} minutes",
                ANSWER_DEADLINE.as_secs() / 60
            )),
            Action::Terminate => {
                if let Some(process) = &mut self.process {
                    process.terminate();
                }
            }
            Action::Kill => {
                if let Some(process) = &mut self.process {
                    process.kill();
                }
            }
            Action::After(delay, event) => self.timers.push((Instant::now() + delay, event)),
            Action::Exit => {
                self.over = true;
                self.shared.client.set(None);
                // Still there only when it has just been killed.
                if let Some(mut process) = self.process.take() {
                    let _status = process.wait_once_killed();
                    #[cfg(test)]
                    self.ended(_status);
                }
            }
            Action::Draw(state) => {
                *lock(&self.shared.state) = state.clone();
                self.listener.on_change(state);
            }
        }
    }

    fn spawn(&mut self, generation: u64) {
        let command = (self.serve)();
        let program = PathBuf::from(command.get_program());
        let (lines, messages) = (self.shared.lines.clone(), self.messages.clone());
        let event = match Process::start(command, generation, self.limits, lines, messages) {
            Ok(process) => {
                self.process = Some(process);
                *lock(&self.shared.problem) = None;
                Event::Spawned
            }
            Err(error) => {
                self.problem(format!("could not run {}: {error}", program.display()));
                Event::SpawnFailed
            }
        };
        self.queue.push_back(event);
    }

    fn wait_for_answer(&mut self, generation: u64) {
        let Some(process) = self.present(generation) else {
            return;
        };
        let gone = process.gone();
        let waiting = process.handle().and_then(|server| {
            let (library, messages) = (self.library.clone(), self.messages.clone());
            wait_for_answer(library, server, generation, gone, messages)
        });
        if let Err(error) = waiting {
            self.problem(format!("could not wait for the server: {error}"));
            self.queue.push_back(Event::CoreFailed { generation });
        }
    }

    /// The server of `generation` if it is the present one.
    fn present(&self, generation: u64) -> Option<&Process> {
        self.process
            .as_ref()
            .filter(|process| process.generation == generation)
    }

    fn exited(&mut self, generation: u64, ran_for: Duration) {
        if self.present(generation).is_none() {
            return;
        }
        self.shared.client.set(None);
        let code = self.process.take().and_then(|mut gone| gone.status());
        #[cfg(test)]
        self.ended(code);
        self.handle(Event::Exited { code, ran_for });
    }

    fn answered(&mut self, generation: u64, pipe: OsString) {
        let Some(process) = self.present(generation) else {
            return;
        };
        match process.handle() {
            Ok(server) => {
                // Not the client that asked: its connections are of a runtime that is going.
                let client = LocalHttpClient::named_pipe(pipe, PipeServer::Process(server));
                // There before the listener hears that the library is ready.
                self.shared.client.set(Some(Arc::new(client)));
                self.handle(Event::CoreMade { generation });
                // The server is being stopped, and its answer came too late.
                if *self.supervisor.state() != LibraryState::Ready {
                    self.shared.client.set(None);
                }
            }
            Err(error) => {
                self.core_failed(generation, format!("could not reach the server: {error}"));
            }
        }
    }

    fn core_failed(&mut self, generation: u64, problem: String) {
        if self.present(generation).is_some() {
            self.problem(problem);
            self.handle(Event::CoreFailed { generation });
        }
    }

    fn problem(&self, problem: String) {
        *lock(&self.shared.problem) = Some(problem);
    }

    #[cfg(test)]
    fn ended(&self, status: Option<i32>) {
        *lock(&self.shared.last_status) = status;
    }
}

/// Locks `mutex`, whatever became of who held it last: each holds a value that is whole
/// between any two writes.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
