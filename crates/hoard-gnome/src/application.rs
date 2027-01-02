//! The app: drives the bundled server's supervisor on the GLib main loop, doing what it
//! answers, and makes the core once the server answers (docs/design/gnome.md, the
//! bundled server's lifetime and Async).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::{gio, glib};
use hoard_api::serve::Upgrade;
use hoard_core::api::ApiClient;
use hoard_core::http::ReqwestHttpClient;
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::runtime::Core;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::sharing::SharingFailure;
use hoard_core::shell::{ShellListener, ShellState};
use hoard_core::upload_queue::{BatchSummary, UploadListState, UploadListener};

use crate::background::{self, Close};
use crate::dialogs;
use crate::grid::selection::may_select;
use crate::item_states::guard_focus;
use crate::originals;
use crate::paths::Paths;
use crate::portal::{self, System};
use crate::preferences::{Preferences, SensitiveSwitch};
use crate::profile::Profile;
use crate::progress;
use crate::server_process::{ServerProcess, answers_as};
use crate::settings::{Background, Settings};
use crate::share_dialog::ShareDialog;
use crate::sharing;
use crate::strings;
use crate::supervisor::{ANSWER_DEADLINE, Action, Event, LibraryState, Lines, Supervisor};
use crate::viewer::wheel::ScrollWheel;
use crate::window::Window;

/// How often the server is asked whether it answers while it starts.
const ASK_EVERY: Duration = Duration::from_millis(100);

/// What a thread that waited for the server sends back: the core it made, none when it
/// had one to make, or why it could not make it.
type Made = Result<Option<Arc<HoardCore>>, String>;

/// Sends the shell's states to the main loop.
struct ShellStates(futures_channel::mpsc::UnboundedSender<ShellState>);

impl ShellListener for ShellStates {
    fn on_change(&self, state: ShellState) -> Result<(), ListenerError> {
        // The receiver is gone only when the app is quitting.
        let _ = self.0.unbounded_send(state);
        Ok(())
    }
}

/// What the upload list says, in order, on its way to the main loop.
enum UploadEvent {
    Changed(UploadListState),
    BatchFinished(BatchSummary),
}

/// Sends the upload list's states and batch ends to the main loop.
struct UploadEvents(futures_channel::mpsc::UnboundedSender<UploadEvent>);

impl UploadListener for UploadEvents {
    fn on_change(&self, state: UploadListState) -> Result<(), ListenerError> {
        let _ = self.0.unbounded_send(UploadEvent::Changed(state));
        Ok(())
    }

    fn on_batch_finished(&self, batch: BatchSummary) -> Result<(), ListenerError> {
        let _ = self.0.unbounded_send(UploadEvent::BatchFinished(batch));
        Ok(())
    }
}

/// The id of the notification of a batch's end: one stands at a time.
const BATCH_NOTIFICATION: &str = "batch-finished";

/// The app's state, on the main thread.
pub struct App {
    application: adw::Application,
    paths: Paths,
    settings: RefCell<Settings>,
    /// What the viewer's plain wheel does: the setting, which open viewers read.
    scroll_wheel: Rc<Cell<ScrollWheel>>,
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
    /// The core as the threads that make it see it: whichever holds the lock makes it
    /// if it is not made, so one is made at a time, and one made after its server
    /// exited is kept.
    made: Arc<Mutex<Option<Arc<HoardCore>>>>,
    window: RefCell<Option<Window>>,
    /// The upload list's last state, once the core is made.
    uploads: RefCell<Option<UploadListState>>,
    /// The line given to Background Apps.
    status: RefCell<background::StatusLine>,
    /// Whether the question before a quit is open.
    asking: Cell<bool>,
    /// What the system last said about background running; none has answered yet at
    /// first, which counts as no portal.
    system: RefCell<background::Heard>,
    /// Started with `--background`: the first activation builds no window.
    windowless: Cell<bool>,
    /// Whether the library has been started: it is, once, at the first activation.
    started: Cell<bool>,
    /// How many times the window has been shown: a close that finds it changed knows the
    /// window came back meanwhile.
    shown: Cell<u64>,
    /// Keeps the app running while there is no visible window and the library runs.
    background_hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    /// How many times Start at Login was flipped: an answer to an earlier request does
    /// not change the setting.
    login_requests: Cell<u64>,
    /// Preferences' Show Sensitive Items, kept while no dialog is open.
    sensitive_switch: Rc<RefCell<SensitiveSwitch>>,
    /// The open Preferences.
    preferences: RefCell<Option<Rc<Preferences>>>,
    /// The open Share With Other Devices.
    share: RefCell<Option<Rc<ShareDialog>>>,
    /// Whether Keyboard Shortcuts is open, and whether About is open or on its way: each
    /// opens once.
    shortcuts_open: Cell<bool>,
    about_open: Cell<bool>,
    /// What the app knows of sharing: whether it is on, the addresses, and why it could
    /// not be turned on again at the last start.
    sharing: RefCell<sharing::Known>,
    /// Whether the shell says the user may administer the library.
    administer: Cell<bool>,
    /// Whether the shell says the user may edit items.
    edit: Cell<bool>,
    /// Whether the shell says the user may triage.
    triage: Cell<bool>,
    /// Whether what the shell says of the user lets them select items.
    may_select: Cell<bool>,
    /// Whether the shell says the user may delete for good.
    delete_for_good: Cell<bool>,
    /// Set once the app is quitting, while the edits on their way are waited for.
    quitting: Cell<bool>,
    /// Keeps the app running while the server stops, with its window hidden.
    hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    /// Events that arrived while others were being handled.
    queue: RefCell<VecDeque<Event>>,
    busy: Cell<bool>,
}

