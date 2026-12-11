//! The app's window: the sidebar beside the content, and in the content a page for each
//! state of the bundled library (docs/design/gnome-screens.md, The window and Starting).

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gio, glib};
use hoard_core::libraries::HoardCore;
use hoard_core::shell::{self, ShellState};

use crate::grid::frames;
use crate::grid::thumbnails::Thumbnails;
use crate::grid::view::GridPage;
use crate::settings::WindowSize;
use crate::sidebar::{self, Place, Sidebar};
use crate::strings;
use crate::supervisor::{Failure, LibraryState};
use hoard_api::serve::ServeFailure;

/// The stack's pages.
const NOTHING: &str = "nothing";
const STARTING: &str = "starting";
const COULD_NOT_START: &str = "could-not-start";
const STOPPED: &str = "stopped";
const GRID: &str = "grid";

/// The width under which the sidebar slides over the content.
const NARROW: &str = "max-width: 700sp";

/// The window's smallest size, Files' minimum.
const MIN_WIDTH: i32 = 360;
const MIN_HEIGHT: i32 = 294;

/// What the content shows for the library's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Nothing,
    Starting,
    CouldNotStart,
    Stopped,
    Grid,
}

/// The banner over a grid while the library is not running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Banner {
    /// "The library stopped. Starting it again…"
    Restarting,
    /// "The library stopped", with Start Again.
    Stopped,
}

/// What the content shows for the library's `state`, with or without a grid on screen,
/// `was_ready` once the library has been ready in this run: a grid stays under a banner
/// while the library restarts or once it has stopped; with no grid, the pages of
/// Starting. None while quitting, which changes nothing.
fn library_view(
    state: &LibraryState,
    grid_shown: bool,
    was_ready: bool,
) -> Option<(Shown, Option<Banner>)> {
    Some(match (state, grid_shown) {
        (LibraryState::Quitting, _) => return None,
        (LibraryState::Ready, true) => (Shown::Grid, None),
        // The first start makes the grid as the library answers, before it is Ready.
        (LibraryState::Starting { .. }, true) if !was_ready => (Shown::Grid, None),
        (LibraryState::Starting { .. }, true) => (Shown::Grid, Some(Banner::Restarting)),
        (LibraryState::Stopped, true) => (Shown::Grid, Some(Banner::Stopped)),
        (LibraryState::Ready | LibraryState::Starting { shown: false }, false) => {
            (Shown::Nothing, None)
        }
        (LibraryState::Starting { shown: true }, false) => (Shown::Starting, None),
        // A fresh start (Try Again, Start Again) that failed says why on its page.
        (LibraryState::CouldNotStart(_), _) => (Shown::CouldNotStart, None),
        (LibraryState::Stopped, false) => (Shown::Stopped, None),
    })
}

/// Whether the library is back: Ready again, after it had been Ready and went away.
fn came_back(was_ready: bool, before: &LibraryState, now: &LibraryState) -> bool {
    was_ready && *before != LibraryState::Ready && *now == LibraryState::Ready
}

/// Whether the user's role can add, once the role is read.
fn can_add(state: &ShellState) -> Option<bool> {
    state.role.map(|_| state.abilities.add)
}

/// The grid's place for a place of the sidebar: All and the Inbox have grids yet.
fn grid_place(place: &Place) -> Option<shell::Place> {
    match place {
        Place::All => Some(shell::Place::All),
        Place::Inbox => Some(shell::Place::Inbox),
        Place::Tags | Place::Collection { .. } => None,
    }
}

/// The content beside the sidebar: the page of the library's state, or the grid of the
/// chosen place.
struct Content {
    stack: gtk::Stack,
    grid_bin: adw::Bin,
    banner: adw::Banner,
    title: adw::WindowTitle,
    could_not_start: adw::StatusPage,
    library: RefCell<LibraryState>,
    /// Whether the library has been Ready in this run.
    was_ready: Cell<bool>,
    place: RefCell<Place>,
    /// What grids are made with, once the core is made.
    maker: RefCell<Option<(Arc<HoardCore>, Rc<Thumbnails>)>>,
    grid: RefCell<Option<Rc<GridPage>>>,
    /// Unknown until the user's role is read.
    can_add: Cell<Option<bool>>,
    /// The place and position kept from the last run, for its first grid.
    restore: Cell<Option<(shell::Place, u64)>>,
}

