//! The bundled server as a child process: run with a parent-death signal, its standard
//! error passed on and its last lines kept, its exit reported (docs/design/gnome.md, the
//! bundled server's lifetime).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gio, glib};
use rustix::process::Signal;

/// How many of the server's last lines are kept for Copy Details.
pub const KEPT_LINES: usize = 50;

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
    /// Runs `argv`. Each line of its standard error is written to this program's and
    /// kept in `lines`, on the thread-default main context. The future ends with the
    /// exit, once standard error is read to its end.
    pub fn spawn(
        argv: &[OsString],
        lines: Rc<RefCell<Lines>>,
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
            .expect("standard error was asked for as a pipe");
        let exited = {
            let subprocess = subprocess.clone();
            async move {
                let stream = gio::DataInputStream::new(&stderr);
                while let Ok(Some(line)) = stream.read_line_future(glib::Priority::DEFAULT).await {
                    let line = String::from_utf8_lossy(&line).into_owned();
                    eprintln!("{line}");
                    lines.borrow_mut().push(line);
                }
                // Waiting fails only when cancelled, and nothing cancels it.
                let _ = subprocess.wait_future().await;
                Exit {
                    code: subprocess.has_exited().then(|| subprocess.exit_status()),
                    ran_for: started.elapsed(),
                }
            }
        };
        Ok((ServerProcess { subprocess }, exited))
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
            let (_process, exited) =
                ServerProcess::spawn(&sh("echo one >&2; echo two >&2; exit 3"), lines.clone())
                    .unwrap();
            exited.await
        });
        assert_eq!(exit.code, Some(3));
        assert_eq!(kept(&lines), ["one", "two"]);
    }

    #[test]
    fn the_last_fifty_lines_are_kept() {
        let lines = Rc::new(RefCell::new(Lines::default()));
        let exit = run(async {
            let script = "i=1; while [ $i -le 60 ]; do echo line $i >&2; i=$((i+1)); done";
            let (_process, exited) = ServerProcess::spawn(&sh(script), lines.clone()).unwrap();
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
            let (process, exited) = ServerProcess::spawn(&sh(script), lines.clone()).unwrap();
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
                ServerProcess::spawn(&sh("exec sleep 30"), lines.clone()).unwrap();
            process.kill();
            exited.await
        });
        assert_eq!(exit.code, None);
        assert!(exit.ran_for < Duration::from_secs(30), "{exit:?}");
    }

    #[test]
    fn a_program_that_cannot_run_is_an_error() {
        let lines = Rc::new(RefCell::new(Lines::default()));
        let error = run(async {
            ServerProcess::spawn(&[OsString::from("/nonexistent/hoard-server")], lines)
                .err()
                .expect("it does not run")
        });
        assert!(!error.message().is_empty());
    }
}
