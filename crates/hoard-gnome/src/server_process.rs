//! The bundled server as a child process: run with a parent-death signal, its standard
//! error passed on and its last lines kept, its exit reported, and whether it is what
//! answers on a socket (docs/design/gnome.md, the bundled server's lifetime).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures_util::future::{Either, select};
use gtk::prelude::*;
use gtk::{gio, glib};
use rustix::process::Signal;

/// How many of the server's last lines are kept for Copy Details.
pub const KEPT_LINES: usize = 50;

/// The most bytes of one line that are held: what is past them is dropped.
const MAX_LINE: usize = 4096;

/// The most read after the server has exited: a pipe's capacity, so whatever it left is
/// in it, and a child of its own that goes on writing cannot hold the exit up.
const PIPE_CAPACITY: usize = 64 * 1024;

/// Makes whole lines of the bytes read from standard error.
#[derive(Debug, Default)]
struct Splitter {
    /// The line being read, at most [`MAX_LINE`] bytes of it.
    line: Vec<u8>,
    /// Whether some of that line was dropped.
    cut: bool,
}

impl Splitter {
    /// Gives `whole` each line that `bytes` ends.
    fn push(&mut self, bytes: &[u8], mut whole: impl FnMut(String)) {
        for part in bytes.split_inclusive(|&byte| byte == b'\n') {
            let (text, ended) = match part.strip_suffix(b"\n") {
                Some(text) => (text, true),
                None => (part, false),
            };
            let room = MAX_LINE - self.line.len();
            self.cut |= text.len() > room;
            self.line.extend_from_slice(&text[..text.len().min(room)]);
            if ended {
                whole(self.take());
            }
        }
    }

    /// Gives `whole` the last line, if it ended with no newline.
    fn finish(&mut self, mut whole: impl FnMut(String)) {
        if !self.line.is_empty() {
            whole(self.take());
        }
    }

    /// The line held, with "…" after its last whole character if it was cut.
    fn take(&mut self) -> String {
        let cut = std::mem::take(&mut self.cut);
        // The last byte that begins a character, and how long that character is.
        if cut && let Some(start) = self.line.iter().rposition(|&byte| byte & 0xC0 != 0x80) {
            let length = match self.line[start] {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => 1,
            };
            if start + length > self.line.len() {
                self.line.truncate(start);
            }
        }
        let mut line = String::from_utf8_lossy(&self.line).into_owned();
        self.line.clear();
        if cut {
            line.push('…');
        }
        line
    }
}

/// Reads what `stream` has now: 0 at its end.
fn read(stream: &gio::PollableInputStream, buffer: &mut [u8]) -> Result<usize, glib::Error> {
    let count = stream.read_nonblocking(buffer, gio::Cancellable::NONE)?;
    Ok(usize::try_from(count).unwrap_or(0))
}

/// Whether the process `pid` is the one that listens on `socket`. Any failure is no, as
/// is a process this one cannot see.
pub fn answers_as(socket: &Path, pid: i32) -> bool {
    let Ok(stream) = UnixStream::connect(socket) else {
        return false;
    };
    gio::Socket::from_fd(stream.into())
        .and_then(|socket| socket.credentials())
        .and_then(|credentials| credentials.unix_pid())
        .is_ok_and(|peer| peer == pid)
}

/// The last [`KEPT_LINES`] lines the server wrote to its standard error.
#[derive(Debug, Default)]
pub struct Lines(VecDeque<String>);