impl App {
    pub fn new(application: &adw::Application) -> Rc<App> {
        let paths = Paths::find();
        let settings = Settings::load(paths.settings.clone());
        Rc::new(App {
            application: application.clone(),
            scroll_wheel: Rc::new(Cell::new(settings.scroll_wheel())),
            settings: RefCell::new(settings),
            paths,
            supervisor: RefCell::new(Supervisor::new()),
            process: RefCell::new(None),
            live: Arc::new(AtomicU64::new(0)),
            lines: Rc::new(RefCell::new(Lines::default())),
            detail: RefCell::new(None),
            core: RefCell::new(None),
            made: Arc::new(Mutex::new(None)),
            window: RefCell::new(None),
            uploads: RefCell::new(None),
            status: RefCell::default(),
            asking: Cell::new(false),
            system: RefCell::new(background::Heard::new(background::initial(
                Profile::current(),
            ))),
            windowless: Cell::new(false),
            started: Cell::new(false),
            shown: Cell::new(0),
            background_hold: RefCell::new(None),
            login_requests: Cell::new(0),
            sensitive_switch: Rc::default(),
            preferences: RefCell::new(None),
            share: RefCell::new(None),
            shortcuts_open: Cell::new(false),
            about_open: Cell::new(false),
            sharing: RefCell::default(),
            administer: Cell::new(false),
            edit: Cell::new(false),
            triage: Cell::new(false),
            may_select: Cell::new(false),
            delete_for_good: Cell::new(false),
            quitting: Cell::new(false),
            hold: RefCell::new(None),
            queue: RefCell::new(VecDeque::new()),
            busy: Cell::new(false),
        })
    }

    /// Starts without a window, for `--background`.
    pub fn set_windowless(&self) {
        self.windowless.set(true);
    }

    /// Gives the application its `quit`, `preferences`, `shortcuts` and `about` actions
    /// and the keys of the window's actions: Ctrl+Q, Ctrl+comma, Ctrl+?, F10, F9,
    /// Ctrl+T, Ctrl+W, and F5 and Ctrl+R.
    pub fn install_actions(self: &Rc<Self>) {
        // Only the first launch gets here, not a second one that hands over to it: what
        // a crash left of the last run's originals goes.
        originals::clear_in_background(&originals::root());
        let app = Rc::downgrade(self);
        let quit = gio::ActionEntry::builder("quit")
            .activate(move |_: &adw::Application, _, _| {
                if let Some(app) = app.upgrade() {
                    app.quit();
                }
            })
            .build();
        let preferences = gio::ActionEntry::builder("preferences")
            .activate({
                let app = Rc::downgrade(self);
                move |_: &adw::Application, _, _| {
                    if let Some(app) = app.upgrade() {
                        app.show_preferences();
                    }
                }
            })
            .build();
        let shortcuts = gio::ActionEntry::builder("shortcuts")
            .activate({
                let app = Rc::downgrade(self);
                move |_: &adw::Application, _, _| {
                    if let Some(app) = app.upgrade() {
                        app.show_shortcuts();
                    }
                }
            })
            .build();
        let about = gio::ActionEntry::builder("about")
            .activate({
                let app = Rc::downgrade(self);
                move |_: &adw::Application, _, _| {
                    if let Some(app) = app.upgrade() {
                        app.show_about();
                    }
                }
            })
            .build();
        let share = gio::ActionEntry::builder("share")
            .activate({
                let app = Rc::downgrade(self);
                move |_: &adw::Application, _, _| {
                    if let Some(app) = app.upgrade() {
                        app.show_share();
                    }
                }
            })
            .build();
        // What a notification's default action and button do: bring the window up at the
        // Inbox, or with the list of files open.
        let show_inbox = gio::ActionEntry::builder("show-inbox")
            .activate({
                let app = Rc::downgrade(self);
                move |_: &adw::Application, _, _| {
                    if let Some(app) = app.upgrade()
                        && !app.quitting.get()
                    {
                        app.show_window();
                        if let Some(window) = &*app.window.borrow() {
                            window.show_inbox();
                        }
                    }
                }
            })
            .build();
        let show_uploads = gio::ActionEntry::builder("show-uploads")
            .activate({
                let app = Rc::downgrade(self);
                move |_: &adw::Application, _, _| {
                    if let Some(app) = app.upgrade()
                        && !app.quitting.get()
                    {
                        app.show_window();
                        // The list opens once the window is up.
                        let app = Rc::downgrade(&app);
                        glib::idle_add_local_once(move || {
                            if let Some(app) = app.upgrade()
                                && !app.quitting.get()
                                && let Some(window) = &*app.window.borrow()
                            {
                                window.show_uploads();
                            }
                        });
                    }
                }
            })
            .build();
        self.application.add_action_entries([
            quit,
            preferences,
            shortcuts,
            about,
            share,
            show_inbox,
            show_uploads,
        ]);
        // Off until the core is made and the shell says the user administers.
        self.set_share_enabled(false);
        for (action, keys) in [
            ("app.quit", &["<Control>q"][..]),
            ("app.preferences", &["<Control>comma"]),
            ("app.shortcuts", &["<Control>question"]),
            ("win.main-menu", &["F10"]),
            ("win.toggle-sidebar", &["F9"]),
            ("win.selection-tags", &["<Control>t"]),
            ("win.close", &["<Control>w"]),
            ("win.reload", &["F5", "<Control>r"]),
            ("win.add-files", &["<Control>o"]),
            ("win.add-with-options", &["<Shift><Control>o"]),
            ("win.new-collection", &["<Shift><Control>n"]),
            ("win.search", &["<Control>f"]),
            ("win.search-everywhere", &["<Shift><Control>f"]),
            ("win.go-back", &["<Alt>Left"]),
            ("win.go-forward", &["<Alt>Right"]),
            ("win.go-up", &["<Alt>Up"]),
            (
                "win.tile-larger",
                &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
            ),
            (
                "win.tile-smaller",
                &["<Control>minus", "<Control>KP_Subtract"],
            ),
        ] {
            self.application.set_accels_for_action(action, keys);
        }
    }