impl Content {
    /// Shows `place`, making its grid when it has one; `focus` puts the keyboard's focus
    /// in it.
    fn choose(&self, place: &Place, focus: bool) {
        self.title.set_title(&place.title());
        *self.place.borrow_mut() = place.clone();
        self.grid.borrow_mut().take();
        self.grid_bin.set_child(None::<&gtk::Widget>);
        if let (Some(grid_place), Some((core, loader))) = (grid_place(place), &*self.maker.borrow())
        {
            let position = match self.restore.take() {
                Some((kept, position)) if kept == grid_place => Some(position),
                _ => None,
            };
            match GridPage::new(
                core,
                grid_place,
                loader.clone(),
                self.can_add.get(),
                position,
            ) {
                Ok(page) => {
                    self.grid_bin.set_child(Some(page.widget()));
                    *self.grid.borrow_mut() = Some(page);
                }
                Err(error) => eprintln!("hoard-gnome: no grid of {grid_place:?}: {error}"),
            }
        }
        self.draw();
        // Once the grid is the stack's visible child, which it can then take focus in.
        if focus && let Some(grid) = &*self.grid.borrow() {
            grid.focus();
        }
    }

    /// Takes the library's state: a library back from a restart has the grid ask again
    /// for the thumbnails that failed while it was away.
    fn set_library(&self, state: &LibraryState) {
        let before = self.library.replace(state.clone());
        if came_back(self.was_ready.get(), &before, state)
            && let Some(grid) = &*self.grid.borrow()
        {
            grid.retry_thumbnails();
        }
        if *state == LibraryState::Ready {
            self.was_ready.set(true);
        }
        self.draw();
    }

    fn draw(&self) {
        let Some((shown, banner)) = library_view(
            &self.library.borrow(),
            self.grid.borrow().is_some(),
            self.was_ready.get(),
        ) else {
            return;
        };
        if let LibraryState::CouldNotStart(failure) = *self.library.borrow() {
            self.could_not_start.set_description(Some(reason(failure)));
        }
        self.stack.set_visible_child_name(match shown {
            Shown::Nothing => NOTHING,
            Shown::Starting => STARTING,
            Shown::CouldNotStart => COULD_NOT_START,
            Shown::Stopped => STOPPED,
            Shown::Grid => GRID,
        });
        match banner {
            Some(Banner::Restarting) => {
                self.banner.set_title(strings::grid_library_restarting());
                self.banner.set_button_label(None);
            }
            Some(Banner::Stopped) => {
                self.banner.set_title(strings::grid_library_stopped());
                self.banner.set_button_label(Some(strings::start_again()));
            }
            None => {}
        }
        self.banner.set_revealed(banner.is_some());
    }
}

/// The window and the parts of it that change.
pub struct Window {
    window: adw::ApplicationWindow,
    sidebar: Rc<Sidebar>,
    toasts: adw::ToastOverlay,
    content: Rc<Content>,
}