impl Lines {
    pub fn push(&mut self, line: String) {
        if self.0.len() == KEPT_LINES {
            self.0.pop_front();
        }
        self.0.push_back(line);
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

/// How a server ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    /// Its exit status, or none when a signal killed it.
    pub code: Option<i32>,
    /// How long it ran.
    pub ran_for: Duration,
}

/// A running server.
#[derive(Debug)]
pub struct ServerProcess {
    subprocess: gio::Subprocess,
}

impl ServerProcess {
    /// Runs `argv`. Each line of its standard error is written to this program's, kept in
    /// `lines` and given to `on_line`, on the thread-default main context. The future ends with the
    /// exit, once what the server had written by then is read: a child of its own that
    /// holds standard error open is not waited for.
    pub fn spawn(
        argv: &[OsString],
        lines: Rc<RefCell<Lines>>,
        mut on_line: impl FnMut(&str) + 'static,
    ) -> Result<(ServerProcess, impl Future<Output = Exit> + 'static), glib::Error> {
        let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDERR_PIPE);
        // In the child, before it runs the server: if this app dies, even by SIGKILL,
        // the server is told to stop, and does not hold the library's lock.
        launcher.set_child_setup(|| {
            let _ = rustix::process::set_parent_process_death_signal(Some(Signal::TERM));
        });
        let argv: Vec<&OsStr> = argv.iter().map(OsString::as_os_str).collect();
        let subprocess = launcher.spawn(&argv)?;
        let started = Instant::now();
        let stderr = subprocess
            .stderr_pipe()
            .expect("standard error was asked for as a pipe")
            .dynamic_cast::<gio::PollableInputStream>()
            .expect("a pipe can be polled");
        let exited = {
            let subprocess = subprocess.clone();
            async move {
                let mut splitter = Splitter::default();
                let mut buffer = [0; 4096];
                let mut pass_on = |line: String| {
                    eprintln!("{line}");
                    lines.borrow_mut().push(line.clone());
                    on_line(&line);
                };
                // Waiting fails only when cancelled, and nothing cancels it.
                let mut wait = subprocess.wait_future();
                let ran_for = loop {
                    // Waiting until there is something to read can be given up without
                    // losing bytes, as a pending read could not.
                    let ready = stderr
                        .create_source_future(gio::Cancellable::NONE, glib::Priority::DEFAULT);
                    match select(ready, wait).await {
                        Either::Left(((), rest)) => match read(&stderr, &mut buffer) {
                            Ok(count) if count > 0 => {
                                splitter.push(&buffer[..count], &mut pass_on);
                                wait = rest;
                            }
                            Err(error) if error.matches(gio::IOErrorEnum::WouldBlock) => {
                                wait = rest;
                            }
                            // Closed: only the exit is left to wait for.
                            _ => {
                                let _ = rest.await;
                                break started.elapsed();
                            }
                        },
                        Either::Right(_) => {
                            let ran_for = started.elapsed();
                            let mut drained = 0;
                            while drained < PIPE_CAPACITY {
                                match read(&stderr, &mut buffer) {
                                    Ok(count) if count > 0 => {
                                        splitter.push(&buffer[..count], &mut pass_on);
                                        drained += count;
                                    }
                                    _ => break,
                                }
                            }
                            break ran_for;
                        }
                    }
                };
                splitter.finish(&mut pass_on);
                Exit {
                    code: subprocess.has_exited().then(|| subprocess.exit_status()),
                    ran_for,
                }
            }
        };
        Ok((ServerProcess { subprocess }, exited))
    }

    /// Its process id, none once it has exited.
    pub fn pid(&self) -> Option<i32> {
        self.subprocess.identifier()?.parse().ok()
    }

    /// Asks the server to stop.
    pub fn terminate(&self) {
        self.subprocess.send_signal(Signal::TERM.as_raw());
    }

    /// Stops the server at once.
    pub fn kill(&self) {
        self.subprocess.force_exit();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::thread;

    use hoard_core::http::testing::HANG;
    use rustix::process::{Pid, kill_process};

    use super::*;

    /// Runs `future` to its end on a main context of its own, as the app's main loop
    /// would, with no display.
    fn run<T>(future: impl Future<Output = T>) -> T {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| context.block_on(future))
            .expect("the context is free")
    }

    fn sh(script: &str) -> Vec<OsString> {
        ["sh", "-c", script].map(OsString::from).to_vec()
    }

    fn kept(lines: &Rc<RefCell<Lines>>) -> Vec<String> {
        lines.borrow().iter().map(str::to_owned).collect()
    }

    #[test]
    fn the_exit_status_and_standard_error_come_back() {
        let lines = Rc::new(RefCell::new(Lines::default()));
        let exit = run(async {
            let (_process, exited) = ServerProcess::spawn(
                &sh("echo one >&2; echo two >&2; exit 3"),
                lines.clone(),
                |_| {},
            )
            .unwrap();
            exited.await
        });
        assert_eq!(exit.code, Some(3));
        assert_eq!(kept(&lines), ["one", "two"]);
    }

    #[test]
    fn each_line_is_told_once_it_is_kept() {
        let lines = Rc::new(RefCell::new(Lines::default()));
        let told = Rc::new(RefCell::new(Vec::new()));
        run(async {
            let on_line = {
                let (lines, told) = (lines.clone(), told.clone());
                move |line: &str| {
                    let kept = lines.borrow().iter().any(|kept| kept == line);
                    told.borrow_mut().push((line.to_owned(), kept));
                }
            };
            let script = "echo one >&2; printf two >&2";
            let (_process, exited) =
                ServerProcess::spawn(&sh(script), lines.clone(), on_line).unwrap();
            exited.await
        });
        assert_eq!(
            *told.borrow(),
            [("one".to_owned(), true), ("two".to_owned(), true)]
        );
    }