    /// Presents the window, building it on the first windowed activation, and starts
    /// the library on the first activation of all. A windowless first activation starts
    /// the library and builds no window.
    pub fn activate(self: &Rc<Self>) {
        // A launch while the server stops for quitting changes nothing: the window
        // stays hidden and the app quits as it was told.
        if self.quitting.get() || *self.supervisor.borrow().state() == LibraryState::Quitting {
            return;
        }
        let first = !self.started.replace(true);
        let windowless = first && self.windowless.get();
        if first {
            let shown = self.shown.get();
            self.ask_portal(move |app, system| {
                // Started without a window and the system or the preference says not to
                // stay: quit cleanly, unless the window was shown meanwhile.
                if windowless
                    && app.shown.get() == shown
                    && !background::may_stay(app.settings.borrow().background().run, system)
                {
                    app.quit();
                }
            });
        }
        if windowless {
            self.hide_into_background();
            let actions = self.supervisor.borrow_mut().start();
            self.perform_all(actions);
            return;
        }
        self.show_window();
        if first {
            let actions = self.supervisor.borrow_mut().start();
            self.perform_all(actions);
        }
    }

    /// Presents the window, building it if there is none, and lets go of the hold that
    /// kept the app running without one.
    fn show_window(self: &Rc<Self>) {
        if self.quitting.get() {
            return;
        }
        self.shown.set(self.shown.get() + 1);
        self.background_hold.borrow_mut().take();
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
        let on_close = {
            let app = Rc::downgrade(self);
            move || {
                if let Some(app) = app.upgrade() {
                    app.close_window();
                }
            }
        };
        let menu = gio::Menu::new();
        // Only an admin sees it: the action is disabled for anyone else.
        let share =
            gio::MenuItem::new(Some(strings::share_with_other_devices()), Some("app.share"));
        share.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        menu.append_item(&share);
        menu.append(Some(strings::preferences()), Some("app.preferences"));
        menu.append(Some(strings::keyboard_shortcuts()), Some("app.shortcuts"));
        menu.append(Some(strings::about_hoard()), Some("app.about"));
        let size = self.settings.borrow().window();
        let tile_size = self.settings.borrow().tile_size();
        let on_tile_size = {
            let app = Rc::downgrade(self);
            move |size| {
                if let Some(app) = app.upgrade()
                    && let Err(error) = app.settings.borrow_mut().set_tile_size(size)
                {
                    eprintln!("hoard-gnome: could not keep the settings: {error}");
                }
            }
        };
        let viewer_details = self.settings.borrow().viewer_details();
        let on_viewer_details = {
            let app = Rc::downgrade(self);
            move |open| {
                if let Some(app) = app.upgrade()
                    && let Err(error) = app.settings.borrow_mut().set_viewer_details(open)
                {
                    eprintln!("hoard-gnome: could not keep the settings: {error}");
                }
            }
        };
        let selection_details = self.settings.borrow().selection_details();
        let on_selection_details = {
            let app = Rc::downgrade(self);
            move |on| {
                if let Some(app) = app.upgrade()
                    && let Err(error) = app.settings.borrow_mut().set_selection_details(on)
                {
                    eprintln!("hoard-gnome: could not keep the settings: {error}");
                }
            }
        };
        let viewer_repeat = self.settings.borrow().playback_repeat();
        let on_viewer_repeat = {
            let app = Rc::downgrade(self);
            move |on| {
                if let Some(app) = app.upgrade()
                    && let Err(error) = app.settings.borrow_mut().set_playback_repeat(on)
                {
                    eprintln!("hoard-gnome: could not keep the settings: {error}");
                }
            }
        };
        let window = Window::new(
            &self.application,
            size,
            menu.upcast_ref(),
            try_again,
            copy_details,
            on_close,
            tile_size,
            on_tile_size,
            viewer_details,
            on_viewer_details,
            selection_details,
            on_selection_details,
            viewer_repeat,
            on_viewer_repeat,
            self.scroll_wheel.clone(),
        );
        window.draw(self.supervisor.borrow().state());
        if let Some(core) = &*self.core.borrow() {
            window.set_core(core, &self.paths.socket(), self.devel_item());
            // The shell's states so far went to no window.
            window.shell_changed(&core.shell().state());
        }
        if let Some(state) = &*self.uploads.borrow() {
            window.uploads_changed(state);
        }
        // A notification of a batch's end goes when the window comes to the front.
        window.widget().connect_is_active_notify({
            let app = Rc::downgrade(self);
            move |window| {
                if window.is_active()
                    && let Some(app) = app.upgrade()
                {
                    app.application.withdraw_notification(BATCH_NOTIFICATION);
                }
            }
        });
        window.present();
        *self.window.borrow_mut() = Some(window);
    }

    /// Keeps the app running without a window and says so in Background Apps.
    fn hide_into_background(self: &Rc<Self>) {
        self.background_hold
            .borrow_mut()
            .get_or_insert_with(|| self.application.hold());
        self.set_status();
    }