impl Window {
    /// Builds the window. `try_again` is called by Try Again and both Start Agains,
    /// `copy_details` by Copy Details, `on_close` when the window is asked to close, by
    /// its close button or Ctrl+W; the window stays until `on_close` hides it.
    pub fn new(
        application: &adw::Application,
        size: WindowSize,
        menu: &gio::MenuModel,
        try_again: impl Fn() + Clone + 'static,
        copy_details: impl Fn() + Clone + 'static,
        on_close: impl Fn() + 'static,
    ) -> Window {
        let stack = gtk::Stack::new();
        stack.add_named(&adw::Bin::new(), Some(NOTHING));

        let starting = adw::StatusPage::builder()
            .title(strings::library_starting())
            .build();
        starting.set_paintable(Some(&adw::SpinnerPaintable::new(Some(&starting))));
        stack.add_named(&starting, Some(STARTING));

        let could_not_start = failure_page(
            strings::library_could_not_start(),
            strings::try_again(),
            try_again.clone(),
            copy_details.clone(),
        );
        stack.add_named(&could_not_start, Some(COULD_NOT_START));

        let stopped = failure_page(
            strings::library_stopped(),
            strings::start_again(),
            try_again.clone(),
            copy_details,
        );
        stopped.set_description(Some(strings::library_stopped_description()));
        stack.add_named(&stopped, Some(STOPPED));
        let grid_bin = adw::Bin::new();
        stack.add_named(&grid_bin, Some(GRID));

        let banner = adw::Banner::new("");
        banner.connect_button_clicked({
            let try_again = try_again.clone();
            move |_| try_again()
        });

        let title = adw::WindowTitle::new(&Place::All.title(), "");
        let sidebar_button = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text(strings::show_sidebar())
            .visible(false)
            .build();
        let content_header = adw::HeaderBar::builder().title_widget(&title).build();
        content_header.pack_start(&sidebar_button);
        let content_view = adw::ToolbarView::new();
        content_view.add_top_bar(&content_header);
        content_view.add_top_bar(&banner);
        content_view.set_content(Some(&stack));

        let content = Rc::new(Content {
            stack,
            grid_bin,
            banner,
            title,
            could_not_start,
            library: RefCell::new(LibraryState::Starting { shown: false }),
            was_ready: Cell::new(false),
            place: RefCell::new(Place::All),
            maker: RefCell::new(None),
            grid: RefCell::new(None),
            can_add: Cell::new(None),
            restore: Cell::new(None),
        });

        let split = adw::OverlaySplitView::builder()
            .content(&content_view)
            .build();
        let sidebar = Sidebar::new(menu, {
            let (content, split) = (Rc::downgrade(&content), split.clone());
            move |place, chosen| {
                if let Some(content) = content.upgrade() {
                    content.choose(place, false);
                }
                // Only a person's choice puts the overlaid sidebar away.
                if chosen && split.is_collapsed() {
                    split.set_show_sidebar(false);
                }
            }
        });
        split.set_sidebar(Some(sidebar.widget()));
        split
            .bind_property("show-sidebar", &sidebar_button, "active")
            .bidirectional()
            .sync_create()
            .build();

        let page = adw::NavigationPage::builder()
            .tag("library")
            .title(strings::app_name())
            .child(&split)
            .build();
        let navigation = adw::NavigationView::new();
        navigation.add(&page);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&navigation));

        let window = adw::ApplicationWindow::builder()
            .application(application)
            .title(strings::app_name())
            .default_width(size.width)
            .default_height(size.height)
            .maximized(size.maximized)
            .width_request(MIN_WIDTH)
            .height_request(MIN_HEIGHT)
            .content(&toasts)
            .build();

        // Under 700 sp the sidebar slides over the content, from a button in the header.
        let breakpoint = adw::Breakpoint::new(
            adw::BreakpointCondition::parse(NARROW).expect("the breakpoint condition parses"),
        );
        breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
        breakpoint.add_setter(&split, "show-sidebar", Some(&false.to_value()));
        breakpoint.add_setter(&sidebar_button, "visible", Some(&true.to_value()));
        window.add_breakpoint(breakpoint);

        // F9 flips the sidebar, only while it is over the content.
        let toggle = gio::SimpleAction::new("toggle-sidebar", None);
        toggle.set_enabled(split.is_collapsed());
        toggle.connect_activate({
            let split = split.clone();
            move |_, _| split.set_show_sidebar(!split.shows_sidebar())
        });
        split.connect_collapsed_notify({
            let toggle = toggle.clone();
            move |split| toggle.set_enabled(split.is_collapsed())
        });
        window.add_action(&toggle);

        // F10: the main menu, from the sidebar's button, which is shown first when the
        // sidebar is over the content.
        let main_menu = gio::SimpleAction::new("main-menu", None);
        main_menu.connect_activate({
            let (split, button) = (split.clone(), sidebar.menu_button().clone());
            move |_, _| {
                if split.is_collapsed() && !split.shows_sidebar() {
                    split.set_show_sidebar(true);
                    let button = button.clone();
                    glib::idle_add_local_once(move || button.popup());
                } else {
                    button.popup();
                }
            }
        });
        window.add_action(&main_menu);

        // F5 and Ctrl+R: the grid shown reads its place again.
        let reload = gio::SimpleAction::new("reload", None);
        reload.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, _| {
                if let Some(content) = content.upgrade()
                    && let Some(grid) = &*content.grid.borrow()
                {
                    grid.reload();
                }
            }
        });
        window.add_action(&reload);

        if frames::wanted() {
            frames::install(&window);
        }
        window.connect_close_request(move |_| {
            on_close();
            glib::Propagation::Stop
        });
        Window {
            window,
            sidebar,
            toasts,
            content,
        }
    }

    /// Shows the window, with the keyboard's focus in the grid.
    pub fn present(&self) {
        self.window.present();
        if let Some(grid) = &*self.content.grid.borrow() {
            grid.focus();
        }
    }

    /// The core is made: grids can be made, with thumbnails over `socket`. Chooses the
    /// place kept from the last run, and its grid scrolls to the position kept.
    pub fn set_core(&self, core: &Arc<HoardCore>, socket: &Path) {
        if self.content.maker.borrow().is_some() {
            return;
        }
        let loader = match Thumbnails::new(socket) {
            Ok(loader) => loader,
            Err(error) => {
                eprintln!("hoard-gnome: no runtime for the thumbnails: {error}");
                return;
            }
        };
        *self.content.maker.borrow_mut() = Some((core.clone(), loader));
        // Unless the person chose a place while the library started.
        if let Some(last) = core.shell().last_shown()
            && self.sidebar.restore(sidebar::restore(last.place))
        {
            self.content.restore.set(Some((last.place, last.position)));
        }
        self.content.choose(&self.sidebar.chosen(), true);
    }

    /// The place shown and the first tile shown in its grid, for the shell to keep;
    /// none before the core is made.
    pub fn last_shown(&self) -> Option<(shell::Place, u64)> {
        self.content.maker.borrow().as_ref()?;
        let place = sidebar::core_place(&self.content.place.borrow());
        let position = self
            .content
            .grid
            .borrow()
            .as_ref()
            .map_or(0, |grid| grid.first_shown());
        Some((place, position))
    }

    /// The window's size as it is kept: its size unmaximised, and whether it is
    /// maximised.
    pub fn size(&self) -> WindowSize {
        let (width, height) = self.window.default_size();
        WindowSize {
            width,
            height,
            maximized: self.window.is_maximized(),
        }
    }

    /// The window, to be the parent of the dialogs.
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.window
    }

    /// Shows what the shell's state gives in the sidebar, and in the empty library's
    /// page whether the user can add.
    pub fn shell_changed(&self, state: &ShellState) {
        self.sidebar.update(state);
        let can_add = can_add(state);
        self.content.can_add.set(can_add);
        if let Some(grid) = &*self.content.grid.borrow() {
            grid.set_can_add(can_add);
        }
    }

    pub fn hide(&self) {
        self.window.set_visible(false);
    }

    /// Shows what the content shows for `state`.
    pub fn draw(&self, state: &LibraryState) {
        self.content.set_library(state);
    }

    /// Puts `details` on the clipboard and says so.
    pub fn copy(&self, details: &str) {
        self.window.clipboard().set_text(details);
        self.toasts
            .add_toast(adw::Toast::new(strings::details_copied()));
    }
}

