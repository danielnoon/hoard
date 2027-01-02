//! The bundled server as a child process: run with no window, its standard error kept, its
//! exit reported (docs/design/windows.md, "Starting and watching the server").

use std::io::{self, Read};
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use hoard_api::serve::Upgrade;
use hoard_supervisor::{Event, Lines, Splitter};
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, INFINITE, WaitForSingleObject};

use crate::library::{Message, lock};

/// How long the end of a server is waited for.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// For the last lines of one that exited: a child of its own may hold its standard error
    /// open.
    pub last_lines: Duration,
    /// For one that was killed to be gone.
    pub killed: Duration,
}

/// The app's.
pub const LIMITS: Limits = Limits {
    last_lines: Duration::from_secs(1),
    killed: Duration::from_secs(5),
};

/// A server that was run, until its exit is handled.
#[derive(Debug)]
pub struct Process {
    /// The start that ran it.
    pub generation: u64,
    child: Child,
    /// Open until the server is told to stop. A crash of this process closes it too.
    stdin: Option<ChildStdin>,
    output: Arc<Output>,
    limits: Limits,
}

impl Process {
    /// Runs `command` as the server of `generation`. Its lines are kept in `lines`; what
    /// they say of an upgrade, and the exit, are sent as `messages`.
    pub fn start(
        mut command: Command,
        generation: u64,
        limits: Limits,
        lines: Arc<Mutex<Lines>>,
        messages: Sender<Message>,
    ) -> io::Result<Process> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            // A console that is not shown, which the server's own children share. With none
            // at all, each of them would open a window.
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let started = Instant::now();
        let output = Arc::new(Output {
            generation,
            splitter: Mutex::default(),
            gone: AtomicBool::new(false),
            lines,
            messages,
        });
        if let Err(error) = watch(&mut child, started, limits.last_lines, &output) {
            let _ = child.kill();
            return Err(error);
        }
        Ok(Process {
            generation,
            stdin: child.stdin.take(),
            child,
            output,
            limits,
        })
    }

    /// Tells the server to stop, by closing its standard input.
    pub fn terminate(&mut self) {
        self.stdin = None;
    }

    /// Stops the server at once.
    pub fn kill(&mut self) {
        // Fails only for one that has exited.
        let _ = self.child.kill();
    }

    /// The status of a server whose exit was reported.
    pub fn status(&mut self) -> Option<i32> {
        self.child.wait().ok()?.code()
    }

    /// Waits for a server that was killed to be gone, for [`Limits::killed`] at most, and returns
    /// its status.
    pub fn wait_once_killed(&mut self) -> Option<i32> {
        wait(self.child.as_handle(), Some(self.limits.killed));
        self.child.try_wait().ok()??.code()
    }

    /// A handle of the process, which keeps its number from being given to another.
    pub fn handle(&self) -> io::Result<OwnedHandle> {
        self.child.as_handle().try_clone_to_owned()
    }

    /// Says whether the process is gone, to a thread that waits for something of it.
    pub fn gone(&self) -> impl Fn() -> bool + Send + 'static {
        let output = self.output.clone();
        move || output.gone.load(Ordering::SeqCst)
    }
}

/// Starts the threads that read the standard error of `child` and wait for its exit, and
/// then for its last lines for `last_lines`.
fn watch(
    child: &mut Child,
    started: Instant,
    last_lines: Duration,
    output: &Arc<Output>,
) -> io::Result<()> {
    let mut stderr = child.stderr.take().expect("standard error is piped");
    let process = child.as_handle().try_clone_to_owned()?;
    // Dropped by the reader at the end of the pipe; nothing is sent. The reader may outlive
    // the server: while a child of the server's holds the pipe open, it waits in its read
    // until that child writes or ends. What it then reads is not kept.
    let (reading, read) = mpsc::channel::<()>();
    thread::Builder::new()
        .name("server-output".to_owned())
        .spawn({
            let output = output.clone();
            move || {
                let mut buffer = [0; 4096];
                while let Ok(count @ 1..) = stderr.read(&mut buffer) {
                    if !output.push(&buffer[..count]) {
                        break;
                    }
                }
                drop(reading);
            }
        })?;
    let output = output.clone();
    thread::Builder::new()
        .name("server-exit".to_owned())
        .spawn(move || {
            wait(process.as_handle(), None);
            let ran_for = started.elapsed();
            let _ = read.recv_timeout(last_lines);
            output.finish();
            let generation = output.generation;
            let _ = output.messages.send(Message::Exited {
                generation,
                ran_for,
            });
        })?;
    Ok(())
}

/// Waits until `process` has exited, or for `within`.
fn wait(process: BorrowedHandle<'_>, within: Option<Duration>) {
    let within = within.map_or(INFINITE, |within| within.as_millis() as u32);
    // SAFETY: the handle is open while it is borrowed, and a process's own has the right to
    // wait for it.
    unsafe { WaitForSingleObject(process.as_raw_handle(), within) };
}

/// What a server writes to its standard error, on its way to the lines kept.
#[derive(Debug)]
struct Output {
    generation: u64,
    /// Held while lines are kept and told, so that none is after `gone`.
    splitter: Mutex<Splitter>,
    /// Whether the process has exited and its last lines are kept.
    gone: AtomicBool,
    lines: Arc<Mutex<Lines>>,
    messages: Sender<Message>,
}

impl Output {
    /// Keeps the lines that `bytes` ends. False once the process is gone, and then what a
    /// child of its own goes on writing is not kept.
    fn push(&self, bytes: &[u8]) -> bool {
        let mut splitter = lock(&self.splitter);
        if self.gone.load(Ordering::SeqCst) {
            return false;
        }
        splitter.push(bytes, |line| self.keep(line));
        true
    }

    /// The process is gone: keeps its last line, if that ended with no newline.
    fn finish(&self) {
        let mut splitter = lock(&self.splitter);
        splitter.finish(|line| self.keep(line));
        self.gone.store(true, Ordering::SeqCst);
    }

    fn keep(&self, line: String) {
        let generation = self.generation;
        let event = Upgrade::of_line(&line).map(|upgrade| match upgrade {
            Upgrade::Begins => Event::UpgradeBegan { generation },
            Upgrade::Ends => Event::UpgradeEnded { generation },
        });
        lock(&self.lines).push(line);
        if let Some(event) = event {
            let _ = self.messages.send(Message::Event(event));
        }
    }
}
