//! The app: drives the bundled server's supervisor on the GLib main loop, doing what it
//! answers, and makes the core once the server answers (docs/design/gnome.md, the
//! bundled server's lifetime and Async).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use hoard_core::api::ApiClient;
use hoard_core::http::ReqwestHttpClient;
use hoard_core::libraries::HoardCore;
use hoard_core::runtime::Core;
use hoard_core::secrets::MemorySecretStore;

use crate::paths::Paths;
use crate::server_process::{Lines, ServerProcess};
use crate::strings;
use crate::supervisor::{Action, Event, Supervisor};
use crate::window::Window;

/// How often the server is asked whether it answers while it starts.
const ASK_EVERY: Duration = Duration::from_millis(100);

/// What a thread that waited for the server sends back: the core it made, none when it
/// had one to make, or why it could not make it.
type Made = Result<Option<Arc<HoardCore>>, String>;

/// The app's state, on the main thread.
pub struct App {
    application: adw::Application,
    paths: Paths,
    supervisor: RefCell<Supervisor>,
    /// The running server and its generation.
    process: RefCell<Option<(u64, ServerProcess)>>,
    /// The generation of the running server, 0 when none runs: what the threads that
    /// wait for it read to know when to give up.
    live: Arc<AtomicU64>,
    /// The server's last lines, across its starts.
    lines: Rc<RefCell<Lines>>,
    /// Why the server could not be run, or the core made, for Copy Details.
    detail: RefCell<Option<String>>,
    /// Made once, kept across the server's restarts: its connections come back by
    /// themselves.
    core: RefCell<Option<Arc<HoardCore>>>,
    window: RefCell<Option<Window>>,
    /// Keeps the app running while the server stops, with its window hidden.
    hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    /// Events that arrived while others were being handled.
    queue: RefCell<VecDeque<Event>>,
    busy: Cell<bool>,
}

impl App {
    pub fn new(application: &adw::Application) -> Rc<App> {
        Rc::new(App {
            application: application.clone(),
            paths: Paths::find(),
            supervisor: RefCell::new(Supervisor::new()),
            process: RefCell::new(None),
            live: Arc::new(AtomicU64::new(0)),
            lines: Rc::new(RefCell::new(Lines::default())),
            detail: RefCell::new(None),
            core: RefCell::new(None),
            window: RefCell::new(None),
            hold: RefCell::new(None),
            queue: RefCell::new(VecDeque::new()),
            busy: Cell::new(false),
        })
    }

    /// Gives the application its `quit` action, on Ctrl+Q.
    pub fn install_actions(self: &Rc<Self>) {
        let app = Rc::downgrade(self);
        let quit = gio::ActionEntry::builder("quit")
            .activate(move |_: &adw::Application, _, _| {
                if let Some(app) = app.upgrade() {
                    app.quit();
                }
            })
            .build();
        self.application.add_action_entries([quit]);
        self.application
            .set_accels_for_action("app.quit", &["<Control>q"]);
    }

    /// Presents the window, building it and starting the library on the first
    /// activation.
    pub fn activate(self: &Rc<Self>) {
        if let Some(window) = &*self.window.borrow() {
            window.present();
            return;
        }
        let try_again = {
            let app = Rc::downgrade(self);
            move || {
                if let Some(app) = app.upgrade() {
                    app.handle(Event::TryAgain);
                }
            }
        };
        let copy_details = {
            let app = Rc::downgrade(self);
            move || {
                if let Some(app) = app.upgrade() {
                    app.copy_details();
                }
            }
        };
        let window = Window::new(&self.application, try_again, copy_details);
        window.draw(self.supervisor.borrow().state());
        window.present();
        *self.window.borrow_mut() = Some(window);
        let actions = self.supervisor.borrow_mut().start();
        self.perform_all(actions);
    }

    /// Hides the window and stops the server, then quits.
    fn quit(self: &Rc<Self>) {
        self.hold
            .borrow_mut()
            .get_or_insert_with(|| self.application.hold());
        if let Some(window) = &*self.window.borrow() {
            window.hide();
        }
        self.handle(Event::Quit);
    }