/// The reason the library could not start, in a sentence.
fn reason(failure: Failure) -> &'static str {
    match failure {
        Failure::Serve(ServeFailure::InUse) => strings::library_in_use(),
        Failure::Serve(ServeFailure::NotWritable) => strings::library_not_writable(),
        Failure::Serve(ServeFailure::NewerLibrary) => strings::library_newer(),
        Failure::Other => strings::library_server_failed(),
    }
}

/// A status page with the warning icon, `title`, a suggested pill that calls `again`
/// and Copy Details.
fn failure_page(
    title: &str,
    again_label: &str,
    again: impl Fn() + 'static,
    copy_details: impl Fn() + 'static,
) -> adw::StatusPage {
    let again_button = gtk::Button::builder()
        .label(again_label)
        .css_classes(["pill", "suggested-action"])
        .build();
    again_button.connect_clicked(move |_| again());
    let copy_button = gtk::Button::builder()
        .label(strings::copy_details())
        .css_classes(["pill"])
        .build();
    copy_button.connect_clicked(move |_| copy_details());
    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk::Align::Center)
        .build();
    buttons.append(&again_button);
    buttons.append(&copy_button);
    adw::StatusPage::builder()
        .icon_name("dialog-warning-symbolic")
        .title(title)
        .child(&buttons)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoard_core::libraries::LibraryRole;
    use hoard_core::shell::{Abilities, ShellConnection};

    #[test]
    fn a_grid_stays_under_a_banner_while_the_library_is_not_running() {
        let starting = LibraryState::Starting { shown: true };
        let quick = LibraryState::Starting { shown: false };
        let failed = LibraryState::CouldNotStart(Failure::Other);
        let view = |state: &LibraryState, grid| library_view(state, grid, true);
        assert_eq!(view(&LibraryState::Ready, true), Some((Shown::Grid, None)));
        assert_eq!(
            view(&quick, true),
            Some((Shown::Grid, Some(Banner::Restarting)))
        );
        assert_eq!(
            view(&starting, true),
            Some((Shown::Grid, Some(Banner::Restarting)))
        );
        assert_eq!(
            view(&LibraryState::Stopped, true),
            Some((Shown::Grid, Some(Banner::Stopped)))
        );
        assert_eq!(view(&failed, true), Some((Shown::CouldNotStart, None)));
        assert_eq!(view(&LibraryState::Quitting, true), None);
    }

    #[test]
    fn with_no_grid_the_pages_of_starting_stay() {
        let view = |state: &LibraryState| library_view(state, false, false);
        assert_eq!(view(&LibraryState::Ready), Some((Shown::Nothing, None)));
        assert_eq!(
            view(&LibraryState::Starting { shown: false }),
            Some((Shown::Nothing, None))
        );
        assert_eq!(
            view(&LibraryState::Starting { shown: true }),
            Some((Shown::Starting, None))
        );
        assert_eq!(
            view(&LibraryState::CouldNotStart(Failure::Other)),
            Some((Shown::CouldNotStart, None))
        );
        assert_eq!(view(&LibraryState::Stopped), Some((Shown::Stopped, None)));
        assert_eq!(view(&LibraryState::Quitting), None);
    }

    #[test]
    fn the_first_start_shows_its_grid_with_no_banner() {
        for shown in [false, true] {
            assert_eq!(
                library_view(&LibraryState::Starting { shown }, true, false),
                Some((Shown::Grid, None))
            );
        }
        // A stopped library says so whether or not it was ever ready.
        assert_eq!(
            library_view(&LibraryState::Stopped, true, false),
            Some((Shown::Grid, Some(Banner::Stopped)))
        );
    }

    #[test]
    fn the_library_is_back_when_ready_again_after_going_away() {
        let ready = LibraryState::Ready;
        let starting = LibraryState::Starting { shown: true };
        assert!(came_back(true, &starting, &ready));
        assert!(came_back(true, &LibraryState::Stopped, &ready));
        // The first start is not a return.
        assert!(!came_back(false, &starting, &ready));
        assert!(!came_back(true, &ready, &ready));
        assert!(!came_back(true, &ready, &starting));
    }

    #[test]
    fn whether_the_user_can_add_is_unknown_until_the_role_is_read() {
        let mut state = ShellState {
            library: Some("l".to_owned()),
            name: String::new(),
            user_name: String::new(),
            server_version: None,
            role: None,
            abilities: Abilities {
                add: false,
                make_collection: false,
                see_trash: false,
                administer: false,
            },
            inbox_count: None,
            collections: None,
            connection: ShellConnection::Connecting,
        };
        assert_eq!(can_add(&state), None);
        state.role = Some(LibraryRole::Viewer);
        assert_eq!(can_add(&state), Some(false));
        state.role = Some(LibraryRole::Editor);
        state.abilities.add = true;
        assert_eq!(can_add(&state), Some(true));
    }

    #[test]
    fn all_and_the_inbox_have_grids() {
        assert_eq!(grid_place(&Place::All), Some(shell::Place::All));
        assert_eq!(grid_place(&Place::Inbox), Some(shell::Place::Inbox));
        assert_eq!(grid_place(&Place::Tags), None);
        let collection = Place::Collection {
            id: 1,
            name: "Trips".to_owned(),
        };
        assert_eq!(grid_place(&collection), None);
    }

    #[test]
    fn each_failure_has_its_sentence() {
        assert_eq!(
            reason(Failure::Serve(ServeFailure::InUse)),
            "Another copy of Hoard is using this library"
        );
        assert_eq!(
            reason(Failure::Serve(ServeFailure::NotWritable)),
            "The folder it is kept in cannot be written to"
        );
        assert_eq!(
            reason(Failure::Serve(ServeFailure::NewerLibrary)),
            "It was last opened by a newer version of Hoard"
        );
        assert_eq!(reason(Failure::Other), "Hoard's server could not start");
    }
}