    /// Gives Background Apps the line for the library's state now, unless it was the last
    /// one given; none while quitting.
    fn set_status(self: &Rc<Self>) {
        let line = background::status_line(
            self.supervisor.borrow().state(),
            self.sharing.borrow().on(),
            self.uploads.borrow().as_ref(),
        );
        let Some(line) = line else {
            return;
        };
        let Some(asked) = self.status.borrow_mut().ask(&line) else {
            return;
        };
        let app = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if !portal::set_status(&line).await
                && let Some(app) = app.upgrade()
            {
                app.status.borrow_mut().refused(asked);
            }
        });
    }

    /// The window was asked to close: hides it and, unless the system or the preference
    /// says otherwise, keeps the library running; otherwise quits.
    fn close_window(self: &Rc<Self>) {
        // The question before a quit stands: the window stays up under it.
        if self.asking.get() {
            return;
        }
        // Closing that quits asks first, with the window still up.
        let run = self.settings.borrow().background().run;
        let system = self.system.borrow().system();
        let close = background::on_close(run, &system, self.supervisor.borrow().state());
        if close == Close::Quit && self.unsent() > 0 {
            self.quit();
            return;
        }
        if let Some(window) = &*self.window.borrow() {
            if let Err(error) = self.settings.borrow_mut().set_window(window.size()) {
                eprintln!("hoard-gnome: could not keep the window's size: {error}");
            }
            self.keep_last_shown(window);
            self.keep_devel_item(window);
            window.hide();
        }
        self.close_share();
        self.background_hold
            .borrow_mut()
            .get_or_insert_with(|| self.application.hold());
        // Where no answer of the portal's would keep Hoard, it is not asked.
        let close = background::on_close(run, &System::NoPortal, self.supervisor.borrow().state());
        if close == Close::Quit {
            self.quit();
            return;
        }
        let shown = self.shown.get();
        let asked = self.system.borrow_mut().ask();
        let app = self.clone();
        glib::spawn_future_local(async move {
            let at_login = app.settings.borrow().background().at_login;
            let system = portal::request_background(at_login).await;
            app.apply(asked, system);
            // Opened again while the portal answered: nothing to hide or quit.
            if app.shown.get() != shown {
                return;
            }
            // Read first: a `Ref` held through the match would still be alive when
            // `quit` borrows the settings mutably.
            let run = app.settings.borrow().background().run;
            let close = background::on_close(run, &system, app.supervisor.borrow().state());
            match close {
                Close::Quit => app.quit(),
                Close::Hide => app.hide_into_background(),
            }
        });
    }

    /// Keeps the answer to request `asked`, unless a later one was made, and shows it in
    /// an open Preferences.
    fn apply(&self, asked: u64, system: System) {
        if self.system.borrow_mut().answered(asked, system) {
            self.show_switches();
        }
    }

    /// Asks the Background portal with the stored Start at Login, keeps its answer if no
    /// later request was made, and calls `then` with it.
    fn ask_portal(self: &Rc<Self>, then: impl FnOnce(&Rc<App>, &System) + 'static) {
        let asked = self.system.borrow_mut().ask();
        let app = self.clone();
        glib::spawn_future_local(async move {
            let at_login = app.settings.borrow().background().at_login;
            let system = portal::request_background(at_login).await;
            then(&app, &system);
            app.apply(asked, system);
        });
    }

    /// Keeps `background` in the settings file.
    fn store(&self, background: Background) {
        if let Err(error) = self.settings.borrow_mut().set_background(background) {
            eprintln!("hoard-gnome: could not keep the settings: {error}");
        }
    }

    /// Shows the stored settings and the system's answer in an open Preferences.
    fn show_switches(&self) {
        if let Some(preferences) = &*self.preferences.borrow() {
            let shown = background::switches(
                Profile::current(),
                self.settings.borrow().background(),
                &self.system.borrow().system(),
            );
            preferences.show_switches(&shown);
        }
    }

    /// Run in Background was flipped in Preferences.
    fn run_in_background_changed(self: &Rc<Self>, on: bool) {
        let mut background = self.settings.borrow().background();
        background.run = on;
        // Starting at login needs running in the background; the request that follows
        // takes the entry away.
        if !on {
            background.at_login = false;
        }
        self.store(background);
        self.show_switches();
        self.ask_portal(|_, _| {});
    }

    /// Start at Login was flipped in Preferences.
    fn start_at_login_changed(self: &Rc<Self>, on: bool) {
        let mut background = self.settings.borrow().background();
        background.at_login = on;
        self.store(background);
        let request = self.login_requests.get() + 1;
        self.login_requests.set(request);
        self.ask_portal(move |app, system| {
            // Only the latest flip's answer counts, and the setting is turned off only
            // if it is still on and the portal did not set the entry up.
            let mut background = app.settings.borrow().background();
            if app.login_requests.get() == request
                && background::turn_login_off(on, background.at_login, system)
            {
                background.at_login = false;
                app.store(background);
            }
        });
    }

    /// Show Sensitive Items was turned on or off in Preferences.
    fn show_sensitive_changed(self: &Rc<Self>, show: bool) {
        let shell = self.core.borrow().as_ref().map(|core| core.shell());
        let Some(shell) = shell else {
            self.show_sensitive_failed();
            return;
        };
        let guard = crate::pending::app().begin();
        let app = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = shell.show_sensitive(show).await;
            drop(guard);
            if result.is_err()
                && let Some(app) = app.upgrade()
            {
                app.show_sensitive_failed();
            }
        });
    }

    /// Show Sensitive Items could not be changed.
    fn show_sensitive_failed(&self) {
        self.sensitive_switch.borrow_mut().failed();
        if let Some(preferences) = &*self.preferences.borrow() {
            preferences.show_sensitive_failed();
        }
    }

    /// Opens Preferences over the window.
    fn show_preferences(self: &Rc<Self>) {
        if self.preferences.borrow().is_some() {
            return;
        }
        let window = self.window.borrow();
        let Some(window) = window.as_ref() else {
            return;
        };
        let weak = Rc::downgrade(self);
        let preferences = Rc::new(Preferences::new(
            {
                let app = weak.clone();
                move |on| {
                    if let Some(app) = app.upgrade() {
                        app.run_in_background_changed(on);
                    }
                }
            },
            {
                let app = weak.clone();
                move |on| {
                    if let Some(app) = app.upgrade() {
                        app.start_at_login_changed(on);
                    }
                }
            },
            {
                let app = weak.clone();
                move || {
                    if let Some(app) = app.upgrade() {
                        app.handle(Event::TryAgain);
                    }
                }
            },
            {
                let app = weak.clone();
                move || {
                    if let Some(app) = app.upgrade() {
                        app.application.activate_action("share", None);
                    }
                }
            },
            self.scroll_wheel.get(),
            {
                let app = weak.clone();
                move |mode| {
                    if let Some(app) = app.upgrade() {
                        app.scroll_wheel.set(mode);
                        if let Err(error) = app.settings.borrow_mut().set_scroll_wheel(mode) {
                            eprintln!("hoard-gnome: could not keep the settings: {error}");
                        }
                    }
                }
            },
            self.sensitive_switch.clone(),
            {
                let app = weak.clone();
                move |show| {
                    if let Some(app) = app.upgrade() {
                        app.show_sensitive_changed(show);
                    }
                }
            },
            &self.paths.library,
        ));
        preferences.draw(self.supervisor.borrow().state());
        preferences.show_share_row(self.share_enabled());
        {
            let known = self.sharing.borrow();
            preferences.show_sharing(known.on(), known.addresses());
        }
        preferences.dialog().connect_closed({
            let app = weak;
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.preferences.borrow_mut().take();
                }
            }
        });
        preferences.dialog().present(Some(window.widget()));
        *self.preferences.borrow_mut() = Some(preferences);
        self.show_switches();
        // The permission may have changed in Settings since it was last asked.
        self.ask_portal(|_, _| {});
    }

    /// How many files are waiting or uploading.
    fn unsent(&self) -> u32 {
        self.uploads.borrow().as_ref().map_or(0, progress::unsent)
    }

    /// Quits, after asking when files are waiting or uploading: the window comes up to
    /// ask if it is hidden.
    fn quit(self: &Rc<Self>) {
        // Asked for again once it has begun: nothing is asked or written.
        if self.quitting.get() {
            return;
        }
        let body = self.uploads.borrow().as_ref().and_then(progress::quit_body);
        let Some(body) = body else {
            self.quit_now();
            return;
        };
        if self.asking.replace(true) {
            // Asked again (Ctrl+Q once more): the window comes up over what hid it.
            self.show_window();
            return;
        }
        self.show_window();
        let dialog = adw::AlertDialog::new(Some(strings::stop_adding_title()), Some(&body));
        dialog.add_responses(&[
            ("keep", strings::keep_open()),
            ("stop", strings::stop_and_close()),
        ]);
        dialog.set_response_appearance("stop", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("keep"));
        dialog.set_close_response("keep");
        dialog.connect_response(None, {
            let app = Rc::downgrade(self);
            move |_, response| {
                if response == "stop"
                    && let Some(app) = app.upgrade()
                {
                    app.quit_now();
                }
            }
        });
        let window = self
            .window
            .borrow()
            .as_ref()
            .map(|window| window.widget().clone().upcast::<gtk::Window>());
        // In a narrow window the focus lands on Stop and Close by itself.
        let keys = Cell::new(
            window
                .as_ref()
                .map(|window| (guard_focus(&dialog, window), window.clone())),
        );
        // However it goes, the question is over.
        dialog.connect_closed({
            let app = Rc::downgrade(self);
            move |_| {
                if let Some((handler, window)) = keys.take() {
                    window.disconnect(handler);
                }
                if let Some(app) = app.upgrade() {
                    app.asking.set(false);
                }
            }
        });
        if let Some(window) = &window {
            dialog.present(Some(window));
        }
    }

    /// Keeps the window's size, hides the window, waits for the edits on their way and stops
    /// the server, then quits.
    fn quit_now(self: &Rc<Self>) {
        // Quit twice during the wait for the edits sends one `Event::Quit`.
        if self.quitting.replace(true) {
            return;
        }
        // Nothing is written after the cache is removed.
        if let Some(window) = &*self.window.borrow() {
            window.stop_fetches();
        }
        originals::clear(&originals::root());
        self.hold
            .borrow_mut()
            .get_or_insert_with(|| self.application.hold());
        if let Some(window) = &*self.window.borrow() {
            if let Err(error) = self.settings.borrow_mut().set_window(window.size()) {
                eprintln!("hoard-gnome: could not keep the window's size: {error}");
            }
            self.keep_last_shown(window);
            self.keep_devel_item(window);
            window.hide();
        }
        self.close_share();
        // The edits on their way are waited for, two seconds at most, before the library
        // is stopped; the main loop runs meanwhile.
        let app = self.clone();
        glib::spawn_future_local(async move {
            crate::pending::app()
                .wait_idle(async {
                    glib::timeout_future(crate::pending::QUIT_WAIT).await;
                })
                .await;
            app.handle(Event::Quit);
        });
    }

    /// The development copy's item to reopen; none in the app.
    fn devel_item(&self) -> Option<String> {
        if Profile::current() != Profile::Devel {
            return None;
        }
        self.settings.borrow().devel_item()
    }

    /// In the development copy, keeps the id of the item open in `window`, or clears it;
    /// nothing without a core.
    fn keep_devel_item(&self, window: &Window) {
        if Profile::current() != Profile::Devel {
            return;
        }
        // Before the library is made nothing was shown, and nothing is written.
        if self.core.borrow().is_none() {
            return;
        }
        let item = window.open_item();
        if let Err(error) = self.settings.borrow_mut().set_devel_item(item.as_deref()) {
            eprintln!("hoard-gnome: could not keep the open item: {error}");
        }
    }

    /// Has the shell keep the place and the first tile shown in `window`, for the next
    /// run. A small write, made where the window's size is written.
    fn keep_last_shown(&self, window: &Window) {
        let (Some(core), Some((place, position))) = (&*self.core.borrow(), window.last_shown())
        else {
            return;
        };
        if let Err(error) = core.shell().keep_last_shown(place, position) {
            eprintln!("hoard-gnome: could not keep the place shown: {error}");
        }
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
            Action::NoAnswer => {
                let detail = format!(
                    "the server was not ready within {} minutes",
                    ANSWER_DEADLINE.as_secs() / 60
                );
                eprintln!("hoard-gnome: {detail}");
                *self.detail.borrow_mut() = Some(detail);
            }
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
                if state == LibraryState::Ready {
                    self.reopen_sharing();
                } else {
                    self.change_sharing(sharing::Known::library_gone);
                }
                if !sharing::available(&state) {
                    self.close_share();
                }
                self.update_share_enabled();
                if let Some(window) = &*self.window.borrow() {
                    window.draw(&state);
                }
                if let Some(preferences) = &*self.preferences.borrow() {
                    preferences.draw(&state);
                }
                // Only while there is no window is the line Background Apps'.
                if self.background_hold.borrow().is_some() {
                    self.set_status();
                }
            }
        }
    }

    fn spawn(self: &Rc<Self>, generation: u64) {
        let on_line = {
            let app = Rc::downgrade(self);
            move |line: &str| {
                let event = match Upgrade::of_line(line) {
                    Some(Upgrade::Begins) => Event::UpgradeBegan { generation },
                    Some(Upgrade::Ends) => Event::UpgradeEnded { generation },
                    None => return,
                };
                if let Some(app) = app.upgrade() {
                    app.handle(event);
                }
            }
        };
        match ServerProcess::spawn(&self.paths.serve(), self.lines.clone(), on_line) {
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
        // With no process id that server has exited, and its exit is on its way.
        let pid = self
            .process
            .borrow()
            .as_ref()
            .filter(|(of, _)| *of == generation)
            .and_then(|(_, process)| process.pid());
        let Some(pid) = pid else {
            return;
        };
        let (send, made) = futures_channel::oneshot::channel::<Made>();
        let socket = self.paths.socket();
        let store = self.paths.store.clone();
        let live = self.live.clone();
        let slot = self.made.clone();
        std::thread::spawn(move || {
            if let Some(made) = wait_and_make(&socket, pid, &store, &live, generation, &slot) {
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
                            app.watch_shell(&core);
                            app.watch_uploads(&core);
                            if let Some(window) = &*app.window.borrow() {
                                window.set_core(&core, &app.paths.socket(), app.devel_item());
                            }
                            *kept = Some(core);
                            drop(kept);
                            app.update_share_enabled();
                        }
                    }
                    app.handle(Event::CoreMade { generation });
                }
                Err(detail) => {
                    eprintln!("hoard-gnome: {detail}");
                    // Only the running server's failure is the one Copy Details tells.
                    if app.live.load(Ordering::SeqCst) == generation {
                        *app.detail.borrow_mut() = Some(detail);
                    }
                    app.handle(Event::CoreFailed { generation });
                }
            }
        });
    }

    /// Gives the sidebar each state of the shell, for as long as the app runs: the
    /// listener is called on a core thread and the states cross to the main loop.
    fn watch_shell(self: &Rc<Self>, core: &HoardCore) {
        let (send, mut states) = futures_channel::mpsc::unbounded();
        let app = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Some(state) = states.next().await {
                let Some(app) = app.upgrade() else { return };
                if let Some(window) = &*app.window.borrow() {
                    window.shell_changed(&state);
                }
                app.sensitive_switch
                    .borrow_mut()
                    .said(state.sensitive_granted, state.shows_sensitive);
                if let Some(preferences) = &*app.preferences.borrow() {
                    preferences.draw_sensitive();
                }
                app.administer.set(state.abilities.administer);
                app.edit.set(state.abilities.edit);
                app.triage.set(state.abilities.triage);
                app.may_select.set(may_select(state.abilities));
                app.delete_for_good.set(state.abilities.delete_for_good);
                app.update_share_enabled();
            }
        });
        core.shell().watch(Arc::new(ShellStates(send)));
    }

    /// Gives the window each state of the upload list and says what a batch's end is,
    /// for as long as the app runs.
    fn watch_uploads(self: &Rc<Self>, core: &HoardCore) {
        let (send, mut events) = futures_channel::mpsc::unbounded();
        let app = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Some(event) = events.next().await {
                let Some(app) = app.upgrade() else { return };
                match event {
                    UploadEvent::Changed(state) => {
                        if let Some(window) = &*app.window.borrow() {
                            window.uploads_changed(&state);
                        }
                        *app.uploads.borrow_mut() = Some(state);
                        // Only while there is no window is the line Background Apps'.
                        if app.background_hold.borrow().is_some() {
                            app.set_status();
                        }
                    }
                    UploadEvent::BatchFinished(batch) => app.batch_finished(&batch),
                }
            }
        });
        core.uploads().watch(Arc::new(UploadEvents(send)));
    }

    /// A batch has finished: a toast with the window in front, else a notification.
    fn batch_finished(&self, batch: &BatchSummary) {
        if let Some(window) = &*self.window.borrow()
            && window.is_active()
        {
            match progress::toast(batch) {
                Some((text, true)) => window.toast_with_show(&text),
                Some((text, false)) => window.toast(&text),
                None => {}
            }
            return;
        }
        let Some((title, body, button)) = progress::notification(batch) else {
            return;
        };
        let button = match button {
            progress::NotificationButton::Show => Some(("app.show-inbox", strings::show())),
            progress::NotificationButton::Details => {
                Some(("app.show-uploads", strings::show_details()))
            }
            // With no default action a click activates the app, which shows the window.
            progress::NotificationButton::NoButton => None,
        };
        let notification = gio::Notification::new(&title);
        notification.set_body(body.as_deref());
        if let Some((action, label)) = button {
            notification.set_default_action(action);
            notification.add_button(label, action);
        }
        self.application
            .send_notification(Some(BATCH_NOTIFICATION), &notification);
    }

    fn share_enabled(&self) -> bool {
        self.core.borrow().is_some()
            && self.administer.get()
            && sharing::available(self.supervisor.borrow().state())
    }

    fn set_share_enabled(&self, enabled: bool) {
        if let Some(action) = self.application.lookup_action("share")
            && let Ok(action) = action.downcast::<gio::SimpleAction>()
        {
            action.set_enabled(enabled);
        }
        if let Some(preferences) = &*self.preferences.borrow() {
            preferences.show_share_row(enabled);
        }
    }

    fn update_share_enabled(&self) {
        self.set_share_enabled(self.share_enabled());
    }

    /// Makes `change` to what is known of sharing, and shows what it changed in an open
    /// Preferences and, while there is no window, in Background Apps.
    fn change_sharing<R>(self: &Rc<Self>, change: impl FnOnce(&mut sharing::Known) -> R) -> R {
        let (result, on, addresses, changed) = {
            let mut known = self.sharing.borrow_mut();
            let before = (known.on(), known.addresses().to_vec());
            let result = change(&mut known);
            let (on, addresses) = (known.on(), known.addresses().to_vec());
            let changed = before != (on, addresses.clone());
            (result, on, addresses, changed)
        };
        if changed {
            if let Some(preferences) = &*self.preferences.borrow() {
                preferences.show_sharing(on, &addresses);
            }
            if self.background_hold.borrow().is_some() {
                self.set_status();
            }
        }
        result
    }

    /// The library is ready, and its server always starts closed to the network: opens
    /// the listener when the switch is remembered on. A failure leaves the library
    /// running locally and the stored switch as it is.
    fn reopen_sharing(self: &Rc<Self>) {
        let remembered = self.settings.borrow().sharing();
        let Some(ticket) = self.change_sharing(|known| known.library_ready(remembered)) else {
            return;
        };
        let Some(core) = self.core.borrow().clone() else {
            return;
        };
        let Ok(model) = core.sharing() else {
            return;
        };
        let app = self.clone();
        glib::spawn_future_local(async move {
            let answer = model
                .set_sharing(true)
                .await
                .map_err(|error| SharingFailure::Failed {
                    detail: error.to_string(),
                });
            if let Some(failure) = match &answer {
                Ok(state) => state.failure.as_ref(),
                Err(failure) => Some(failure),
            } {
                eprintln!("hoard-gnome: sharing could not be turned on again: {failure:?}");
            }
            let present = model.state();
            app.change_sharing(|known| {
                let answer = answer.as_ref().map_err(Clone::clone);
                known.reopened(ticket, answer, &present);
            });
        });
    }

    /// Closes Share With Other Devices if it is open, so that it stops watching.
    fn close_share(&self) {
        let share = self.share.borrow().clone();
        if let Some(share) = share {
            share.dialog().force_close();
        }
    }

    /// Opens Share With Other Devices over Preferences if it is open, else the window.
    fn show_share(self: &Rc<Self>) {
        if self.share.borrow().is_some() || !self.share_enabled() {
            return;
        }
        let Some(core) = self.core.borrow().clone() else {
            return;
        };
        let Ok(model) = core.sharing() else {
            return;
        };
        let parent: gtk::Widget = match &*self.preferences.borrow() {
            Some(preferences) => preferences.dialog().clone().upcast(),
            None => match &*self.window.borrow() {
                Some(window) => window.widget().clone().upcast(),
                None => return,
            },
        };
        let weak = Rc::downgrade(self);
        let start_failure = self.sharing.borrow().start_failure().cloned();
        let shared = model.clone();
        let share = Rc::new(ShareDialog::new(
            model,
            start_failure,
            {
                let app = weak.clone();
                move |state| {
                    if let Some(app) = app.upgrade() {
                        app.change_sharing(|known| known.told(state));
                    }
                }
            },
            {
                let app = weak.clone();
                move |state| {
                    let Some(app) = app.upgrade() else { return };
                    if let Err(error) = app.settings.borrow_mut().set_sharing(state.on) {
                        eprintln!("hoard-gnome: could not keep the settings: {error}");
                    }
                    // Closed before the answer, the dialog is told no more states.
                    if app.share.borrow().is_none() {
                        app.change_sharing(|known| known.told(state));
                    }
                }
            },
        ));
        share.dialog().connect_closed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.share.borrow_mut().take();
                let present = shared.state();
                app.change_sharing(|known| known.dialog_closed(&present));
            }
        });
        share.dialog().present(Some(&parent));
        *self.share.borrow_mut() = Some(share);
    }

    /// Opens Keyboard Shortcuts over the window.
    fn show_shortcuts(self: &Rc<Self>) {
        let window = self.window.borrow();
        let Some(window) = window.as_ref() else {
            return;
        };
        if self.shortcuts_open.replace(true) {
            return;
        }
        let dialog = dialogs::shortcuts(
            self.edit.get(),
            self.triage.get(),
            self.delete_for_good.get(),
            self.may_select.get(),
        );
        dialog.connect_closed({
            let app = Rc::downgrade(self);
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.shortcuts_open.set(false);
                }
            }
        });
        dialog.present(Some(window.widget()));
    }

    /// Opens About over the window, with the details Copy Details copies.
    fn show_about(self: &Rc<Self>) {
        if self.about_open.replace(true) {
            return;
        }
        let app = self.clone();
        glib::spawn_future_local(async move {
            let details = app.details().await;
            let window = app.window.borrow();
            let Some(window) = window.as_ref() else {
                app.about_open.set(false);
                return;
            };
            let dialog = dialogs::about(&details);
            dialog.connect_closed({
                let app = Rc::downgrade(&app);
                move |_| {
                    if let Some(app) = app.upgrade() {
                        app.about_open.set(false);
                    }
                }
            });
            dialog.present(Some(window.widget()));
        });
    }

    /// What Copy Details copies.
    async fn details(&self) -> String {
        let server_version = server_version(&self.paths.server).await;
        details(
            &server_version,
            self.detail.borrow().as_deref(),
            &self.lines.borrow(),
        )
    }

    /// Copies the versions, why the last start failed and the server's last lines, and
    /// says so.
    fn copy_details(self: &Rc<Self>) {
        let app = self.clone();
        glib::spawn_future_local(async move {
            let details = app.details().await;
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
        strings::details_app_version(hoard_api::VERSION),
        strings::details_server_version(server_version),
    ];
    details.extend(detail.map(str::to_owned));
    details.extend(lines.iter().map(str::to_owned));
    details.join("\n")
}

/// On a plain thread: asks the server over `socket` every [`ASK_EVERY`] until it
/// answers, while the server of `generation` runs; then makes the core into `slot`
/// unless it is made. A socket that the process `pid` does not listen on is another
/// server's, which is not asked. None if the server of `generation` exited first.
fn wait_and_make(
    socket: &Path,
    pid: i32,
    store: &Path,
    live: &AtomicU64,
    generation: u64,
    slot: &Mutex<Option<Arc<HoardCore>>>,
) -> Option<Made> {
    let runtime = match Core::new() {
        Ok(runtime) => runtime,
        Err(error) => return Some(Err(format!("could not start a runtime: {error}"))),
    };
    let client = ApiClient::local(Arc::new(ReqwestHttpClient::unix_socket(socket)));
    let mut ours = false;
    loop {
        if live.load(Ordering::SeqCst) != generation {
            return None;
        }
        // Once it has been this server's, it is not looked at again.
        ours = ours || answers_as(socket, pid);
        if ours {
            let client = client.clone();
            if let Ok(Ok(_)) = runtime.block_on(async move { client.server_info().await }) {
                break;
            }
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "the app's poll for the server process to answer, on its own thread"
        )]
        std::thread::sleep(ASK_EVERY);
    }
    drop(runtime);
    Some(make_once(slot, || {
        HoardCore::new(
            Arc::new(ReqwestHttpClient::new()),
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(Arc::new(ReqwestHttpClient::unix_socket(socket))),
            None,
        )
        .map_err(|error| format!("could not make the core: {error}"))
    }))
}