    #[test]
    fn the_last_fifty_lines_are_kept() {
        let lines = Rc::new(RefCell::new(Lines::default()));
        let exit = run(async {
            let script = "i=1; while [ $i -le 60 ]; do echo line $i >&2; i=$((i+1)); done";
            let (_process, exited) =
                ServerProcess::spawn(&sh(script), lines.clone(), |_| {}).unwrap();
            exited.await
        });
        assert_eq!(exit.code, Some(0));
        let expected: Vec<String> = (11..=60).map(|i| format!("line {i}")).collect();
        assert_eq!(kept(&lines), expected);
    }

    #[test]
    fn terminate_delivers_sigterm() {
        let lines = Rc::new(RefCell::new(Lines::default()));
        let script = "trap 'echo stopped >&2; exit 0' TERM; echo ready >&2; \
                      while :; do sleep 0.05; done";
        let exit = run(async {
            let (process, exited) =
                ServerProcess::spawn(&sh(script), lines.clone(), |_| {}).unwrap();
            // Read standard error meanwhile, as the app does.
            let exited = glib::spawn_future_local(exited);
            // Once the trap is set.
            while kept(&lines).is_empty() {
                glib::timeout_future(Duration::from_millis(10)).await;
            }
            process.terminate();
            exited.await.unwrap()
        });
        assert_eq!(exit.code, Some(0));
        assert_eq!(kept(&lines), ["ready", "stopped"]);
    }

    #[test]
    fn a_killed_server_has_no_status() {
        let lines = Rc::new(RefCell::new(Lines::default()));
        let exit = run(async {
            let (process, exited) =
                ServerProcess::spawn(&sh("exec sleep 30"), lines.clone(), |_| {}).unwrap();
            process.kill();
            exited.await
        });
        assert_eq!(exit.code, None);
        assert!(exit.ran_for < Duration::from_secs(30), "{exit:?}");
    }