    /// Tells the supervisor `event` and does what it answers.
    fn handle(self: &Rc<Self>, event: Event) {
        self.queue.borrow_mut().push_back(event);
        self.perform_all(Vec::new());
    }

    /// Does `actions`, then handles the events queued meanwhile, unless this is already
    /// being done further up the stack.
    fn perform_all(self: &Rc<Self>, actions: Vec<Action>) {
        if self.busy.replace(true) {
            assert!(
                actions.is_empty(),
                "actions are only answered while not busy"
            );
            return;
        }
        for action in actions {
            self.perform(action);
        }
        loop {
            let Some(event) = self.queue.borrow_mut().pop_front() else {
                break;
            };
            let actions = self.supervisor.borrow_mut().handle(event);
            for action in actions {
                self.perform(action);
            }
        }
        self.busy.set(false);
    }

    fn perform(self: &Rc<Self>, action: Action) {
        match action {
            Action::Spawn { generation } => self.spawn(generation),
            Action::MakeCore { generation } => self.make_core(generation),
            Action::Terminate => {
                if let Some((_, process)) = &*self.process.borrow() {
                    process.terminate();
                }
            }
            Action::Kill => {
                if let Some((_, process)) = &*self.process.borrow() {
                    process.kill();
                }
            }
            Action::After(delay, event) => {
                let app = Rc::downgrade(self);
                glib::timeout_add_local_once(delay, move || {
                    if let Some(app) = app.upgrade() {
                        app.handle(event);
                    }
                });
            }
            Action::Exit => {
                self.hold.borrow_mut().take();
                self.application.quit();
            }
            Action::Draw(state) => {
                if let Some(window) = &*self.window.borrow() {
                    window.draw(&state);
                }
            }
        }
    }

    fn spawn(self: &Rc<Self>, generation: u64) {
        match ServerProcess::spawn(&self.paths.serve(), self.lines.clone()) {
            Ok((process, exited)) => {
                *self.process.borrow_mut() = Some((generation, process));
                self.live.store(generation, Ordering::SeqCst);
                self.detail.borrow_mut().take();
                let app = Rc::downgrade(self);
                glib::spawn_future_local(async move {
                    let exit = exited.await;
                    let Some(app) = app.upgrade() else { return };
                    let _ = app.live.compare_exchange(
                        generation,
                        0,
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                    );
                    let mut process = app.process.borrow_mut();
                    if process.as_ref().is_some_and(|(of, _)| *of == generation) {
                        process.take();
                    }
                    drop(process);
                    app.handle(Event::Exited {
                        code: exit.code,
                        ran_for: exit.ran_for,
                    });
                });
                self.handle(Event::Spawned);
            }
            Err(error) => {
                let detail = format!(
                    "could not run {}: {}",
                    self.paths.server.display(),
                    error.message()
                );
                eprintln!("hoard-gnome: {detail}");
                *self.detail.borrow_mut() = Some(detail);
                self.handle(Event::SpawnFailed);
            }
        }
    }