/// Makes what `slot` holds with `make` unless it holds it already, holding the lock
/// meanwhile so that one is made at a time. What was made, none if it was made already,
/// or why it could not be made, which leaves the slot for the next to try.
fn make_once<T: Clone>(
    slot: &Mutex<Option<T>>,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<Option<T>, String> {
    let mut slot = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_some() {
        return Ok(None);
    }
    let made = make()?;
    *slot = Some(made.clone());
    Ok(Some(made))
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
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[test]
    fn the_core_is_made_once_and_kept() {
        let slot = Mutex::new(None);
        assert_eq!(make_once(&slot, || Ok(1)), Ok(Some(1)));
        assert_eq!(make_once(&slot, || panic!("made again")), Ok(None));
        assert_eq!(*slot.lock().unwrap(), Some(1));
    }

    #[test]
    fn a_core_that_could_not_be_made_leaves_the_next_to_try() {
        let slot = Mutex::new(None);
        assert_eq!(
            make_once(&slot, || Err::<u8, _>("no answer".to_owned())),
            Err("no answer".to_owned())
        );
        assert_eq!(make_once(&slot, || Ok(2)), Ok(Some(2)));
    }

    #[test]
    fn one_core_is_made_at_a_time() {
        use std::sync::{Barrier, TryLockError};
        let slot = Arc::new(Mutex::new(None));
        let makes = Arc::new(AtomicUsize::new(0));
        let spawn = |wait: Option<(Arc<Barrier>, Arc<Barrier>)>| {
            let (slot, makes) = (slot.clone(), makes.clone());
            std::thread::spawn(move || {
                make_once(&slot, || {
                    makes.fetch_add(1, Ordering::SeqCst);
                    if let Some((inside, release)) = wait {
                        inside.wait();
                        release.wait();
                    }
                    Ok(())
                })
            })
        };
        // The first maker holds at a barrier, inside `make`, until the test lets it go.
        let (inside, release) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
        let first = spawn(Some((inside.clone(), release.clone())));
        inside.wait();
        // It is making, and the slot's lock is held meanwhile.
        assert!(matches!(slot.try_lock(), Err(TryLockError::WouldBlock)));
        let others: Vec<_> = (0..3).map(|_| spawn(None)).collect();
        release.wait();
        let mut made = vec![first.join().unwrap()];
        made.extend(others.into_iter().map(|t| t.join().unwrap()));
        assert_eq!(makes.load(Ordering::SeqCst), 1);
        assert_eq!(made.iter().filter(|m| *m == &Ok(Some(()))).count(), 1);
    }

    #[test]
    fn details_hold_both_versions_and_the_servers_last_lines() {
        let mut lines = Lines::default();
        lines.push("listening".to_owned());
        lines.push("stopped".to_owned());
        let version = hoard_api::VERSION;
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