    /// A directory of this test's own, short enough for a socket's path.
    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hoard-sp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn a_child_that_holds_standard_error_open_does_not_hold_up_the_exit() {
        let dir = scratch("holds");
        let fifo = dir.join("release");
        assert!(
            Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let lines = Rc::new(RefCell::new(Lines::default()));
        // The child keeps fd 2 until it reads from the FIFO.
        let script = format!(
            "(read line < '{}') & i=1; while [ $i -le 40 ]; do echo line $i >&2; i=$((i+1)); done; \
             printf last >&2; exit 3",
            fifo.display()
        );
        let exit = run(async {
            let (_process, exited) =
                ServerProcess::spawn(&sh(&script), lines.clone(), |_| {}).unwrap();
            glib::future_with_timeout(HANG, exited).await
        });
        // Opening waits for the child to read, so it is alive until here. Released
        // before anything is asserted, so that a failure leaves no process behind.
        let (written, released) = mpsc::channel();
        thread::spawn(move || written.send(fs::write(&fifo, "go\n")));
        let released = released.recv_timeout(HANG);
        fs::remove_dir_all(&dir).unwrap();
        released.expect("the child reads the FIFO").unwrap();
        assert_eq!(
            exit.expect("the exit does not wait for the child").code,
            Some(3)
        );
        let mut expected: Vec<String> = (1..=40).map(|i| format!("line {i}")).collect();
        expected.push("last".to_owned());
        assert_eq!(kept(&lines), expected);
    }

    #[test]
    fn a_child_that_goes_on_writing_does_not_hold_up_the_exit() {
        let dir = scratch("writes");
        let pid_file = dir.join("pid");
        let lines = Rc::new(RefCell::new(Lines::default()));
        let script = format!("yes >&2 & echo $! > '{}'; wait", pid_file.display());
        // Stops the child once the test is over, however it ends, and after `HANG`: a
        // drain with no limit blocks the main context, where no timeout of its own could
        // fire.
        let (done, over) = mpsc::channel::<()>();
        let watchdog = thread::spawn({
            let pid_file = pid_file.clone();
            move || {
                let hung = over.recv_timeout(HANG) == Err(RecvTimeoutError::Timeout);
                if let Some(pid) = written_pid(&pid_file) {
                    let _ = kill_process(pid, Signal::KILL);
                }
                hung
            }
        });
        // The server's process is kept, and with it the pipe, until the child is stopped.
        let (_process, exit) = run(async {
            let (process, exited) =
                ServerProcess::spawn(&sh(&script), lines.clone(), |_| {}).unwrap();
            let exited = glib::spawn_future_local(exited);
            // Once the child writes and its process id is known.
            glib::future_with_timeout(HANG, async {
                while kept(&lines).is_empty() || written_pid(&pid_file).is_none() {
                    glib::timeout_future(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the child writes");
            process.terminate();
            (process, glib::future_with_timeout(HANG, exited).await)
        });
        drop(done);
        let hung = watchdog.join().unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(!hung, "the exit waited for the child to stop writing");
        let exit = exit.expect("the exit comes").unwrap();
        assert_eq!(exit.code, None);
    }

    /// The process id a script wrote to `path`, once it is all there.
    fn written_pid(path: &Path) -> Option<Pid> {
        let text = fs::read_to_string(path).ok()?;
        Pid::from_raw(text.strip_suffix('\n')?.parse().ok()?)
    }

    /// The lines `chunks`, read one after another, make.
    fn split(chunks: &[&[u8]]) -> Vec<String> {
        let mut splitter = Splitter::default();
        let mut lines = Vec::new();
        for chunk in chunks {
            splitter.push(chunk, |line| lines.push(line));
            assert!(splitter.line.len() <= MAX_LINE);
        }
        splitter.finish(|line| lines.push(line));
        lines
    }

    #[test]
    fn lines_are_split_at_newlines_across_reads_and_the_last_needs_none() {
        assert_eq!(
            split(&[b"one\ntw", b"o\n\nthr", b"ee"]),
            ["one", "two", "", "three"]
        );
        assert_eq!(split(&[b"one\n"]), ["one"]);
        assert!(split(&[]).is_empty());
    }

    #[test]
    fn a_line_longer_than_the_most_is_cut_there() {
        let most = "a".repeat(MAX_LINE);
        let long = format!("{most}bbb\nnext\n");
        assert_eq!(
            split(&[long.as_bytes()]),
            [format!("{most}…"), "next".into()]
        );
        assert_eq!(split(&[most.as_bytes(), b"\n"]), [most.as_str()]);
        assert_eq!(split(&[most.as_bytes()]), [most]);
    }

    #[test]
    fn a_line_is_cut_on_a_character_boundary() {
        for (character, fits) in [("é", 1), ("€", 1), ("€", 2), ("𝄞", 3)] {
            // The character starts `fits` bytes before the cut, and does not fit.
            let before = "a".repeat(MAX_LINE - fits);
            let line = format!("{before}{character}z\n");
            assert_eq!(
                split(&[line.as_bytes()]),
                [format!("{before}…")],
                "{character} {fits}"
            );
        }
        // One that ends at the cut stays.
        let before = format!("{}€", "a".repeat(MAX_LINE - 3));
        let line = format!("{before}z\n");
        assert_eq!(split(&[line.as_bytes()]), [format!("{before}…")]);
    }

    #[test]
    fn output_with_no_newline_is_never_held_past_the_most() {
        let chunk = [b'a'; 1000];
        let chunks = vec![&chunk[..]; 100];
        assert_eq!(split(&chunks), [format!("{}…", "a".repeat(MAX_LINE))]);
    }

    #[test]
    fn bytes_that_are_not_utf8_are_replaced() {
        assert_eq!(split(&[b"a\xffb\n"]), ["a\u{fffd}b"]);
    }

    #[test]
    fn a_socket_is_answered_by_the_process_that_listens_on_it() {
        let dir = scratch("peer");
        let socket = dir.join("server.sock");
        let _listener = UnixListener::bind(&socket).unwrap();
        let own = i32::try_from(std::process::id()).unwrap();
        assert!(answers_as(&socket, own));
        assert!(!answers_as(&socket, own + 1));
        assert!(!answers_as(&dir.join("none.sock"), own));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_program_that_cannot_run_is_an_error() {
        let lines = Rc::new(RefCell::new(Lines::default()));
        let error = run(async {
            ServerProcess::spawn(
                &[OsString::from("/nonexistent/hoard-server")],
                lines,
                |_| {},
            )
            .err()
            .expect("it does not run")
        });
        assert!(!error.message().is_empty());
    }
}