    /// Waits on a thread of its own for the server of `generation` to answer, and makes
    /// the core there if it is not made yet. Core futures never run on the GLib context.
    fn make_core(self: &Rc<Self>, generation: u64) {
        let (send, made) = futures_channel::oneshot::channel::<Made>();
        let socket = self.paths.socket();
        let store = self.paths.store.clone();
        let live = self.live.clone();
        let need_core = self.core.borrow().is_none();
        std::thread::spawn(move || {
            if let Some(made) = wait_and_make(&socket, &store, &live, generation, need_core) {
                let _ = send.send(made);
            }
        });
        let app = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            // Dropped unsent when that server exited first.
            let Ok(made) = made.await else { return };
            let Some(app) = app.upgrade() else { return };
            match made {
                Ok(core) => {
                    if let Some(core) = core {
                        let mut kept = app.core.borrow_mut();
                        if kept.is_none() {
                            let state = core.state();
                            let name = state.libraries.first().map_or("", |l| l.name.as_str());
                            eprintln!("hoard-gnome: the library \"{name}\" answered");
                            *kept = Some(core);
                        }
                    }
                    app.handle(Event::CoreMade { generation });
                }
                Err(detail) => {
                    eprintln!("hoard-gnome: {detail}");
                    *app.detail.borrow_mut() = Some(detail);
                    app.handle(Event::CoreFailed { generation });
                }
            }
        });
    }

    /// Copies the versions, why the last start failed and the server's last lines, and
    /// says so.
    fn copy_details(self: &Rc<Self>) {
        let app = self.clone();
        glib::spawn_future_local(async move {
            let server_version = server_version(&app.paths.server).await;
            let details = details(
                &server_version,
                app.detail.borrow().as_deref(),
                &app.lines.borrow(),
            );
            if let Some(window) = &*app.window.borrow() {
                window.copy(&details);
            }
        });
    }
}

/// What Copy Details copies: the app's and the server's versions, why the last start
/// failed if the app knows more than the server said, and the server's last lines.
fn details(server_version: &str, detail: Option<&str>, lines: &Lines) -> String {
    let mut details = vec![
        strings::details_app_version(env!("CARGO_PKG_VERSION")),
        strings::details_server_version(server_version),
    ];
    details.extend(detail.map(str::to_owned));
    details.extend(lines.iter().map(str::to_owned));
    details.join("\n")
}

/// On a plain thread: asks the server over `socket` every [`ASK_EVERY`] until it
/// answers, while the server of `generation` runs; then makes the core if `need_core`.
/// None if that server exited first.
fn wait_and_make(
    socket: &Path,
    store: &Path,
    live: &AtomicU64,
    generation: u64,
    need_core: bool,
) -> Option<Made> {
    let runtime = match Core::new() {
        Ok(runtime) => runtime,
        Err(error) => return Some(Err(format!("could not start a runtime: {error}"))),
    };
    let client = ApiClient::local(Arc::new(ReqwestHttpClient::unix_socket(socket)));
    loop {
        if live.load(Ordering::SeqCst) != generation {
            return None;
        }
        let client = client.clone();
        if let Ok(Ok(_)) = runtime.block_on(async move { client.server_info().await }) {
            break;
        }
        std::thread::sleep(ASK_EVERY);
    }
    drop(runtime);
    if !need_core {
        return Some(Ok(None));
    }
    let made = HoardCore::new(
        Arc::new(ReqwestHttpClient::new()),
        Arc::new(MemorySecretStore::new()),
        store.to_string_lossy().into_owned(),
        Some(Arc::new(ReqwestHttpClient::unix_socket(socket))),
    );
    Some(
        made.map(Some)
            .map_err(|error| format!("could not make the core: {error}")),
    )
}

/// The server's version, as `hoard-server --version` gives it, or why it could not be
/// read.
async fn server_version(server: &Path) -> String {
    let run = gio::Subprocess::newv(
        &[server.as_os_str(), "--version".as_ref()],
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    let output = match run {
        Ok(process) => process.communicate_utf8_future(None).await,
        Err(error) => Err(error),
    };
    match output {
        Ok((Some(stdout), _)) => {
            let stdout = stdout.trim();
            stdout
                .strip_prefix("hoard-server ")
                .unwrap_or(stdout)
                .to_owned()
        }
        Ok((None, _)) => String::new(),
        Err(error) => error.message().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_hold_both_versions_and_the_servers_last_lines() {
        let mut lines = Lines::default();
        lines.push("listening".to_owned());
        lines.push("stopped".to_owned());
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            details("1.2.3", None, &lines),
            format!("Hoard {version}\nhoard-server 1.2.3\nlistening\nstopped")
        );
        assert_eq!(
            details("1.2.3", Some("could not make the core: no answer"), &lines),
            format!(
                "Hoard {version}\nhoard-server 1.2.3\ncould not make the core: no answer\n\
                 listening\nstopped"
            )
        );
    }
}
