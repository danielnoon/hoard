//! The app's window: the sidebar beside the content, and in the content a page for each
//! state of the bundled library (docs/design/gnome-screens.md, The window and Starting).

use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gio, glib, pango};
use hoard_core::grid::{
    ChildKind, GridChild, GridModel, GridSearch, GridState, GridStatus, SelectionState, Tile,
};
use hoard_core::libraries::HoardCore;
use hoard_core::query::TextUnits;
use hoard_core::query::{QueryEditor, QueryState};
use hoard_core::shell::{self, Abilities, ShellState, TrashEmptying};
use hoard_core::upload_queue::UploadListState;
use hoard_core::viewer::ItemViewer;

use crate::action_bar::{ActionBar, Shown as ActionsShown};
use crate::adding::{self, Adding};
use crate::grid::frames;
use crate::grid::layout::TileSize;
use crate::grid::order::{self, DirectionRow};
use crate::grid::place_row::detach;
use crate::grid::thumbnails::Thumbnails;
use crate::grid::view::{GridPage, Kept, PageEvents, Widths, utc_offset_minutes};
use crate::grid::view_options::ViewOptions;
use crate::item_actions::{ItemActions, Target, Verb};
use crate::item_states::{
    self, Change, Command, ItemStates, Leaving, Repeats, Selections, SentSelection, Stage, Subject,
    Undone,
};
use crate::navigation::{
    self, History, Location, Reopen, Restored, child_location, follows_unprompted, parent,
    path_parts, position_to_keep, restored_by, top_of, up_location,
};
use crate::new_collection::{self, Where};
use crate::new_collection_dialog;
use crate::originals::{self, Originals};
use crate::profile::Profile;
use crate::progress_widgets::Progress;
use crate::search::{self, TextChange, Width};
use crate::search_suggestions::{Completion, SearchSuggestions};
use crate::selection_actions::{SelectionActions, StateChangeAsked};
use crate::selection_details::{self, PaneEvents, SelectionDetails};
use crate::selection_edits::{SelectionEdits, TagEdit};
use crate::selection_header::SelectionHeader;
use crate::settings::WindowSize;
use crate::sidebar::{self, Place, Sidebar};
use crate::strings;
use crate::supervisor::{Failure, LibraryState};
use crate::toasts::{self, Toasts};
use crate::viewer::editing::EscapeStep;
use crate::viewer::wheel::ScrollWheel;
use crate::viewer::{EditSetup, ViewerEvents, ViewerPage};
use hoard_api::serve::ServeFailure;

/// The stack's pages.
const NOTHING: &str = "nothing";
const STARTING: &str = "starting";
const COULD_NOT_START: &str = "could-not-start";
const STOPPED: &str = "stopped";
const GRID: &str = "grid";

/// The width under which the sidebar slides over the content.
const NARROW: &str = "max-width: 700sp";

/// The width under which the search is in a bar under the header.
const NARROWEST: &str = "max-width: 500sp";

/// The scope switch's toggles.
const PLACE: &str = "place";
const EVERYWHERE: &str = "everywhere";

/// The entry's natural width over 700 sp, in characters of the body font: about 440 sp,
/// which grows with Large Text as sp does. Below 700 sp it takes the room there is.
const ENTRY_CHARS: i32 = 44;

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
        // A start that failed, fresh or a restart past its deadline, says why on its
        // page.
        (LibraryState::CouldNotStart(_), _) => (Shown::CouldNotStart, None),
        (LibraryState::Stopped, false) => (Shown::Stopped, None),
    })
}

/// Whether the library is back: Ready again, after it had been Ready and went away.
fn came_back(was_ready: bool, before: &LibraryState, now: &LibraryState) -> bool {
    was_ready && *before != LibraryState::Ready && *now == LibraryState::Ready
}

/// Whether the header has the search of `place`: the Trash cannot be searched, and has
/// its title where the entry is elsewhere (docs/design/interaction.md, Search).
fn searchable(place: shell::Place) -> bool {
    place != shell::Place::Trash
}

/// Whether the grid of `place` takes the focus when it is shown: `asked` to, or because
/// the entry has it and is to be hidden.
fn grid_takes_focus(asked: bool, place: shell::Place, entry_focused: bool) -> bool {
    asked || entry_focused && !searchable(place)
}

/// Whether the user's role can add, once the role is read.
fn can_add(state: &ShellState) -> Option<bool> {
    state.role.map(|_| state.abilities.add)
}

/// A place the content was at, to come back to: where it was, the grid's model that
/// keeps what it had read, and where the view was.
type Visit = navigation::Visit<Arc<GridModel>, Kept>;

/// Turns the window's own library actions on or off: whether the library is in front, and
/// whether items are being selected in it.
type LibraryActions = Box<dyn Fn(bool, bool)>;

/// The class of the window's toasts while the action bar is revealed.
const OVER_ACTION_BAR: &str = "hoard-over-action-bar";

/// The width under which the details of a selection are a sheet over the grid.
const DETAILS_SHEET: &str = "max-width: 1000sp";

/// The most of the content's height the sheet of a selection's details takes.
const DETAILS_SHARE: f64 = 0.45;

/// The content beside the sidebar: the page of the library's state, or the grid of the
/// place shown.
struct Content {
    stack: gtk::Stack,
    grid_bin: adw::Bin,
    banner: adw::Banner,
    title: adw::WindowTitle,
    could_not_start: adw::StatusPage,
    library: RefCell<LibraryState>,
    /// Whether the library has been Ready in this run.
    was_ready: Cell<bool>,
    /// The place shown, or the one to show once the core is made.
    location: RefCell<Location>,
    history: RefCell<History<Visit>>,
    /// What grids are made with, once the core is made.
    maker: RefCell<Option<(Arc<HoardCore>, Rc<Thumbnails>)>>,
    /// Copy and Open in Another App, once the core is made.
    actions: RefCell<Option<Rc<ItemActions>>>,
    /// Move to Trash and Mark as Triaged, once the core is made.
    states: RefCell<Option<Rc<ItemStates>>>,
    /// The commands sent and not yet answered, which a page made meanwhile starts with.
    on_the_way: RefCell<Leaving>,
    /// The same of the actions on a selection.
    selections_on_the_way: RefCell<Selections>,
    /// The actions on a selection, once the core is made.
    selection_actions: RefCell<Option<Rc<SelectionActions>>>,
    /// The bar under the grid while items are being selected, once the window is made.
    action_bar: OnceCell<ActionBar>,
    /// The details of the selection, once the core is made.
    details: OnceCell<Rc<SelectionDetails>>,
    /// The edits of the selection's tags, once the core is made.
    selection_edits: RefCell<Option<Rc<SelectionEdits>>>,
    /// Where the details are beside the grid, and where they are a sheet over it; one of
    /// the two has the pane at a time.
    details_split: OnceCell<adw::OverlaySplitView>,
    details_sheet: OnceCell<adw::BottomSheet>,
    /// Draws nothing: its size is that of what the sheet lies over.
    details_ruler: OnceCell<gtk::DrawingArea>,
    /// Whether the window is narrow enough for the sheet.
    details_narrow: Cell<bool>,
    /// Whether the details are left shown while items are being selected.
    details_on: Cell<bool>,
    /// Called with each change of that, to keep it.
    on_details: Box<dyn Fn(bool)>,
    /// Whether the details are there now.
    details_shown: Cell<bool>,
    /// Set while the app opens or closes the sheet, which is not the person's doing.
    details_placing: Cell<bool>,
    /// F9, and Ctrl+T.
    sidebar_key: OnceCell<(gio::SimpleAction, adw::OverlaySplitView)>,
    tags_key: gio::SimpleAction,
    /// The window's toasts, once the window is made.
    toasts: OnceCell<Rc<Toasts>>,
    /// Whether the key being pressed repeats.
    repeats: Rc<Repeats>,
    /// What editing the viewer's details needs, once the core is made.
    editing: RefCell<Option<(Arc<QueryEditor>, Rc<Toasts>)>>,
    /// What the user's role lets the app offer, as the shell last said.
    abilities: Cell<Abilities>,
    /// Whether sensitive items show here, as the shell last said.
    shows_sensitive: Cell<bool>,
    /// Whether the Trash is being emptied, as the shell last said.
    emptying: Cell<TrashEmptying>,
    grid: RefCell<Option<Rc<GridPage>>>,
    /// The window's pages: the library, and the viewer over it.
    navigation: adw::NavigationView,
    /// The viewer, while it is on the navigation view.
    viewer: RefCell<Option<Rc<ViewerPage>>>,
    /// The id of the item the viewer was opened on by id, until the viewer has an item of
    /// its own or is closed.
    opened_by_id: RefCell<Option<String>>,
    /// Turns the window's own library actions (reload, search, the sidebar, the view
    /// options' button) off while the viewer is open, and on again.
    window_actions: RefCell<Option<LibraryActions>>,
    /// Adding files, once the window is made.
    adding: RefCell<Option<Rc<Adding>>>,
    /// The progress of adding, once the window is made.
    progress: RefCell<Option<Rc<Progress>>>,
    /// Unknown until the user's role is read.
    can_add: Cell<Option<bool>>,
    /// New Collection inside the collection shown, and at the top level; both are enabled
    /// while the role can make a collection.
    new_collection: gio::SimpleAction,
    new_collection_top: gio::SimpleAction,
    /// Whether the role can make a collection.
    can_make: Cell<bool>,
    /// How wide the window is.
    width: Cell<Width>,
    /// Whether the place shown is the one kept from the last run and the person has not
    /// gone anywhere since: one that is gone or not allowed is then replaced by All.
    restored: Cell<bool>,
    sidebar: RefCell<Option<Rc<Sidebar>>>,
    back: gio::SimpleAction,
    forward: gio::SimpleAction,
    up: gio::SimpleAction,
    /// The tile size of every grid shown.
    tile_size: Cell<TileSize>,
    /// Called with each size chosen, to keep it.
    on_tile_size: Box<dyn Fn(TileSize)>,
    /// Whether the viewer's details are open, which each viewer opens as.
    viewer_details: Cell<bool>,
    /// Called with each change of that, to keep it.
    on_viewer_details: Box<dyn Fn(bool)>,
    /// Whether the viewer's videos and sounds play again when they end.
    viewer_repeat: Cell<bool>,
    /// Called with each change of that, to keep it.
    on_viewer_repeat: Box<dyn Fn(bool)>,
    /// What the viewer's plain wheel does, shared with the application's setting.
    scroll_wheel: Rc<Cell<ScrollWheel>>,
    view_options: Rc<ViewOptions>,
    /// The title of a place that cannot be searched, where the entry is in a header that
    /// has no title of its own.
    place_title: adw::WindowTitle,
    /// What holds the narrow header's search button, whose own visibility is the
    /// breakpoint's.
    search_slot: gtk::Box,
    /// The search entry and its scope switch: one widget each, moved between the
    /// header, the row above the grid and the search bar as the width changes.
    entry: gtk::Entry,
    /// The completions hung from the entry, set once the content is made.
    suggestions: OnceCell<Rc<SearchSuggestions>>,
    scope: adw::ToggleGroup,
    /// The scope's first toggle: the name of the place the search started in.
    scope_label: gtk::Label,
    /// The content's header, whose title is the search or, under 500 sp, the place's name.
    header: adw::HeaderBar,
    /// The header's title widget over 500 sp.
    search_box: gtk::Box,
    /// The header shown in its place while items are being selected, once the window is
    /// made.
    selection_header: OnceCell<SelectionHeader>,
    /// Whether items are being selected in the grid shown.
    selecting: Cell<bool>,
    /// The header's button that begins selecting, and its action.
    select_button: gtk::Button,
    select_items: gio::SimpleAction,
    /// Holds the switch at the header's start over 700 sp, and fades it in.
    scope_reveal: gtk::Revealer,
    search_bar: gtk::SearchBar,
    /// What the search bar holds.
    bar_box: gtk::Box,
    /// Whether the app is writing the entry, the switch or the bar itself, so that its
    /// writes start nothing.
    syncing: Cell<bool>,
    /// The scope the first character of the next search is set with.
    pending_everywhere: Cell<bool>,
    /// The pause before the text is set on the shown grid.
    delay: RefCell<Option<glib::SourceId>>,
    /// The grid of a search just begun, until it answers.
    waiting: RefCell<Option<Rc<GridPage>>>,
    sort: gio::SimpleAction,
    sort_direction: gio::SimpleAction,
    shuffle_again: gio::SimpleAction,
    size_action: gio::SimpleAction,
    larger: gio::SimpleAction,
    smaller: gio::SimpleAction,
}

/// Gives the focus back to the widget that had it, a text keeping its cursor and
/// selection: focusing it anew would select all of it, and the next key replace it.
fn refocus(focus: &gtk::Widget) {
    match focus.downcast_ref::<gtk::Text>() {
        Some(text) => {
            text.grab_focus_without_selecting();
        }
        None => {
            focus.grab_focus();
        }
    }
}

impl Content {
    /// Stops the fetches of originals under way.
    fn stop_fetches(&self) {
        if let Some(actions) = &*self.actions.borrow() {
            actions.stop_fetches();
        }
    }

    /// The place the sidebar's `place` row is, at its top level.
    fn row_location(place: &Place) -> Location {
        Location {
            place: sidebar::core_place(place),
            name: match place {
                Place::Collection { name, .. } => Some(name.clone()),
                _ => None,
            },
            path: Vec::new(),
            top: Some(place.top()),
        }
    }

    /// The window title of a place: its name, once it has one.
    fn title_of(location: &Location) -> String {
        match location.place {
            shell::Place::All => strings::place_all().to_owned(),
            shell::Place::Inbox => strings::place_inbox().to_owned(),
            shell::Place::Tags => strings::place_tags().to_owned(),
            shell::Place::Trash => strings::place_trash().to_owned(),
            _ => location.name.clone().unwrap_or_default(),
        }
    }

    /// A page over `model`, or none when there is no core. The page of a search just
    /// begun is the one kept in `waiting`: its states promote it instead of being shown.
    fn make_page(
        self: &Rc<Self>,
        model: Arc<GridModel>,
        kept: Option<Kept>,
        width: Widths,
    ) -> Option<Rc<GridPage>> {
        let (_, loader) = self.maker.borrow().clone()?;
        let weak = Rc::downgrade(self);
        let events = PageEvents {
            open_child: Box::new({
                let weak = weak.clone();
                move |child| {
                    if let Some(content) = weak.upgrade() {
                        content.open_child(&child);
                    }
                }
            }),
            open_item: Box::new({
                let (weak, model) = (weak.clone(), model.clone());
                move |viewer, details| {
                    if let Some(content) = weak.upgrade() {
                        content.open_item(viewer, Some(model.clone()), details);
                    }
                }
            }),
            state: Box::new({
                let (weak, model) = (weak.clone(), model.clone());
                move |state| {
                    if let Some(content) = weak.upgrade() {
                        let waiting = content
                            .waiting
                            .borrow()
                            .as_ref()
                            .is_some_and(|page| Arc::ptr_eq(&page.model(), &model));
                        if waiting {
                            content.waiting_changed(state);
                        } else {
                            content.state_changed(state);
                        }
                    }
                }
            }),
            typed: Box::new({
                let weak = weak.clone();
                move |typed| {
                    if let Some(content) = weak.upgrade() {
                        content.typed(typed);
                    }
                }
            }),
            search_everywhere: Box::new({
                let weak = weak.clone();
                move || {
                    if let Some(content) = weak.upgrade() {
                        content.scope.set_active_name(Some(EVERYWHERE));
                    }
                }
            }),
            item_action: Box::new({
                let weak = weak.clone();
                move |verb: Verb, id| {
                    if let Some(content) = weak.upgrade()
                        && let Some(actions) = content.actions.borrow().clone()
                    {
                        actions.do_verb(verb, Target::Id(id));
                    }
                }
            }),
            ask_delete: Box::new({
                let weak = weak.clone();
                move |subject| {
                    if let Some(content) = weak.upgrade() {
                        content.ask_delete(subject, Box::new(|| {}));
                    }
                }
            }),
            empty_trash: Box::new({
                let weak = weak.clone();
                move |unseen| {
                    if let Some(content) = weak.upgrade() {
                        content.ask_empty_trash(unseen);
                    }
                }
            }),
            range_lost: Box::new({
                let weak = weak.clone();
                move || {
                    if let Some(content) = weak.upgrade()
                        && let Some(toasts) = content.toasts.get()
                    {
                        toasts.add(adw::Toast::new(strings::selection_range_lost()));
                    }
                }
            }),
            selection_action: Box::new({
                let weak = weak.clone();
                move |asked| {
                    if let Some(content) = weak.upgrade() {
                        content.act_on_selection(asked);
                    }
                }
            }),
            state_action: Box::new(move |change, subject| {
                if let Some(content) = weak.upgrade() {
                    content.act_on_state(change, subject, None);
                }
            }),
            is_repeat: {
                let repeats = self.repeats.clone();
                Box::new(move || repeats.is_repeat())
            },
        };
        // `width` is the page replaced's, so that the new one is drawn laid out in its
        // first frame.
        let page = GridPage::new(
            model,
            loader,
            self.can_add.get(),
            kept,
            self.tile_size.get(),
            self.width.get(),
            width,
            self.on_the_way.borrow().clone(),
            self.selections_on_the_way.borrow().clone(),
            events,
        );
        page.set_abilities(self.abilities.get());
        page.set_shows_sensitive(self.shows_sensitive.get());
        page.set_emptying(self.emptying.get());
        page.set_covered(self.viewer.borrow().is_some());
        Some(page)
    }

    /// Asks whether to delete `subject` for good, and on "Delete" deletes it, then
    /// calls `then`.
    fn ask_delete(self: &Rc<Self>, subject: Subject, then: Box<dyn FnOnce()>) {
        let states = self.states.borrow().clone();
        let Some(states) = states else { return };
        let content = Rc::downgrade(self);
        states.ask_delete(subject, move |subject| {
            if let Some(content) = content.upgrade() {
                content.act_on_state(Change::DeleteForGood, subject, None);
                then();
            }
        });
    }

    fn ask_empty_trash(self: &Rc<Self>, unseen: bool) {
        let states = self.states.borrow().clone();
        if let Some(states) = states {
            let content = Rc::downgrade(self);
            states.ask_empty_trash(unseen, move || {
                let grid = content
                    .upgrade()
                    .and_then(|content| content.grid.borrow().clone());
                if let Some(grid) = grid {
                    grid.empty_question_closed();
                }
            });
        }
    }

    /// Does what is asked to the selection in the grid shown.
    fn act_on_selection(self: &Rc<Self>, asked: StateChangeAsked) {
        let actions = self.selection_actions.borrow().clone();
        let page = self.grid.borrow().clone();
        if let (Some(actions), Some(page)) = (actions, page) {
            actions.act(asked, page.model());
        }
    }

    /// Ends the mode over `grid`, if it is the one shown, and puts the focus in it.
    fn end_mode(&self, grid: &Arc<GridModel>) {
        let page = self.grid.borrow().clone();
        if let Some(page) = page.filter(|page| Arc::ptr_eq(&page.model(), grid)) {
            page.end_selecting();
            page.focus();
            self.refresh_selecting();
        }
    }

    /// A selection's action got to `stage`: the grid and that of a search just begun are
    /// told.
    fn selection_stage(&self, sent: &SentSelection, stage: Stage) {
        self.selections_on_the_way
            .borrow_mut()
            .on_the_way(sent, stage);
        for page in [&self.grid, &self.waiting] {
            let page = page.borrow().clone();
            if let Some(page) = page {
                page.selection_stage(sent, stage);
            }
        }
    }

    /// Changes an item's state; `undone` is called if that is undone.
    fn act_on_state(&self, change: Change, subject: Subject, undone: Undone) {
        let states = self.states.borrow().clone();
        if let Some(states) = states {
            states.act(change, subject, undone);
        }
    }

    /// A command got to `stage`: the grid, that of a search just begun, and the viewer
    /// are told.
    fn state_stage(&self, command: &Command, stage: Stage) {
        self.on_the_way.borrow_mut().on_the_way(command, stage);
        for page in [&self.grid, &self.waiting] {
            let page = page.borrow().clone();
            if let Some(page) = page {
                page.stage(command, stage);
            }
        }
        let viewer = self.viewer.borrow().clone();
        if let Some(viewer) = viewer {
            viewer.stage(command, stage);
        }
    }

    /// Shows `location`: a grid over `model` (made if there is none) scrolled to `kept`;
    /// `focus` puts the keyboard's focus in it. With no core yet, only remembers it.
    fn show(
        self: &Rc<Self>,
        location: Location,
        model: Option<Arc<GridModel>>,
        kept: Option<Kept>,
        focus: bool,
    ) {
        self.title.set_title(&Self::title_of(&location));
        self.cancel_delay();
        self.waiting.borrow_mut().take();
        let width = (self.grid.borrow().as_ref()).map_or_else(Widths::default, |page| page.width());
        self.drop_page();
        self.grid_bin.set_child(None::<&gtk::Widget>);
        let place = location.place;
        // Before the entry is hidden, which loses it.
        let focus = grid_takes_focus(focus, place, self.entry_focused());
        *self.location.borrow_mut() = location;
        let made = self.maker.borrow().as_ref().map(|(core, _)| {
            model.map_or_else(
                || core.grid(place, utc_offset_minutes(), TextUnits::Chars),
                Ok,
            )
        });
        match made {
            Some(Ok(model)) => {
                if let Some(page) = self.make_page(model, kept, width) {
                    self.grid_bin.set_child(Some(page.widget()));
                    *self.grid.borrow_mut() = Some(page);
                }
            }
            Some(Err(error)) => eprintln!("hoard-gnome: no grid of {place:?}: {error}"),
            None => {}
        }
        self.update_actions();
        self.refresh_view_options(false);
        self.draw();
        self.place_scope();
        self.sync_search();
        self.refresh_selecting();
        // Under 500 sp the bar closes with the search, unless the cursor is in the entry
        // (the clear button keeps it open), and in a place with no search.
        if self.width.get() == Width::Narrow
            && (!searchable(place) || !self.search_shown() && !self.entry_focused())
        {
            self.syncing.set(true);
            self.search_bar.set_search_mode(false);
            self.syncing.set(false);
        }
        // Once the grid is the stack's visible child, which it can then take focus in.
        if focus && let Some(grid) = &*self.grid.borrow() {
            grid.focus();
        }
    }

    /// Lets go of the page shown, for another to take its place. Its selection ends, so
    /// that coming back finds none.
    fn drop_page(&self) {
        let page = self.grid.borrow_mut().take();
        if let Some(page) = page {
            page.end_selecting();
        }
    }

    /// The place shown, as a visit to come back to; none with no grid.
    fn leaving(&self) -> Option<Visit> {
        let grid = self.grid.borrow();
        let grid = grid.as_ref()?;
        Some(Visit {
            location: self.location.borrow().clone(),
            grid: grid.model(),
            kept: Kept {
                first_shown: grid.first_shown(),
                focused: grid.focused(),
            },
            viewing: None,
        })
    }

    /// Has the sidebar's row follow the top of `location`.
    fn follow(&self, location: &Location) {
        if let (Some(top), Some(sidebar)) = (location.top, &*self.sidebar.borrow()) {
            sidebar.follow(top);
        }
    }

    /// Goes to a new place, leaving the one shown to come back to.
    fn go_to(self: &Rc<Self>, location: Location) {
        self.go_to_viewing(location, None);
    }

    /// Goes to a new place, leaving the one shown to come back to, the viewer on the
    /// tile `viewing` open over it when it comes back.
    fn go_to_viewing(self: &Rc<Self>, location: Location, viewing: Option<(u64, String)>) {
        self.restored.set(false);
        if let Some(visit) = self.leaving() {
            navigation::record_visit(&mut self.history.borrow_mut(), visit, viewing);
        }
        self.follow(&location);
        self.show(location, None, None, true);
    }

    /// A chip of the viewer's details was pressed: closes the viewer and goes to the
    /// tag or collection, leaving the place shown with the viewer's item to come back
    /// to.
    fn follow_from_viewer(self: &Rc<Self>, location: Location) {
        let Some(viewer) = self.close_viewer() else {
            return;
        };
        let viewing = viewer.tile_after().zip(viewer.item_id());
        drop(viewer);
        self.go_to_viewing(location, viewing);
    }

    /// Closes the viewer, if open, for another place to be shown: the grid under it is
    /// not scrolled to its item. The viewer comes back, to be asked where it was.
    fn close_viewer(&self) -> Option<Rc<ViewerPage>> {
        // Taken first, so that the pop finds none to reveal.
        let viewer = self.viewer.borrow_mut().take()?;
        self.opened_by_id.replace(None);
        self.navigation.pop();
        self.library_actions();
        Some(viewer)
    }

    /// Opens a folder tile: the child's place, under the one shown.
    fn open_child(self: &Rc<Self>, child: &GridChild) {
        let location = child_location(&self.location.borrow(), child);
        self.go_to(location);
    }

    /// Opens an item: the viewer over the library, showing the grid's thumbnail of it at
    /// once. `model` is the grid the viewer follows.
    /// `details` opens it with the details shown, which is then how it is kept.
    fn open_item(
        self: &Rc<Self>,
        viewer: Arc<ItemViewer>,
        model: Option<Arc<GridModel>>,
        details: bool,
    ) {
        if self.viewer.borrow().is_some() {
            return;
        }
        let Some((_, loader)) = self.maker.borrow().clone() else {
            return;
        };
        if details {
            self.set_viewer_details(true);
        }
        let events = ViewerEvents {
            ask_delete: Box::new({
                let weak = Rc::downgrade(self);
                move |subject, then| {
                    if let Some(content) = weak.upgrade() {
                        content.ask_delete(subject, then);
                    }
                }
            }),
            state_action: Box::new({
                let weak = Rc::downgrade(self);
                move |change, subject, undone| {
                    if let Some(content) = weak.upgrade() {
                        content.act_on_state(change, subject, undone);
                    }
                }
            }),
            is_repeat: {
                let repeats = self.repeats.clone();
                Box::new(move || repeats.is_repeat())
            },
            go_to: Box::new({
                let weak = Rc::downgrade(self);
                move |place, name, path| {
                    if let Some(content) = weak.upgrade() {
                        content.follow_from_viewer(Location::new(place, Some(name), path));
                    }
                }
            }),
            details_changed: Box::new({
                let weak = Rc::downgrade(self);
                move |open| {
                    if let Some(content) = weak.upgrade() {
                        content.set_viewer_details(open);
                    }
                }
            }),
            repeat_changed: Box::new({
                let weak = Rc::downgrade(self);
                move |on| {
                    if let Some(content) = weak.upgrade()
                        && content.viewer_repeat.replace(on) != on
                    {
                        (content.on_viewer_repeat)(on);
                    }
                }
            }),
        };
        // The grid the viewer follows is the one shown.
        let from = model
            .as_ref()
            .and_then(|_| self.grid.borrow().clone())
            .map(|grid| (grid.run(), grid.leaving()))
            .unwrap_or_default();
        let page = ViewerPage::new(
            viewer,
            model,
            loader,
            self.actions.borrow().clone(),
            self.viewer_details.get(),
            self.viewer_repeat.get(),
            self.scroll_wheel.clone(),
            events,
            self.editing
                .borrow()
                .clone()
                .map(|(editor, toasts)| EditSetup { editor, toasts }),
            self.abilities.get(),
            self.shows_sensitive.get(),
            from,
        );
        self.navigation.push(page.widget());
        *self.viewer.borrow_mut() = Some(page);
        if let Some(grid) = &*self.grid.borrow() {
            grid.set_covered(true);
        }
        self.library_actions();
    }

    /// Keeps whether the viewer's details are open.
    fn set_viewer_details(&self, open: bool) {
        if self.viewer_details.replace(open) != open {
            (self.on_viewer_details)(open);
        }
    }

    /// The viewer was popped: the grid is as it was, with the focus on the tile of the
    /// item last shown, scrolled into view.
    fn viewer_closed(self: &Rc<Self>) {
        let Some(viewer) = self.viewer.borrow_mut().take() else {
            return;
        };
        self.opened_by_id.replace(None);
        let tile = viewer.tile_after();
        drop(viewer);
        self.library_actions();
        let grid = self.grid.borrow().clone();
        if let Some(grid) = grid {
            grid.set_covered(false);
        }
        if let (Some(tile), Some(grid)) = (tile, &*self.grid.borrow()) {
            let grid = Rc::downgrade(grid);
            glib::idle_add_local_once(move || {
                if let Some(grid) = grid.upgrade() {
                    grid.reveal(tile);
                }
            });
        }
    }

    /// Goes to the part of the path bar at `index`.
    fn go_to_path(self: &Rc<Self>, index: usize) {
        let location = self.location.borrow().clone();
        let parts = path_parts(location.place, location.name.as_deref(), &location.path);
        let Some(part) = parts.into_iter().nth(index) else {
            return;
        };
        if part.place == location.place {
            return;
        }
        let name = (part.place != shell::Place::Tags).then_some(part.name);
        self.go_to(Location::new(part.place, name, part.path));
    }

    /// Goes to the parent place (Alt+Up).
    fn up(self: &Rc<Self>) {
        let target = up_location(&self.location.borrow());
        if let Some(target) = target {
            self.go_to(target);
        }
    }

    /// Goes back to the place before (Alt+Left, the mouse's back button).
    fn back(self: &Rc<Self>) {
        // Over the viewer it goes back to the grid.
        if self.viewer.borrow().is_some() {
            self.navigation.pop();
            return;
        }
        let Some(current) = self.leaving() else {
            return;
        };
        let visit = self.history.borrow_mut().back(current);
        if let Ok(visit) = visit {
            self.come_back(visit);
        }
    }

    /// Goes forward again (Alt+Right, the mouse's forward button).
    fn forward(self: &Rc<Self>) {
        let Some(current) = self.leaving() else {
            return;
        };
        let visit = self.history.borrow_mut().forward(current);
        if let Ok(visit) = visit {
            self.come_back(visit);
        }
    }

    /// Shows a place visited, as it was left: its scroll, and the focus when the
    /// keyboard was in the grid.
    fn come_back(self: &Rc<Self>, visit: Visit) {
        self.restored.set(false);
        self.follow(&visit.location);
        let model = visit.grid.clone();
        let mut kept = visit.kept;
        // The viewer is to open again over the item it was left on, which may have moved
        // while the person was elsewhere.
        let reopen = visit.viewing.as_ref().map(|(tile, id)| {
            let reopen = navigation::reopen_at(*tile, id, |at| match model.tiles(at, 1).pop() {
                Some(Tile::Item { item }) => Some(item.id),
                _ => None,
            });
            if let Reopen::At(tile) = reopen {
                // The grid behind it is scrolled to the item.
                kept.first_shown = tile;
            }
            (reopen, id.clone())
        });
        let focus = kept.focused.is_some() && reopen.is_none();
        self.show(visit.location, Some(visit.grid), Some(kept), focus);
        match reopen {
            Some((Reopen::At(tile), _)) => self.open_item(model.open(tile), Some(model), false),
            Some((Reopen::ById, id)) => self.open_item_by_id(id),
            None => {}
        }
    }

    /// Opens the item `id` by itself in the viewer, with no grid behind it to follow.
    fn open_item_by_id(self: &Rc<Self>, id: String) {
        let by_id = self
            .maker
            .borrow()
            .as_ref()
            .map(|(core, _)| core.viewer(id.clone()));
        match by_id {
            Some(Ok(viewer)) => {
                let opened = self.viewer.borrow().is_none();
                self.open_item(viewer, None, false);
                if opened && self.viewer.borrow().is_some() {
                    self.opened_by_id.replace(Some(id));
                }
            }
            Some(Err(error)) => eprintln!("hoard-gnome: no viewer of the item: {error}"),
            None => {}
        }
    }

    /// The item the viewer shows: its own, else the one it was opened on by id while the
    /// viewer is open, else none.
    fn shown_item_id(&self) -> Option<String> {
        let viewer = self.viewer.borrow();
        let viewer = viewer.as_ref()?;
        shown_item(viewer.item_id(), self.opened_by_id.borrow().clone())
    }

    /// Takes a row of the sidebar the person chose: its place, unless the content is at
    /// it already, at its top level, which changes nothing.
    fn choose(self: &Rc<Self>, place: &Place) {
        let target = sidebar::core_place(place);
        if self.location.borrow().place == target
            && self.grid.borrow().is_some()
            && !self.search_shown()
        {
            return;
        }
        let location = Self::row_location(place);
        self.go_to(Location::new(target, location.name, Vec::new()));
    }

    /// The sidebar's chosen row changed under the person (a collection renamed or gone):
    /// only a row that is another top moves the content, without a visit.
    fn row_changed(self: &Rc<Self>, place: &Place) {
        if !follows_unprompted(self.location.borrow().top, place.top()) {
            return;
        }
        self.restored.set(false);
        if let Some(viewer) = self.close_viewer() {
            viewer.save_typed();
        }
        self.show(Self::row_location(place), None, None, false);
    }

    /// Takes a state of the grid shown: the name and path it reads, the title, the
    /// sidebar's row.
    fn state_changed(self: &Rc<Self>, state: &GridState) {
        if state.place != self.location.borrow().place {
            return;
        }
        if self.restored.get() {
            match restored_by(&state.status) {
                // The place kept from the last run is gone, or not for this person.
                Restored::Replace => {
                    self.restored.set(false);
                    let all = Self::row_location(&Place::All);
                    self.follow(&all);
                    self.show(all, None, None, true);
                    return;
                }
                Restored::Wait => {}
                Restored::Done => self.restored.set(false),
            }
        }
        let location = {
            let mut location = self.location.borrow_mut();
            if state.name.is_some() {
                location.name = state.name.clone();
                location.path = state.path.clone();
                location.top = top_of(location.place, true, &location.path);
            }
            location.clone()
        };
        self.title.set_title(&Self::title_of(&location));
        self.follow(&location);
        self.update_actions();
        self.refresh_view_options(false);
        self.refresh_search_ui();
        self.refresh_selecting();
    }

    /// The state of the grid shown, none with no grid or before it has one.
    fn grid_state(&self) -> Option<GridState> {
        self.grid.borrow().as_ref().and_then(|page| page.state())
    }

    /// Shows the sort and direction the grid's state offers in the popover, and sets the
    /// actions' states to follow it, which activates none. `force` sets them anew even to
    /// the values they hold, which has a radio item that was clicked in vain go back.
    fn refresh_view_options(&self, force: bool) {
        let options = self.grid_state().as_ref().and_then(order::options);
        self.view_options.show(options.as_ref());
        for action in [&self.sort, &self.sort_direction, &self.shuffle_again] {
            action.set_enabled(options.is_some() && self.viewer.borrow().is_none());
        }
        let chosen = options
            .as_ref()
            .and_then(|options| options.chosen.clone())
            .unwrap_or_default();
        let direction = match options.as_ref().map(|options| &options.direction) {
            Some(DirectionRow::Pair {
                chosen_descending, ..
            }) => {
                if *chosen_descending {
                    "desc"
                } else {
                    "asc"
                }
            }
            _ => "",
        };
        for (action, value) in [
            (&self.sort, chosen.as_str()),
            (&self.sort_direction, direction),
        ] {
            if force {
                action.set_state(&"".to_variant());
            }
            action.set_state(&value.to_variant());
        }
    }

    /// Orders the grid shown by `order`, which is none when it is in force already. A
    /// grid that cannot keep it is logged, and the popover goes back to the order in force.
    fn set_order(&self, order: impl FnOnce(&GridState) -> Option<hoard_core::grid::GridOrder>) {
        let grid = self.grid.borrow().clone();
        let Some(page) = grid else {
            return;
        };
        // The core's state, not the last one delivered: it holds what was just set.
        let state = page.model().state();
        let Some(order) = order(&state) else {
            return;
        };
        if let Err(error) = page.set_order(order) {
            eprintln!("hoard-gnome: could not set the order: {error}");
            self.refresh_view_options(true);
        }
    }

    /// Lays out the grids at `size`, in the popover and in what is kept.
    fn set_tile_size(&self, size: TileSize) {
        if self.tile_size.replace(size) == size {
            return;
        }
        if let Some(page) = &*self.grid.borrow() {
            page.set_size(size);
        }
        self.view_options.set_size(size);
        self.size_action.set_state(&size.name().to_variant());
        self.larger.set_enabled(size.larger().is_some());
        self.smaller.set_enabled(size.smaller().is_some());
        (self.on_tile_size)(size);
    }

    /// Enables back, forward and up when they can act.
    fn update_actions(&self) {
        let location = self.location.borrow();
        let history = self.history.borrow();
        // Over the viewer, Back (Alt+Left) goes back to the grid, and the rest of the
        // library's history and places are not reachable.
        let library = self.viewer.borrow().is_none();
        self.back.set_enabled(!library || history.can_back());
        self.forward.set_enabled(library && history.can_forward());
        self.up.set_enabled(
            library && parent(location.place, location.name.is_some(), &location.path).is_some(),
        );
    }

    /// The library's actions are off while the viewer is open, so that the grid under it
    /// never changes place, size, order or search, and back on once it is popped.
    fn library_actions(&self) {
        let library = self.viewer.borrow().is_none();
        self.update_actions();
        self.refresh_view_options(false);
        self.larger
            .set_enabled(library && self.tile_size.get().larger().is_some());
        self.smaller
            .set_enabled(library && self.tile_size.get().smaller().is_some());
        self.size_action.set_enabled(library);
        self.update_new_collection();
        // A viewer covers the action bar.
        self.keep_toast_clear();
        if let Some(set) = &*self.window_actions.borrow() {
            set(library, self.selecting.get());
        }
        self.sidebar_keys();
    }

    /// Shows whether items are being selected in the grid shown: the header of selecting
    /// with how many are, in place of the content header and the search; the scope
    /// switch; and which actions are on. And whether selecting can begin.
    fn refresh_selecting(&self) {
        let page = self.grid.borrow().clone();
        let selection = page.as_ref().and_then(|page| page.selection());
        let may_select = page.as_ref().is_some_and(|page| page.may_select());
        self.select_button
            .set_visible(may_select && self.width.get() != Width::Narrow);
        self.select_items
            .set_enabled(may_select && page.as_ref().is_some_and(|page| page.has_items()));
        let Some(header) = self.selection_header.get() else {
            return;
        };
        let selecting = selection.is_some();
        let changed = self.selecting.replace(selecting) != selecting;
        // A header that goes takes the focus with it: the grid has it then.
        let lost: &gtk::Widget = if selecting {
            self.header.upcast_ref()
        } else {
            header.widget().upcast_ref()
        };
        let bar = self.action_bar.get().map(|bar| bar.widget());
        let refocus = changed
            && (self.header.root())
                .and_then(|root| gtk::prelude::RootExt::focus(&root))
                .is_some_and(|focus| {
                    focus.is_ancestor(lost)
                        || selecting && focus.is_ancestor(&self.search_bar)
                        || !selecting && bar.is_some_and(|bar| focus.is_ancestor(bar))
                });
        header.show(selection.as_ref().map(|selection| selection.count));
        self.show_action_bar(page.as_ref(), selection.as_ref());
        self.header.set_visible(!selecting);
        self.search_bar.set_visible(!selecting);
        self.refresh_details(page.as_ref());
        if !changed {
            return;
        }
        self.close_suggestions();
        self.library_actions();
        self.refresh_search_ui();
        if refocus && let Some(page) = page {
            page.focus();
        }
    }

    /// Reveals the action bar with what the place and the role offer for `selection`, or
    /// hides it with none, and keeps a toast above it.
    fn show_action_bar(&self, page: Option<&Rc<GridPage>>, selection: Option<&SelectionState>) {
        let Some(bar) = self.action_bar.get() else {
            return;
        };
        let shown = page.zip(selection).map(|(page, selection)| {
            // Everything in a collection whose kind is not read yet cannot be named: the
            // state that follows the read brings the buttons back.
            let unnamed = selection.everything && page.model().selected().is_none();
            ActionsShown {
                count: if unnamed { 0 } else { selection.count },
                offered: page.offered(selection.sensitive),
                details: selection_details::offered(true, self.abilities.get().edit, page.run())
                    .then(|| self.details_on.get()),
            }
        });
        bar.show(shown);
        self.keep_toast_clear();
    }

    /// Whether there are details of the selection in the grid shown to show.
    fn details_offered(&self) -> bool {
        self.grid.borrow().as_ref().is_some_and(|page| {
            let selecting = page.selection().is_some();
            selection_details::offered(selecting, self.abilities.get().edit, page.run())
        })
    }

    /// Has the details be there or not, as the mode, the role, the place and the setting
    /// say, and shows what the selection is. The core reads what the items have in common
    /// exactly while they are there.
    fn refresh_details(&self, page: Option<&Rc<GridPage>>) {
        let Some(pane) = self.details.get() else {
            return;
        };
        let shows = page.is_some_and(|page| {
            let selecting = page.selection().is_some();
            selection_details::shows(
                selecting,
                self.abilities.get().edit,
                page.run(),
                self.details_on.get(),
            )
        });
        if page.is_none_or(|page| page.selection().is_none()) {
            pane.end();
        }
        if !shows {
            pane.went();
        }
        if let Some(page) = page {
            page.model().summarise_selection(shows);
            if shows && let Some(selection) = page.selection() {
                pane.show(
                    selection_details::Of::new(&page.model(), selection.version),
                    &selection,
                );
            }
        }
        let gone = !shows && pane.has_focus();
        if self.details_shown.replace(shows) != shows {
            if !shows {
                pane.close_suggestions();
            }
            self.place_details();
        }
        if gone && let Some(page) = page {
            page.focus();
        }
        self.sidebar_keys();
    }

    /// Puts the details beside the grid or in the sheet over it, and the window controls
    /// in the header that is at the window's end.
    fn place_details(&self) {
        let (Some(pane), Some(split), Some(sheet)) = (
            self.details.get(),
            self.details_split.get(),
            self.details_sheet.get(),
        ) else {
            return;
        };
        let shown = self.details_shown.get();
        let narrow = self.details_narrow.get();
        let beside = shown && !narrow;
        // The sheet would take the focus from the grid, whose keys go on.
        let focus = (pane.widget().root()).and_then(|root| root.focus());
        self.details_placing.set(true);
        split.set_show_sidebar(beside);
        sheet.set_open(shown && narrow);
        self.details_placing.set(false);
        if let Some(focus) = focus.filter(|focus| !focus.is_ancestor(pane.widget())) {
            refocus(&focus);
        }
        self.header.set_show_end_title_buttons(!beside);
        if let Some(header) = self.selection_header.get() {
            header.set_show_end_title_buttons(!beside);
        }
        pane.header().set_show_end_title_buttons(beside);
        // The sheet has no header.
        pane.header().set_visible(!narrow);
        self.size_details_sheet();
        self.fit_grid();
    }

    /// The window became narrow or wide for the details: they move between the pane and
    /// the sheet, with what is typed in them.
    fn set_details_narrow(&self, narrow: bool) {
        if self.details_narrow.replace(narrow) == narrow {
            return;
        }
        let (Some(pane), Some(split), Some(sheet)) = (
            self.details.get(),
            self.details_split.get(),
            self.details_sheet.get(),
        ) else {
            return;
        };
        let focus = (pane.widget().root())
            .and_then(|root| root.focus())
            .filter(|focus| focus.is_ancestor(pane.widget()));
        pane.close_suggestions();
        self.details_placing.set(true);
        if narrow {
            split.set_sidebar(None::<&gtk::Widget>);
            sheet.set_sheet(Some(pane.widget()));
        } else {
            sheet.set_sheet(None::<&gtk::Widget>);
            split.set_sidebar(Some(pane.widget()));
        }
        self.details_placing.set(false);
        self.place_details();
        if let Some(focus) = focus {
            // Once the widget has its new place.
            glib::idle_add_local_once(move || refocus(&focus));
        }
    }

    /// Limits the sheet to its share of the content's height.
    fn size_details_sheet(&self) {
        if let (Some(pane), Some(ruler)) = (self.details.get(), self.details_ruler.get()) {
            pane.set_max_height(
                self.details_narrow
                    .get()
                    .then(|| (f64::from(ruler.height()) * DETAILS_SHARE) as i32),
            );
        }
    }

    /// Makes room for the sheet under the grid, which a bottom sheet lies over, so that
    /// its last rows scroll clear of it.
    fn fit_grid(&self) {
        let Some(sheet) = self.details_sheet.get() else {
            return;
        };
        let under = self.details_narrow.get() && self.details_shown.get();
        self.stack
            .set_margin_bottom(if under { sheet.sheet_height() } else { 0 });
    }

    /// Keeps whether the details are shown while items are being selected.
    fn set_details_on(&self, on: bool) {
        if self.details_on.replace(on) != on {
            (self.on_details)(on);
        }
        self.refresh_selecting();
    }

    /// Has F9 and Ctrl+T be on as they have something to do: F9 for the details while
    /// those can show, and else for the sidebar while it is over the content.
    fn sidebar_keys(&self) {
        let library = self.viewer.borrow().is_none();
        let collapsed = (self.sidebar_key.get()).is_some_and(|(_, split)| split.is_collapsed());
        let (f9, tags) = selection_details::keys(library, self.details_offered(), collapsed);
        if let Some((toggle, _)) = self.sidebar_key.get() {
            toggle.set_enabled(f9);
        }
        self.tags_key.set_enabled(tags);
    }

    /// Edits the tags of what is selected in the grid shown.
    fn edit_selection(&self, edit: TagEdit) {
        let edits = self.selection_edits.borrow().clone();
        let page = self.grid.borrow().clone();
        if let (Some(edits), Some(page)) = (edits, page) {
            edits.edit(edit, page.model());
        }
    }

    /// Makes the details of the selection, which need the core to suggest tags.
    fn make_details(self: &Rc<Self>, editor: Arc<QueryEditor>) {
        let events = PaneEvents {
            add: Box::new({
                let content = Rc::downgrade(self);
                move |tag, name, suggested| {
                    if let Some(content) = content.upgrade() {
                        content.edit_selection(TagEdit::Add {
                            tag,
                            name,
                            suggested,
                        });
                    }
                }
            }),
            remove: Box::new({
                let content = Rc::downgrade(self);
                move |id, name| {
                    if let Some(content) = content.upgrade() {
                        content.edit_selection(TagEdit::Remove { id, name });
                    }
                }
            }),
            named: Box::new({
                let content = Rc::downgrade(self);
                move || {
                    content.upgrade().is_some_and(|content| {
                        let page = content.grid.borrow().clone();
                        page.is_some_and(|page| page.model().selected().is_some())
                    })
                }
            }),
            unknown: Box::new({
                let content = Rc::downgrade(self);
                move |name| {
                    if let Some(content) = content.upgrade() {
                        let edits = content.selection_edits.borrow().clone();
                        if let Some(edits) = edits {
                            edits.say_unknown(&name);
                        }
                    }
                }
            }),
            retry: Box::new({
                let content = Rc::downgrade(self);
                move || {
                    if let Some(content) = content.upgrade() {
                        let page = content.grid.borrow().clone();
                        if let Some(page) = page {
                            page.model().retry_summary();
                        }
                    }
                }
            }),
            go_to: Box::new({
                let content = Rc::downgrade(self);
                move |place, name, path| {
                    if let Some(content) = content.upgrade() {
                        content.go_to(Location::new(place, Some(name), path));
                    }
                }
            }),
        };
        let pane = SelectionDetails::new(events, editor, self.abilities.get().make_tags);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let content = Rc::downgrade(self);
            move |_, key, _, _| Content::escape(&content, key)
        });
        pane.widget().add_controller(keys);
        let pane = self.details.get_or_init(|| pane);
        if self.details_narrow.get() {
            if let Some(sheet) = self.details_sheet.get() {
                sheet.set_sheet(Some(pane.widget()));
            }
        } else if let Some(split) = self.details_split.get() {
            split.set_sidebar(Some(pane.widget()));
        }
        self.place_details();
    }

    /// Escape leaves the mode, wherever nothing nearer took it.
    fn escape(content: &std::rc::Weak<Content>, key: gtk::gdk::Key) -> glib::Propagation {
        match content.upgrade() {
            Some(content) if key == gtk::gdk::Key::Escape && content.selecting.get() => {
                let typed = content.details.get().and_then(|pane| pane.typed_entry());
                match selection_details::escape_step(typed.is_some()) {
                    EscapeStep::EmptyTagText => {
                        if let Some(entry) = typed {
                            entry.empty_text();
                        }
                    }
                    _ => content.stop_selecting(),
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    }

    /// Keeps a toast above the action bar while the bar is on the screen: revealed, and
    /// with no viewer over it.
    fn keep_toast_clear(&self) {
        let (Some(bar), Some(toasts)) = (self.action_bar.get(), self.toasts.get()) else {
            return;
        };
        if bar.widget().is_revealed() && self.viewer.borrow().is_none() {
            toasts.overlay().add_css_class(OVER_ACTION_BAR);
        } else {
            toasts.overlay().remove_css_class(OVER_ACTION_BAR);
        }
    }

    /// Stops selecting, asked by Cancel or Escape: the keyboard is in the grid after it.
    fn stop_selecting(&self) {
        let page = self.grid.borrow().clone();
        if let Some(page) = page {
            page.end_selecting();
            page.focus();
        }
        self.refresh_selecting();
    }

    /// Turns New Collection on while the role can make a collection and the viewer is not
    /// open: the grid under the viewer does not change place.
    fn update_new_collection(&self) {
        let on = self.can_make.get() && self.viewer.borrow().is_none();
        self.new_collection.set_enabled(on);
        self.new_collection_top.set_enabled(on);
    }

    /// How wide the window is: moves the search entry and its switch to where that width
    /// has them, and tells the grids.
    fn set_width(&self, width: Width) {
        if self.width.replace(width) == width {
            return;
        }
        if let Some(progress) = &*self.progress.borrow() {
            progress.set_width(width);
        }
        if let Some(header) = self.selection_header.get() {
            header.set_width(width);
        }
        if let Some(bar) = self.action_bar.get() {
            bar.set_width(width);
        }
        let focused = self.entry_focused();
        let position = self.entry.position();
        // Before the entry moves: the popover was measured where it was.
        self.close_suggestions();
        self.syncing.set(true);
        self.arrange();
        // Under 500 sp a search or the keyboard in the entry has the bar open.
        let open = width == Width::Narrow
            && searchable(self.location.borrow().place)
            && (focused || self.search_shown() || self.has_waiting());
        self.search_bar.set_search_mode(open);
        self.syncing.set(false);
        self.entry.set_position(position);
        if focused {
            self.focus_entry();
        }
        if let Some(grid) = &*self.grid.borrow() {
            grid.set_width(width);
        }
        if let Some(grid) = &*self.waiting.borrow() {
            grid.set_width(width);
        }
        self.place_scope();
        self.refresh_search_ui();
        self.refresh_selecting();
    }

    /// Puts the entry and the switch where the width has them: over 700 sp both in the
    /// header; from 500 to 700 sp the entry in the header and the switch in the row above
    /// the grid; under 500 sp both in the search bar.
    fn arrange(&self) {
        let entry: &gtk::Widget = self.entry.upcast_ref();
        let scope: &gtk::Widget = self.scope.upcast_ref();
        detach(entry);
        detach(scope);
        // Here, not a setter of the breakpoint: that would take the entry out of the header
        // before the width is known to have changed, so before it can be seen to have the
        // focus, which GTK then gives to a button of the header.
        let narrow = self.width.get() == Width::Narrow;
        self.header.set_title_widget(Some(if narrow {
            self.title.upcast_ref::<gtk::Widget>()
        } else {
            self.search_box.upcast_ref()
        }));
        self.entry.set_hexpand(true);
        self.entry.set_width_chars(10);
        // Over 700 sp the entry is centred, as wide as its natural width of about 440 sp;
        // below, it takes the room there is.
        let wide = self.width.get() == Width::Wide;
        self.entry
            .set_max_width_chars(if wide { ENTRY_CHARS } else { -1 });
        self.search_box.set_halign(if wide {
            gtk::Align::Center
        } else {
            gtk::Align::Fill
        });
        match self.width.get() {
            Width::Wide => {
                self.search_box.prepend(entry);
                self.scope_reveal.set_child(Some(scope));
            }
            Width::Medium => {
                self.search_box.prepend(entry);
                // In the row above the grid, once there is a grid.
                self.search_box.append(scope);
            }
            Width::Narrow => {
                self.bar_box.append(entry);
                self.bar_box.append(scope);
            }
        }
    }

    /// Between 500 and 700 sp the switch is at the start of the shown grid's row.
    fn place_scope(&self) {
        if self.width.get() == Width::Medium
            && let Some(grid) = &*self.grid.borrow()
        {
            grid.set_row_start(Some(self.scope.upcast_ref()));
        }
    }

    /// The core's state of the grid shown, none with no grid.
    fn shown_state(&self) -> Option<GridState> {
        self.grid.borrow().as_ref().map(|page| page.model().state())
    }

    /// The collections an add joins: the regular collection shown, its grid or a search
    /// scoped to it.
    fn add_collections(&self) -> Vec<i64> {
        let Some(state) = self.shown_state() else {
            return Vec::new();
        };
        let everywhere = state
            .search
            .as_ref()
            .is_some_and(|search| search.everywhere);
        adding::joined_collections(&state.place, state.collection_kind, everywhere)
    }

    /// Where a collection made now goes: inside the regular collection shown, else at the
    /// top level.
    fn new_collection_at(&self, top: bool) -> Where {
        let Some(state) = self.shown_state().filter(|_| !top) else {
            return Where::Top;
        };
        let everywhere = state
            .search
            .as_ref()
            .is_some_and(|search| search.everywhere);
        new_collection::where_from(
            &state.place,
            &state.path,
            state.name.as_deref(),
            state.collection_kind,
            everywhere,
        )
    }

    /// Opens New Collection over `window`, unless another dialog is open.
    fn open_new_collection(self: &Rc<Self>, window: &adw::ApplicationWindow, top: bool) {
        if window.visible_dialog().is_some() {
            return;
        }
        let Some(model) = self.maker.borrow().as_ref().map(|(core, _)| core.shell()) else {
            return;
        };
        let content = Rc::downgrade(self);
        new_collection_dialog::present(
            window,
            model,
            self.new_collection_at(top),
            Box::new(move |made, at| {
                if let Some(content) = content.upgrade() {
                    content.collection_made(made, at);
                }
            }),
        );
    }

    /// Shows the collection just made: one at the top level in the sidebar, selected; one
    /// inside another as a folder tile of the place shown would be opened, so that the
    /// sidebar keeps the top-level row selected.
    fn collection_made(self: &Rc<Self>, made: shell::ShellCollection, at: Where) {
        match at {
            Where::Top => {
                if let Some(sidebar) = self.sidebar.borrow().clone() {
                    sidebar.choose(Place::Collection {
                        id: made.id,
                        name: made.name,
                    });
                }
            }
            Where::Inside { .. } => self.open_child(&GridChild {
                id: made.id,
                name: made.name,
                kind: ChildKind::Regular,
                item_count: None,
            }),
        }
    }

    /// The regular collection an add joins, with its names from the top, for Add With
    /// Options to start with.
    fn shown_collection(&self) -> Option<(i64, Vec<String>)> {
        let state = self.shown_state()?;
        let path: Vec<String> = state.path.iter().map(|step| step.name.clone()).collect();
        adding::shown_collection_of(&self.add_collections(), &path, state.name.as_deref())
    }

    /// The state the search's widgets follow: that of the grid of a search just begun,
    /// else of the one shown.
    fn front_state(&self) -> Option<GridState> {
        if let Some(page) = &*self.waiting.borrow() {
            return Some(page.model().state());
        }
        self.shown_state()
    }

    fn has_waiting(&self) -> bool {
        self.waiting.borrow().is_some()
    }

    /// Whether the grid shown has a search set.
    fn search_shown(&self) -> bool {
        self.shown_state()
            .is_some_and(|state| state.search.is_some())
    }

    fn entry_focused(&self) -> bool {
        self.entry
            .root()
            .and_then(|root| gtk::prelude::RootExt::focus(&root))
            .is_some_and(|focus| {
                &focus == self.entry.upcast_ref::<gtk::Widget>() || focus.is_ancestor(&self.entry)
            })
    }

    /// Puts the keyboard's cursor in the entry, keeping what it holds unselected; in an
    /// idle once if it cannot yet (a search bar still opening).
    fn focus_entry(&self) {
        if !self.entry.grab_focus_without_selecting() {
            let entry = self.entry.clone();
            glib::idle_add_local_once(move || {
                entry.grab_focus_without_selecting();
            });
        }
    }

    fn close_suggestions(&self) {
        if let Some(suggestions) = self.suggestions.get() {
            suggestions.close();
        }
    }

    /// Writes a completion into the entry as one change of its text: with `syncing` set
    /// around the edit the text between starts nothing, an empty one included.
    fn complete(self: &Rc<Self>, completion: Completion) {
        self.syncing.set(true);
        self.entry.delete_text(completion.start, completion.end);
        let mut at = completion.start;
        self.entry.insert_text(&completion.insert, &mut at);
        self.entry.set_position(completion.cursor);
        self.syncing.set(false);
        self.text_changed();
    }

    fn cancel_delay(&self) {
        if let Some(timer) = self.delay.borrow_mut().take() {
            timer.remove();
        }
    }

    /// Sets the text on the shown grid `DELAY` after the last key.
    fn arm_delay(self: &Rc<Self>) {
        self.cancel_delay();
        let content = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(search::DELAY, move || {
            if let Some(content) = content.upgrade() {
                content.delay.borrow_mut().take();
                content.set_shown_search();
            }
        });
        *self.delay.borrow_mut() = Some(timer);
    }

    fn scope_everywhere(&self) -> bool {
        self.scope.active_name().as_deref() == Some(EVERYWHERE)
    }

    /// Sets the entry's text and the switch on the grid shown. A grid that cannot take
    /// it is logged.
    fn set_shown_search(&self) {
        let Some(page) = self.grid.borrow().clone() else {
            return;
        };
        let search = GridSearch {
            text: self.entry.text().to_string(),
            everywhere: self.scope_everywhere(),
        };
        if let Err(error) = page.model().set_search(Some(search)) {
            eprintln!("hoard-gnome: could not set the search: {error}");
        }
        self.refresh_search_ui();
    }

    /// Takes a change of the entry's text.
    fn text_changed(self: &Rc<Self>) {
        let text = self.entry.text().to_string();
        // The clear icon keeps its room while the entry is empty, only hidden, so that
        // the entry's width does not change with the first character.
        let empty = text.is_empty();
        if empty {
            self.entry.add_css_class("empty");
        } else {
            self.entry.remove_css_class("empty");
        }
        self.entry
            .set_icon_activatable(gtk::EntryIconPosition::Secondary, !empty);
        self.entry.set_icon_tooltip_text(
            gtk::EntryIconPosition::Secondary,
            (!empty).then(strings::search_clear),
        );
        if self.syncing.get() {
            // Back, forward and ending a search write the entry.
            self.close_suggestions();
            return;
        }
        match self.suggestions.get() {
            Some(suggestions) if !empty => suggestions.text_changed(),
            _ => self.close_suggestions(),
        }
        // The mark is of the text as it was.
        self.entry.set_attributes(&pango::AttrList::new());
        let waiting = self.waiting.borrow().clone();
        if let Some(page) = waiting {
            if text.is_empty() {
                self.waiting.borrow_mut().take();
            } else {
                let search = GridSearch {
                    text,
                    everywhere: self.pending_everywhere.get(),
                };
                if let Err(error) = page.model().set_search(Some(search)) {
                    eprintln!("hoard-gnome: could not set the search: {error}");
                    self.waiting.borrow_mut().take();
                }
            }
            self.refresh_search_ui();
            return;
        }
        match search::text_change(self.search_shown(), &text) {
            TextChange::Start => self.start_search(text),
            TextChange::Update => self.arm_delay(),
            TextChange::End => self.end_search(false),
            TextChange::Nothing => {}
        }
    }

    /// Begins a search of the place shown: a grid of its own, kept waiting while the
    /// place's page stays on screen, until it answers.
    fn start_search(self: &Rc<Self>, text: String) {
        let Some((core, _)) = self.maker.borrow().clone() else {
            return;
        };
        let place = self.location.borrow().place;
        let model = match core.grid(place, utc_offset_minutes(), TextUnits::Chars) {
            Ok(model) => model,
            Err(error) => {
                eprintln!("hoard-gnome: no grid of {place:?}: {error}");
                return;
            }
        };
        let search = GridSearch {
            text,
            everywhere: self.pending_everywhere.get(),
        };
        if let Err(error) = model.set_search(Some(search)) {
            eprintln!("hoard-gnome: could not set the search: {error}");
            return;
        }
        let width = (self.grid.borrow().as_ref()).map_or_else(Widths::default, |page| page.width());
        let Some(page) = self.make_page(model, None, width) else {
            return;
        };
        *self.waiting.borrow_mut() = Some(page);
        self.refresh_search_ui();
    }

    /// Takes a state of the grid of a search just begun: once it has answered, it is the
    /// grid shown, and the place left is a visit to come back to.
    fn waiting_changed(self: &Rc<Self>, state: &GridState) {
        // Until the search itself has answered, the place's page stays: what the waiting
        // grid holds meanwhile is the place's own.
        let results_shown = state
            .search
            .as_ref()
            .is_some_and(|search| search.results_shown);
        if !results_shown && !matches!(state.status, GridStatus::Failed { .. }) {
            self.refresh_search_ui();
            return;
        }
        let Some(page) = self.waiting.borrow_mut().take() else {
            return;
        };
        let focused = self
            .grid
            .borrow()
            .as_ref()
            .is_some_and(|old| old.holds_focus());
        self.restored.set(false);
        if let Some(visit) = self.leaving() {
            self.history.borrow_mut().visit(visit);
        }
        self.drop_page();
        self.grid_bin.set_child(Some(page.widget()));
        *self.grid.borrow_mut() = Some(page);
        self.update_actions();
        self.refresh_view_options(false);
        self.draw();
        self.place_scope();
        self.sync_search();
        self.refresh_selecting();
        if focused && let Some(grid) = &*self.grid.borrow() {
            grid.focus();
        }
    }

    /// Has the entry and the switch say what the grid shown has set, writing none of it
    /// as the person's.
    fn sync_search(&self) {
        let state = self.shown_state();
        let (text, everywhere) = state
            .as_ref()
            .and_then(|state| state.search.as_ref())
            .map_or((String::new(), false), |view| {
                (view.text.clone(), view.everywhere)
            });
        self.syncing.set(true);
        if self.entry.text() != text.as_str() {
            self.entry.set_text(&text);
        }
        self.pending_everywhere.set(false);
        self.scope
            .set_active_name(Some(if everywhere { EVERYWHERE } else { PLACE }));
        self.syncing.set(false);
        self.refresh_search_ui();
    }

    /// Brings what the search's widgets show up to date: whether the entry takes text, the
    /// switch and its place's name, and the underline.
    fn refresh_search_ui(&self) {
        let takes_text = self.shown_state().is_some_and(|state| state.searchable);
        self.entry.set_sensitive(takes_text);
        let has_search = searchable(self.location.borrow().place);
        self.entry.set_visible(has_search);
        self.search_slot.set_visible(has_search);
        self.place_title.set_visible(!has_search);
        self.place_title
            .set_title(&Self::title_of(&self.location.borrow()));
        let front = self.front_state();
        // A search waiting dims the place's page, and a mistake of it shows in its row.
        if let Some(grid) = &*self.grid.borrow() {
            let waiting = self
                .waiting
                .borrow()
                .as_ref()
                .map(|page| page.model().state());
            let (dim, line) = match waiting {
                Some(state) => {
                    let dim = state
                        .search
                        .as_ref()
                        .is_some_and(|view| view.check.state != QueryState::Good);
                    let line = match search::result_line(&state, self.width.get()) {
                        line @ search::ResultLine::Mistake { .. } => Some(line),
                        _ => None,
                    };
                    (dim, line)
                }
                None => (false, None),
            };
            grid.set_waiting(dim, line);
        }
        let visible =
            has_search && !self.selecting.get() && front.as_ref().is_some_and(search::scope_shown);
        // Over 700 sp the switch fades in at the header's start, and the entry stays where
        // it is (owner, 2026-12-12).
        if self.width.get() == Width::Wide {
            self.scope.set_visible(has_search);
            self.scope_reveal.set_reveal_child(visible);
        } else {
            self.scope.set_visible(visible);
            self.scope_reveal.set_reveal_child(false);
        }
        if let Some(grid) = &*self.grid.borrow() {
            grid.refresh_row();
        }
        self.scope_label
            .set_label(&Self::title_of(&self.location.borrow()));
        let view = front.as_ref().and_then(|state| state.search.as_ref());
        if visible && let Some(view) = view {
            self.syncing.set(true);
            self.scope
                .set_active_name(Some(if view.everywhere { EVERYWHERE } else { PLACE }));
            self.syncing.set(false);
        }
        let marks = view.and_then(|view| {
            if self.entry.text() != view.text.as_str() {
                return None;
            }
            let mistake = search::shown_mistake(&view.check)?;
            let (start, end) = search::underline_range(&view.text, mistake.span)?;
            let mut underline = pango::AttrInt::new_underline(pango::Underline::Error);
            underline.set_start_index(start);
            underline.set_end_index(end);
            let list = pango::AttrList::new();
            list.insert(underline);
            Some(list)
        });
        self.entry.set_attributes(&marks.unwrap_or_default());
    }

    /// Takes the switch moved: the grid shown, or the one waiting, searches the same text
    /// in the other scope; with no search the scope is kept for the next one.
    fn scope_changed(&self) {
        if self.syncing.get() {
            return;
        }
        let everywhere = self.scope_everywhere();
        self.pending_everywhere.set(everywhere);
        let search = GridSearch {
            text: self.entry.text().to_string(),
            everywhere,
        };
        let page = match &*self.waiting.borrow() {
            Some(waiting) => Some(waiting.clone()),
            None if self.search_shown() => {
                self.cancel_delay();
                self.grid.borrow().clone()
            }
            None => None,
        };
        if let Some(page) = page {
            if let Err(error) = page.model().set_search(Some(search)) {
                eprintln!("hoard-gnome: could not set the search: {error}");
            }
            self.refresh_search_ui();
        }
    }

    /// Ctrl+F and Shift+Ctrl+F, and a key typed in the grid: the cursor goes to the entry,
    /// opening the search bar under 500 sp. `everywhere` sets the scope when given;
    /// `select` selects the text a search shown has.
    fn open_search(&self, everywhere: Option<bool>, select: bool) {
        if !self.entry.is_sensitive() || !searchable(self.location.borrow().place) {
            return;
        }
        if self.width.get() == Width::Narrow {
            self.search_bar.set_search_mode(true);
        }
        self.focus_entry();
        if select {
            self.entry.select_region(0, -1);
        }
        let Some(everywhere) = everywhere else {
            return;
        };
        if self.search_shown() || self.has_waiting() {
            if self.scope.is_visible() {
                self.scope
                    .set_active_name(Some(if everywhere { EVERYWHERE } else { PLACE }));
            }
        } else {
            self.pending_everywhere.set(everywhere);
        }
    }

    /// A printable key typed in the grid: it is entered at the end of the entry.
    fn typed(&self, typed: char) {
        if !self.entry.is_sensitive() || !searchable(self.location.borrow().place) {
            return;
        }
        self.open_search(None, false);
        let mut at = self.entry.text().chars().count() as i32;
        self.entry.insert_text(&typed.to_string(), &mut at);
        self.entry.set_position(-1);
    }

    /// Ends the search: the place as it was, the search left in forward. The grid takes
    /// the keyboard's focus, and the search bar closes, or the cursor stays in the entry.
    fn end_search(self: &Rc<Self>, focus_grid: bool) {
        self.cancel_delay();
        self.waiting.borrow_mut().take();
        if self.search_shown() {
            self.back();
        }
        self.syncing.set(true);
        if !self.entry.text().is_empty() && focus_grid {
            self.entry.set_text("");
        }
        if focus_grid {
            self.search_bar.set_search_mode(false);
        }
        self.syncing.set(false);
        self.sync_search();
        if focus_grid {
            if let Some(grid) = &*self.grid.borrow() {
                grid.focus();
            }
        } else {
            self.focus_entry();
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
    add_button: adw::SplitButton,
    sidebar: Rc<Sidebar>,
    toasts: Rc<Toasts>,
    content: Rc<Content>,
    progress: Rc<Progress>,
}

impl Window {
    /// Builds the window. `try_again` is called by Try Again and both Start Agains,
    /// `copy_details` by Copy Details, `on_close` when the window is asked to close, by
    /// its close button or Ctrl+W; the window stays until `on_close` hides it.
    #[allow(
        clippy::too_many_arguments,
        reason = "each is one thing the caller has at hand, and a record of them would only be built to be taken apart"
    )]
    pub fn new(
        application: &adw::Application,
        size: WindowSize,
        menu: &gio::MenuModel,
        try_again: impl Fn() + Clone + 'static,
        copy_details: impl Fn() + Clone + 'static,
        on_close: impl Fn() + 'static,
        tile_size: TileSize,
        on_tile_size: impl Fn(TileSize) + 'static,
        viewer_details: bool,
        on_viewer_details: impl Fn(bool) + 'static,
        selection_details: bool,
        on_selection_details: impl Fn(bool) + 'static,
        viewer_repeat: bool,
        on_viewer_repeat: impl Fn(bool) + 'static,
        scroll_wheel: Rc<Cell<ScrollWheel>>,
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
        let entry = gtk::Entry::builder()
            .placeholder_text(strings::search())
            .primary_icon_name("system-search-symbolic")
            .secondary_icon_name("edit-clear-symbolic")
            .secondary_icon_activatable(false)
            .css_classes(["hoard-search-entry", "empty"])
            .valign(gtk::Align::Center)
            .sensitive(false)
            .build();
        let scope_label = gtk::Label::builder()
            .ellipsize(pango::EllipsizeMode::End)
            .max_width_chars(16)
            .build();
        let scope = adw::ToggleGroup::builder()
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .visible(false)
            .build();
        scope.add(
            adw::Toggle::builder()
                .name(PLACE)
                .child(&scope_label)
                .build(),
        );
        scope.add(
            adw::Toggle::builder()
                .name(EVERYWHERE)
                .label(strings::search_scope_everywhere())
                .build(),
        );
        scope.set_active_name(Some(PLACE));
        let search_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .hexpand(true)
            .halign(gtk::Align::Fill)
            .build();
        // Over 700 sp the switch fades in at the header's start, outside the title, so that
        // the entry stays centred on the header (owner, 2026-12-12).
        let scope_reveal = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::Crossfade)
            .transition_duration(200)
            .valign(gtk::Align::Center)
            .build();
        let bar_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .build();
        // The bar is not connected to the entry, which would have it take Escape: the
        // app ends a search itself.
        let search_bar = gtk::SearchBar::builder().child(&bar_box).build();
        let search_button = gtk::ToggleButton::builder()
            .icon_name("system-search-symbolic")
            .tooltip_text(strings::search())
            .visible(false)
            .build();
        search_button
            .bind_property("active", &search_bar, "search-mode-enabled")
            .bidirectional()
            .sync_create()
            .build();
        let sidebar_button = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text(strings::show_sidebar())
            .visible(false)
            .build();
        let content_header = adw::HeaderBar::builder().title_widget(&search_box).build();
        content_header.pack_start(&sidebar_button);
        let add_menu = gio::Menu::new();
        add_menu.append(Some(strings::add_files_item()), Some("win.add-files"));
        add_menu.append(Some(strings::add_folder_item()), Some("win.add-folder"));
        add_menu.append(
            Some(strings::add_with_options_item()),
            Some("win.add-with-options"),
        );
        // Under a separator, hidden for a role that cannot make a collection.
        let new_collection_item = gio::MenuItem::new(
            Some(strings::new_collection_item()),
            Some("win.new-collection"),
        );
        new_collection_item
            .set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        let new_collection_section = gio::Menu::new();
        new_collection_section.append_item(&new_collection_item);
        add_menu.append_section(None, &new_collection_section);
        // Shown once the user's role can add.
        let add_button = adw::SplitButton::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text(strings::add_files())
            .dropdown_tooltip(strings::more_ways_to_add())
            .action_name("win.add-files")
            .menu_model(&add_menu)
            .visible(false)
            .build();
        content_header.pack_start(&add_button);
        // The switch at the start balances View Options at the end.
        content_header.pack_start(&scope_reveal);
        let view_options = Rc::new(ViewOptions::new());
        content_header.pack_end(view_options.button());
        let select_button = gtk::Button::builder()
            .icon_name("selection-mode-symbolic")
            .tooltip_text(strings::select_items())
            .action_name("win.select-items")
            .visible(false)
            .build();
        content_header.pack_end(&select_button);
        let search_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        search_slot.append(&search_button);
        content_header.pack_end(&search_slot);
        let place_title = adw::WindowTitle::new("", "");
        place_title.set_hexpand(true);
        place_title.set_visible(false);
        search_box.append(&place_title);
        let content_view = adw::ToolbarView::new();
        content_view.add_top_bar(&content_header);
        content_view.add_top_bar(&search_bar);
        content_view.add_top_bar(&banner);
        // The sheet of a selection's details lies over what is under the top bars, above
        // the action bar.
        // The grid's margin under the sheet must not count towards the window's least
        // height: a window made shorter at once would be sized by the old sheet, and the
        // sheet by that size. A scrolled window asks for none of its child's height.
        let fitted = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .child(&stack)
            .build();
        let details_sheet = adw::BottomSheet::builder()
            .modal(false)
            .show_drag_handle(true)
            .content(&fitted)
            .build();
        let details_ruler = gtk::DrawingArea::builder()
            .can_target(false)
            .can_focus(false)
            .build();
        let under = gtk::Overlay::new();
        under.set_child(Some(&details_sheet));
        under.add_overlay(&details_ruler);
        content_view.set_content(Some(&under));

        let content = Rc::new(Content {
            stack,
            grid_bin,
            banner,
            title,
            could_not_start,
            library: RefCell::new(LibraryState::Starting { shown: false }),
            was_ready: Cell::new(false),
            location: RefCell::new(Content::row_location(&Place::All)),
            history: RefCell::new(History::default()),
            maker: RefCell::new(None),
            editing: RefCell::new(None),
            shows_sensitive: Cell::default(),
            abilities: Cell::new(Abilities {
                add: false,
                make_collection: false,
                see_trash: false,
                administer: false,
                edit: false,
                make_tags: false,
                triage: false,
                delete_for_good: false,
                manage_tags: false,
                arrange_collections: false,
            }),
            emptying: Cell::new(TrashEmptying::No),
            actions: RefCell::new(None),
            states: RefCell::new(None),
            on_the_way: RefCell::default(),
            selections_on_the_way: RefCell::default(),
            selection_actions: RefCell::new(None),
            action_bar: OnceCell::new(),
            details: OnceCell::new(),
            selection_edits: RefCell::new(None),
            details_split: OnceCell::new(),
            details_sheet: OnceCell::new(),
            details_ruler: OnceCell::new(),
            details_narrow: Cell::new(false),
            details_on: Cell::new(selection_details),
            on_details: Box::new(on_selection_details),
            details_shown: Cell::new(false),
            details_placing: Cell::new(false),
            sidebar_key: OnceCell::new(),
            tags_key: gio::SimpleAction::new("selection-tags", None),
            toasts: OnceCell::new(),
            repeats: Rc::default(),
            grid: RefCell::new(None),
            navigation: adw::NavigationView::new(),
            viewer: RefCell::new(None),
            opened_by_id: RefCell::new(None),
            window_actions: RefCell::new(None),
            adding: RefCell::new(None),
            progress: RefCell::new(None),
            can_add: Cell::new(None),
            new_collection: gio::SimpleAction::new("new-collection", None),
            new_collection_top: gio::SimpleAction::new("new-collection-top", None),
            can_make: Cell::new(false),
            width: Cell::new(Width::Wide),
            restored: Cell::new(false),
            sidebar: RefCell::new(None),
            back: gio::SimpleAction::new("go-back", None),
            forward: gio::SimpleAction::new("go-forward", None),
            up: gio::SimpleAction::new("go-up", None),
            tile_size: Cell::new(tile_size),
            on_tile_size: Box::new(on_tile_size),
            viewer_details: Cell::new(viewer_details),
            on_viewer_details: Box::new(on_viewer_details),
            viewer_repeat: Cell::new(viewer_repeat),
            on_viewer_repeat: Box::new(on_viewer_repeat),
            scroll_wheel,
            view_options: view_options.clone(),
            place_title,
            search_slot,
            entry: entry.clone(),
            suggestions: OnceCell::new(),
            scope: scope.clone(),
            scope_label,
            header: content_header.clone(),
            selection_header: OnceCell::new(),
            selecting: Cell::new(false),
            select_button,
            select_items: gio::SimpleAction::new("select-items", None),
            search_box,
            scope_reveal,
            search_bar: search_bar.clone(),
            bar_box,
            syncing: Cell::new(false),
            pending_everywhere: Cell::new(false),
            delay: RefCell::new(None),
            waiting: RefCell::new(None),
            sort: gio::SimpleAction::new_stateful(
                "sort",
                Some(glib::VariantTy::STRING),
                &"".to_variant(),
            ),
            sort_direction: gio::SimpleAction::new_stateful(
                "sort-direction",
                Some(glib::VariantTy::STRING),
                &"".to_variant(),
            ),
            shuffle_again: gio::SimpleAction::new("shuffle-again", None),
            size_action: gio::SimpleAction::new_stateful(
                "tile-size",
                Some(glib::VariantTy::STRING),
                &tile_size.name().to_variant(),
            ),
            larger: gio::SimpleAction::new("tile-larger", None),
            smaller: gio::SimpleAction::new("tile-smaller", None),
        });
        let suggestions = SearchSuggestions::new(&entry, {
            let content = Rc::downgrade(&content);
            move |completion| {
                if let Some(content) = content.upgrade() {
                    content.complete(completion);
                }
            }
        });
        content.suggestions.get_or_init(|| suggestions);
        content.arrange();
        content.update_actions();
        content.larger.set_enabled(tile_size.larger().is_some());
        content.smaller.set_enabled(tile_size.smaller().is_some());
        view_options.set_size(tile_size);
        content.refresh_view_options(false);

        // The details of a selection, beside the content where the window is wide enough.
        let details_split = adw::OverlaySplitView::builder()
            .sidebar_position(gtk::PackType::End)
            .collapsed(false)
            .show_sidebar(false)
            .min_sidebar_width(320.0)
            .max_sidebar_width(320.0)
            .enable_show_gesture(false)
            .enable_hide_gesture(false)
            .content(&content_view)
            .build();
        let split = adw::OverlaySplitView::builder()
            .content(&details_split)
            .build();
        let stack_of_content: &gtk::Widget = content.stack.upcast_ref();
        // The header of selecting, in the content header's place while items are being
        // selected.
        let selection_header = SelectionHeader::new(
            &split,
            {
                let content = Rc::downgrade(&content);
                move || {
                    if let Some(content) = content.upgrade() {
                        let page = content.grid.borrow().clone();
                        if let Some(page) = page {
                            page.select_all();
                        }
                    }
                }
            },
            {
                let content = Rc::downgrade(&content);
                move || {
                    if let Some(content) = content.upgrade() {
                        content.stop_selecting();
                    }
                }
            },
        );
        content_view.add_top_bar(selection_header.widget());
        content.selection_header.get_or_init(|| selection_header);
        let action_bar = ActionBar::new(
            {
                let content = Rc::downgrade(&content);
                move |asked| {
                    if let Some(content) = content.upgrade() {
                        content.act_on_selection(asked);
                    }
                }
            },
            {
                let content = Rc::downgrade(&content);
                move || {
                    if let Some(content) = content.upgrade() {
                        content.set_details_on(!content.details_on.get());
                    }
                }
            },
        );
        content_view.add_bottom_bar(action_bar.widget());
        content.action_bar.get_or_init(|| action_bar);
        // Escape, where nothing in the content took it for itself: an open menu, say. Under
        // the sheet too, which would close itself of it.
        for under_escape in [content_view.upcast_ref::<gtk::Widget>(), stack_of_content] {
            let escape = gtk::EventControllerKey::new();
            escape.connect_key_pressed({
                let content = Rc::downgrade(&content);
                move |_, key, _, _| Content::escape(&content, key)
            });
            under_escape.add_controller(escape);
        }
        // The sheet dragged down, or the window's size changed under it.
        details_sheet.connect_open_notify({
            let content = Rc::downgrade(&content);
            move |sheet| {
                if let Some(content) = content.upgrade()
                    && !content.details_placing.get()
                    && content.details_narrow.get()
                    && content.details_shown.get()
                    && !sheet.is_open()
                {
                    content.set_details_on(false);
                }
            }
        });
        details_sheet.connect_sheet_height_notify({
            let content = Rc::downgrade(&content);
            move |_| {
                if let Some(content) = content.upgrade() {
                    content.fit_grid();
                }
            }
        });
        details_ruler.connect_resize({
            let content = Rc::downgrade(&content);
            move |_, _, _| {
                if let Some(content) = content.upgrade() {
                    content.size_details_sheet();
                }
            }
        });
        content.details_split.get_or_init(|| details_split);
        content.details_sheet.get_or_init(|| details_sheet);
        content.details_ruler.get_or_init(|| details_ruler);
        let sidebar = Sidebar::new(menu, {
            let (content, split) = (Rc::downgrade(&content), split.clone());
            move |place, chosen| {
                if let Some(content) = content.upgrade() {
                    if chosen {
                        content.choose(place);
                    } else {
                        content.row_changed(place);
                    }
                }
                // Only a person's choice puts the overlaid sidebar away.
                if chosen && split.is_collapsed() {
                    split.set_show_sidebar(false);
                }
            }
        });
        *content.sidebar.borrow_mut() = Some(sidebar.clone());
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
        let navigation = content.navigation.clone();
        navigation.add(&page);
        navigation.connect_popped({
            let content = Rc::downgrade(&content);
            move |_, page| {
                if let Some(content) = content.upgrade()
                    && page.tag().as_deref() == Some("viewer")
                {
                    content.viewer_closed();
                }
            }
        });
        let overlay = adw::ToastOverlay::new();
        overlay.set_child(Some(&navigation));
        let toasts = Toasts::new(overlay.clone());
        content.toasts.get_or_init(|| toasts.clone());

        let window = adw::ApplicationWindow::builder()
            .application(application)
            .title(strings::app_name())
            .default_width(size.width)
            .default_height(size.height)
            .maximized(size.maximized)
            .width_request(MIN_WIDTH)
            .height_request(MIN_HEIGHT)
            .content(&overlay)
            .build();
        if Profile::current() == Profile::Devel {
            window.add_css_class("devel");
        }

        let adding = Adding::new(
            &window,
            {
                let content = Rc::downgrade(&content);
                Box::new(move || {
                    content
                        .upgrade()
                        .map(|content| content.add_collections())
                        .unwrap_or_default()
                })
            },
            {
                let content = Rc::downgrade(&content);
                Box::new(move || {
                    content
                        .upgrade()
                        .and_then(|content| content.shown_collection())
                })
            },
        );
        *content.adding.borrow_mut() = Some(adding);

        // The foot of the sidebar over 700 sp, the header's button under it, and the list
        // of both.
        let progress = Progress::new(&window, &content.title, {
            let content = Rc::downgrade(&content);
            move |item| {
                if let Some(content) = content.upgrade() {
                    content.open_item_by_id(item);
                }
            }
        });
        content_header.pack_start(progress.header_button());
        sidebar.widget().add_bottom_bar(progress.foot());
        *content.progress.borrow_mut() = Some(progress.clone());

        // Under 1000 sp the details of a selection are a sheet. It sets nothing else, and
        // is added first: one breakpoint applies at a time, the last that matches.
        let details_sheet_width = adw::Breakpoint::new(
            adw::BreakpointCondition::parse(DETAILS_SHEET)
                .expect("the breakpoint condition parses"),
        );
        // Under 700 sp the sidebar slides over the content, from a button in the header.
        let breakpoint = adw::Breakpoint::new(
            adw::BreakpointCondition::parse(NARROW).expect("the breakpoint condition parses"),
        );
        breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
        breakpoint.add_setter(&split, "show-sidebar", Some(&false.to_value()));
        breakpoint.add_setter(&sidebar_button, "visible", Some(&true.to_value()));
        // Under 500 sp the search is in a bar, opened from a button in the header, and the
        // header's title is the place's name. One breakpoint applies at a time, the last
        // that matches: it repeats what the first sets.
        let narrowest = adw::Breakpoint::new(
            adw::BreakpointCondition::parse(NARROWEST).expect("the breakpoint condition parses"),
        );
        narrowest.add_setter(&split, "collapsed", Some(&true.to_value()));
        narrowest.add_setter(&split, "show-sidebar", Some(&false.to_value()));
        narrowest.add_setter(&sidebar_button, "visible", Some(&true.to_value()));
        narrowest.add_setter(&search_button, "visible", Some(&true.to_value()));
        // The count above a grid is shorter under 700 sp, and the search moves with the
        // width.
        window.connect_current_breakpoint_notify({
            let content = Rc::downgrade(&content);
            let (medium, narrowest) = (breakpoint.clone(), narrowest.clone());
            move |window| {
                let Some(content) = content.upgrade() else {
                    return;
                };
                let current = window.current_breakpoint();
                content.set_details_narrow(current.is_some());
                content.set_width(if current.as_ref() == Some(&narrowest) {
                    Width::Narrow
                } else if current.as_ref() == Some(&medium) {
                    Width::Medium
                } else {
                    Width::Wide
                });
            }
        });
        window.add_breakpoint(details_sheet_width);
        window.add_breakpoint(breakpoint);
        window.add_breakpoint(narrowest);

        // A printable key nothing else took, while a page stands in the grid's place: the
        // grid's own handler cannot serve then, its view being unmapped.
        let typing = gtk::EventControllerKey::new();
        typing.connect_key_pressed({
            let (content, window) = (Rc::downgrade(&content), window.downgrade());
            move |_, key, _, state| {
                let (Some(content), Some(window)) = (content.upgrade(), window.upgrade()) else {
                    return glib::Propagation::Proceed;
                };
                let Some(typed) = search::typed_char(key, state) else {
                    return glib::Propagation::Proceed;
                };
                // With no page there is nothing to search.
                let Some(grid_shown) = content.grid.borrow().as_ref().map(|page| page.shows_grid())
                else {
                    return glib::Propagation::Proceed;
                };
                let focus_takes_text = gtk::prelude::RootExt::focus(&window).is_some_and(|focus| {
                    focus.is::<gtk::Text>()
                        || focus.is::<gtk::TextView>()
                        || focus.ancestor(gtk::Popover::static_type()).is_some()
                });
                if content.selecting.get()
                    || !search::typing_starts(
                        grid_shown,
                        content.viewer.borrow().is_some(),
                        window.visible_dialog().is_some(),
                        focus_takes_text,
                    )
                {
                    return glib::Propagation::Proceed;
                }
                content.typed(typed);
                glib::Propagation::Stop
            }
        });
        window.add_controller(typing);

        // Which key is held, before the grid's and the viewer's handlers see it.
        let held = gtk::EventControllerKey::new();
        held.set_propagation_phase(gtk::PropagationPhase::Capture);
        held.connect_key_pressed({
            let repeats = content.repeats.clone();
            move |_, key, _, _| {
                repeats.press(key);
                glib::Propagation::Proceed
            }
        });
        held.connect_key_released({
            let repeats = content.repeats.clone();
            move |_, key, _, _| repeats.release(key)
        });
        window.add_controller(held);
        window.connect_is_active_notify({
            let repeats = content.repeats.clone();
            move |window| {
                if !window.is_active() {
                    repeats.clear();
                }
            }
        });

        // Ctrl+Z undoes what the toast says was done. Here, where nothing nearer took it:
        // an action may have emptied the grid, and an empty page have no focus at all.
        let undo = gtk::EventControllerKey::new();
        undo.connect_key_pressed({
            let (content, window) = (Rc::downgrade(&content), window.downgrade());
            move |_, key, _, state| {
                let (Some(content), Some(window)) = (content.upgrade(), window.upgrade()) else {
                    return glib::Propagation::Proceed;
                };
                let in_text = gtk::prelude::RootExt::focus(&window)
                    .is_some_and(|focus| focus.is::<gtk::Text>() || focus.is::<gtk::TextView>());
                let dialog_open = window.visible_dialog().is_some();
                let Some(toasts) = content.toasts.get() else {
                    return glib::Propagation::Proceed;
                };
                if !toasts::undoes(key, state, in_text, dialog_open) {
                    return glib::Propagation::Proceed;
                }
                if !content.repeats.is_repeat() {
                    toasts.press_undo();
                }
                glib::Propagation::Stop
            }
        });
        window.add_controller(undo);

        // Ctrl+F and Shift+Ctrl+F: the cursor goes to the search entry.
        for (name, everywhere) in [("search", false), ("search-everywhere", true)] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate({
                let content = Rc::downgrade(&content);
                move |_, _| {
                    if let Some(content) = content.upgrade() {
                        content.open_search(Some(everywhere), true);
                    }
                }
            });
            window.add_action(&action);
        }
        // Select Items: the header's button.
        content.select_items.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, _| {
                if let Some(content) = content.upgrade() {
                    let page = content.grid.borrow().clone();
                    if let Some(page) = page {
                        page.begin_selecting();
                        page.focus();
                    }
                    content.refresh_selecting();
                }
            }
        });
        window.add_action(&content.select_items);
        // New Collection: Shift+Ctrl+N, the add menu and the sidebar's plus.
        for (action, top) in [
            (&content.new_collection, false),
            (&content.new_collection_top, true),
        ] {
            action.set_enabled(false);
            action.connect_activate({
                let (content, window) = (Rc::downgrade(&content), window.downgrade());
                move |_, _| {
                    if let (Some(content), Some(window)) = (content.upgrade(), window.upgrade()) {
                        content.open_new_collection(&window, top);
                    }
                }
            });
            window.add_action(action);
        }
        entry.connect_changed({
            let content = Rc::downgrade(&content);
            move |_| {
                if let Some(content) = content.upgrade() {
                    content.text_changed();
                }
            }
        });
        // Enter completes the suggestion chosen, if any show, then searches at once and
        // moves to the grid. A key completed keeps the cursor: its value comes next.
        entry.connect_activate({
            let content = Rc::downgrade(&content);
            move |_| {
                let Some(content) = content.upgrade() else {
                    return;
                };
                if let Some(suggestions) = content.suggestions.get()
                    && suggestions.complete_chosen()
                {
                    return;
                }
                content.close_suggestions();
                if content.search_shown() && content.delay.borrow().is_some() {
                    content.cancel_delay();
                    content.set_shown_search();
                }
                if let Some(grid) = &*content.grid.borrow() {
                    grid.focus();
                }
            }
        });
        // The clear button ends the search and leaves the cursor in the entry.
        entry.connect_icon_release({
            let content = Rc::downgrade(&content);
            move |entry, position| {
                if position != gtk::EntryIconPosition::Secondary || entry.text().is_empty() {
                    return;
                }
                let Some(content) = content.upgrade() else {
                    return;
                };
                content.syncing.set(true);
                entry.set_text("");
                content.syncing.set(false);
                content.end_search(false);
            }
        });
        // Escape ends the search with the focus in the grid; Down moves there with it on.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let content = Rc::downgrade(&content);
            move |_, key, _, state| {
                let Some(content) = content.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                // The suggestions first, while they are open.
                if let Some(suggestions) = content.suggestions.get()
                    && suggestions.key(key, state) == glib::Propagation::Stop
                {
                    return glib::Propagation::Stop;
                }
                match key {
                    gtk::gdk::Key::Escape => content.end_search(true),
                    gtk::gdk::Key::Down => {
                        if let Some(grid) = &*content.grid.borrow() {
                            grid.focus();
                        }
                    }
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        });
        entry.add_controller(keys);
        scope.connect_active_name_notify({
            let content = Rc::downgrade(&content);
            move |_| {
                if let Some(content) = content.upgrade() {
                    content.scope_changed();
                }
            }
        });
        // Closing the bar, or its button, ends the search.
        search_bar.connect_search_mode_enabled_notify({
            let content = Rc::downgrade(&content);
            move |bar| {
                let Some(content) = content.upgrade() else {
                    return;
                };
                if content.syncing.get() {
                    return;
                }
                if bar.is_search_mode() {
                    content.focus_entry();
                } else {
                    content.end_search(true);
                }
            }
        });

        // F9 shows and hides the details of the selection while they can show, and else
        // flips the sidebar, only while it is over the content.
        let toggle = gio::SimpleAction::new("toggle-sidebar", None);
        toggle.set_enabled(split.is_collapsed());
        toggle.connect_activate({
            let split = split.clone();
            let content = Rc::downgrade(&content);
            move |_, _| {
                let Some(content) = content.upgrade() else {
                    return;
                };
                if content.details_offered() {
                    content.set_details_on(!content.details_on.get());
                } else {
                    split.set_show_sidebar(!split.shows_sidebar());
                }
            }
        });
        split.connect_collapsed_notify({
            let content = Rc::downgrade(&content);
            move |_| {
                if let Some(content) = content.upgrade() {
                    content.sidebar_keys();
                }
            }
        });
        window.add_action(&toggle);
        content
            .sidebar_key
            .get_or_init(|| (toggle.clone(), split.clone()));
        // Ctrl+T: the tag entry of the details, which are shown first.
        content.tags_key.set_enabled(false);
        content.tags_key.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, _| {
                let Some(content) = content.upgrade() else {
                    return;
                };
                content.set_details_on(true);
                // Once the pane has its place.
                let content = Rc::downgrade(&content);
                glib::idle_add_local_once(move || {
                    if let Some(content) = content.upgrade()
                        && let Some(pane) = content.details.get()
                    {
                        pane.focus_tags();
                    }
                });
            }
        });
        window.add_action(&content.tags_key);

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

        // The toast's Show: the Inbox, as a visit, as choosing its row is.
        let show_inbox = gio::SimpleAction::new("show-inbox", None);
        show_inbox.connect_activate({
            let sidebar = sidebar.clone();
            move |_, _| sidebar.choose(Place::Inbox)
        });
        window.add_action(&show_inbox);

        // F5 and Ctrl+R: the grid shown reads its place again.
        let reload = gio::SimpleAction::new("reload", None);
        reload.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, _| {
                if let Some(content) = content.upgrade()
                    && let Some(grid) = &*content.grid.borrow()
                {
                    grid.reload_asked();
                }
            }
        });
        window.add_action(&reload);

        // Ctrl+W: the top dialog closes as its close button closes it (Escape first leaves a
        // subpage or a list of suggestions), and with none the window closes.
        let close = gio::SimpleAction::new("close", None);
        close.connect_activate({
            let window = window.downgrade();
            move |_, _| {
                if let Some(window) = window.upgrade() {
                    match window.visible_dialog() {
                        Some(dialog) => {
                            dialog.close();
                        }
                        None => window.close(),
                    }
                }
            }
        });
        window.add_action(&close);
        // Keys pressed in a dialog do not come up to the window, so the application's
        // accelerators do nothing there: each dialog gets Ctrl+W for itself.
        window.connect_visible_dialog_notify(|window| {
            if let Some(dialog) = window.visible_dialog() {
                close_with_ctrl_w(&dialog);
            }
        });

        // Alt+Left, Alt+Right and Alt+Up, and the path bar: where the content goes.
        for (action, go) in [
            (&content.back, Content::back as fn(&Rc<Content>)),
            (&content.forward, Content::forward),
            (&content.up, Content::up),
        ] {
            action.connect_activate({
                let content = Rc::downgrade(&content);
                move |_, _| {
                    if let Some(content) = content.upgrade() {
                        go(&content);
                    }
                }
            });
            window.add_action(action);
        }
        let go_to_path = gio::SimpleAction::new("go-to-path", Some(glib::VariantTy::UINT32));
        go_to_path.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, index| {
                if let (Some(content), Some(index)) = (
                    content.upgrade(),
                    index.and_then(|index| index.get::<u32>()),
                ) {
                    content.go_to_path(index as usize);
                }
            }
        });
        window.add_action(&go_to_path);

        // View Options: the sort and its direction, Shuffle Again, and the tile size.
        view_options.connect_size({
            let content = Rc::downgrade(&content);
            move |size| {
                if let Some(content) = content.upgrade() {
                    content.set_tile_size(size);
                }
            }
        });
        content.sort.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, parameter| {
                let target = parameter
                    .and_then(|parameter| parameter.str())
                    .and_then(order::parse_target);
                if let (Some(content), Some(target)) = (content.upgrade(), target) {
                    content.set_order(|state| {
                        order::choose(state, &target, || {
                            order::new_seed(order::seed_in_force(state), glib::random_int)
                        })
                    });
                }
            }
        });
        content.sort_direction.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, parameter| {
                let descending = match parameter.and_then(|parameter| parameter.str()) {
                    Some("desc") => true,
                    Some("asc") => false,
                    _ => return,
                };
                if let Some(content) = content.upgrade() {
                    content.set_order(|state| order::with_direction(state, descending));
                }
            }
        });
        content.shuffle_again.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, _| {
                if let Some(content) = content.upgrade() {
                    content.set_order(|state| {
                        Some(hoard_core::grid::GridOrder::Random {
                            seed: order::new_seed(order::seed_in_force(state), glib::random_int),
                        })
                    });
                }
            }
        });
        content.size_action.connect_activate({
            let content = Rc::downgrade(&content);
            move |_, parameter| {
                let size = parameter
                    .and_then(|parameter| parameter.str())
                    .and_then(TileSize::from_name);
                if let (Some(content), Some(size)) = (content.upgrade(), size) {
                    content.set_tile_size(size);
                }
            }
        });
        for (action, step) in [
            (
                &content.larger,
                TileSize::larger as fn(TileSize) -> Option<TileSize>,
            ),
            (&content.smaller, TileSize::smaller),
        ] {
            action.connect_activate({
                let content = Rc::downgrade(&content);
                move |_, _| {
                    if let Some(content) = content.upgrade()
                        && let Some(size) = step(content.tile_size.get())
                    {
                        content.set_tile_size(size);
                    }
                }
            });
        }
        let show_view_options = gio::SimpleAction::new("show-view-options", None);
        show_view_options.connect_activate({
            let view_options = view_options.clone();
            move |_, _| view_options.popup()
        });
        for action in [
            &content.sort,
            &content.sort_direction,
            &content.shuffle_again,
            &content.size_action,
            &content.larger,
            &content.smaller,
            &show_view_options,
        ] {
            window.add_action(action);
        }
        // The mouse's back and forward buttons, wherever in the content they are pressed.
        let buttons = gtk::GestureClick::builder()
            .button(0)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        buttons.connect_pressed({
            let content = Rc::downgrade(&content);
            move |gesture, _, _, _| {
                let Some(content) = content.upgrade() else {
                    return;
                };
                match gesture.current_button() {
                    8 => content.back(),
                    9 => content.forward(),
                    _ => return,
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        });
        split.add_controller(buttons);

        // What the library's window actions do while the viewer is open: nothing. A search
        // and the view options are away while items are being selected, too.
        {
            let action = |name: &str| {
                let action = window.lookup_action(name);
                action.and_downcast::<gio::SimpleAction>()
            };
            let kept: Vec<_> = ["reload", "go-to-path"]
                .into_iter()
                .filter_map(action)
                .collect();
            let away: Vec<_> = ["search", "search-everywhere", "show-view-options"]
                .into_iter()
                .filter_map(action)
                .collect();
            *content.window_actions.borrow_mut() = Some(Box::new(move |library, selecting| {
                for action in &kept {
                    action.set_enabled(library);
                }
                for action in &away {
                    action.set_enabled(library && !selecting);
                }
            }));
        }
        if frames::wanted() {
            frames::install(&window);
        }
        window.connect_close_request({
            let content = content.clone();
            move |_| {
                // A file still being fetched is not wanted by a window that is closing.
                content.stop_fetches();
                on_close();
                glib::Propagation::Stop
            }
        });
        Window {
            window,
            add_button,
            sidebar,
            toasts,
            content,
            progress,
        }
    }

    /// Shows the window, with the keyboard's focus in the grid.
    pub fn present(&self) {
        self.window.present();
        if let Some(grid) = &*self.content.grid.borrow() {
            grid.focus();
        }
    }

    /// The core is made: grids can be made, with thumbnails over `socket`. Shows the place
    /// kept from the last run, scrolled to the position kept, unless the person chose a
    /// place while the library started.
    pub fn set_core(&self, core: &Arc<HoardCore>, socket: &Path, reopen: Option<String>) {
        if self.content.maker.borrow().is_some() {
            return;
        }
        if let Some(adding) = &*self.content.adding.borrow() {
            adding.set_uploads(core.uploads());
            adding.set_editor(core.query_editor(TextUnits::Chars));
        }
        if let Some(suggestions) = self.content.suggestions.get() {
            suggestions.set_editor(core.query_editor(TextUnits::Chars));
        }
        self.progress.set_uploads(core.uploads());
        let loader = match Thumbnails::new(socket) {
            Ok(loader) => loader,
            Err(error) => {
                eprintln!("hoard-gnome: no runtime for the thumbnails: {error}");
                return;
            }
        };
        self.progress.set_pictures(core.clone(), loader.clone());
        let originals = Originals::new(originals::root(), loader.clone());
        *self.content.actions.borrow_mut() = Some(ItemActions::new(
            core.clone(),
            originals,
            self.toasts.clone(),
        ));
        let on_stage = {
            let content = Rc::downgrade(&self.content);
            Box::new(move |command: &Command, stage| {
                if let Some(content) = content.upgrade() {
                    content.state_stage(command, stage);
                }
            })
        };
        // A key let go while a question was opening never reached the window.
        let on_question_closed = {
            let repeats = self.content.repeats.clone();
            Box::new(move || repeats.clear())
        };
        let states = ItemStates::new(
            core.shell(),
            self.toasts.clone(),
            on_stage,
            on_question_closed,
        );
        states.shows_sensitive_changed(self.content.shows_sensitive.get());
        *self.content.selection_actions.borrow_mut() = Some(SelectionActions::new(
            core.shell(),
            states.clone(),
            Box::new({
                let content = Rc::downgrade(&self.content);
                move |sent, stage| {
                    if let Some(content) = content.upgrade() {
                        content.selection_stage(sent, stage);
                    }
                }
            }),
            Box::new({
                let content = Rc::downgrade(&self.content);
                move |grid| {
                    if let Some(content) = content.upgrade() {
                        content.end_mode(grid);
                    }
                }
            }),
        ));
        let may_make = {
            let content = Rc::downgrade(&self.content);
            move || {
                content
                    .upgrade()
                    .is_some_and(|content| content.abilities.get().make_tags)
            }
        };
        let on_chip = {
            let content = Rc::downgrade(&self.content);
            Box::new(move |version, id, hidden| {
                if let Some(content) = content.upgrade()
                    && let Some(pane) = content.details.get()
                {
                    pane.set_chip_hidden(version, id, hidden);
                }
            })
        };
        *self.content.selection_edits.borrow_mut() = Some(SelectionEdits::new(
            core.shell(),
            states.clone(),
            may_make,
            on_chip,
        ));
        *self.content.states.borrow_mut() = Some(states);
        self.content
            .make_details(core.query_editor(TextUnits::Chars));
        *self.content.editing.borrow_mut() =
            Some((core.query_editor(TextUnits::Chars), self.toasts.clone()));
        *self.content.maker.borrow_mut() = Some((core.clone(), loader));
        if let Some(last) = core.shell().last_shown() {
            let (place, row) = sidebar::restore(last.place);
            if self.sidebar.restore(row) {
                let location = Location::new(place, None, Vec::new());
                self.content.restored.set(true);
                let kept = Kept {
                    first_shown: last.position,
                    focused: None,
                };
                self.content.show(location, None, Some(kept), true);
                self.reopen_item(reopen);
                return;
            }
        }
        let location = self.content.location.borrow().clone();
        self.content.show(location, None, None, true);
        self.reopen_item(reopen);
    }

    /// The development copy's reopening: opens the item that was open when it quit.
    fn reopen_item(&self, id: Option<String>) {
        if let Some(id) = id.filter(|_| Profile::current() == Profile::Devel) {
            self.content.open_item_by_id(id);
        }
    }

    /// The id of the item open in the viewer, if any.
    pub fn open_item(&self) -> Option<String> {
        self.content.shown_item_id()
    }

    /// The place shown and the first tile shown in its grid (in the core's positions,
    /// children then items), for the shell to keep; none before the core is made.
    pub fn last_shown(&self) -> Option<(shell::Place, u64)> {
        self.content.maker.borrow().as_ref()?;
        let place = self.content.location.borrow().place;
        let shown = self
            .content
            .grid
            .borrow()
            .as_ref()
            .map_or(0, |grid| grid.first_shown());
        // A search keeps the place it started in, not its own results' position.
        let back = self
            .content
            .history
            .borrow()
            .newest_back()
            .map(|visit| (visit.location.place, visit.kept.first_shown));
        let position = position_to_keep(self.content.search_shown(), shown, back, place);
        Some((place, position))
    }

    /// Stops the fetches of originals under way: the app is quitting.
    pub fn stop_fetches(&self) {
        self.content.stop_fetches();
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
        // Lost, not merely unread as at the start: the Trash is gone from Back and Forward.
        let lost_trash = self.content.abilities.get().see_trash && !state.abilities.see_trash;
        self.sidebar.update(state);
        if lost_trash {
            self.content
                .history
                .borrow_mut()
                .retain(|visit| visit.location.place != shell::Place::Trash);
            self.content.update_actions();
        }
        self.content.abilities.set(state.abilities);
        let shows = item_states::shows_sensitive(state);
        self.content.shows_sensitive.set(shows);
        self.content.emptying.set(state.emptying);
        if let Some(pane) = self.content.details.get() {
            pane.set_may_make(state.abilities.make_tags);
        }
        let states = self.content.states.borrow().clone();
        if let Some(states) = states {
            states.emptying_changed(state.emptying, state.abilities);
            states.shows_sensitive_changed(shows);
        }
        let viewer = self.content.viewer.borrow().clone();
        if let Some(viewer) = viewer {
            viewer.set_shows_sensitive(shows);
            viewer.set_abilities(state.abilities);
        }
        for page in [&self.content.grid, &self.content.waiting] {
            if let Some(page) = &*page.borrow() {
                page.set_shows_sensitive(shows);
                page.set_abilities(state.abilities);
                page.set_emptying(state.emptying);
            }
        }
        let can_add = can_add(state);
        self.content.can_add.set(can_add);
        self.add_button.set_visible(can_add == Some(true));
        let can_make = state.abilities.make_collection;
        self.content.can_make.set(can_make);
        self.content.update_new_collection();
        if let Some(adding) = &*self.content.adding.borrow() {
            adding.set_can_add(can_add);
            adding.set_can_make(state.abilities.make_collection);
        }
        if let Some(grid) = &*self.content.grid.borrow() {
            grid.set_can_add(can_add);
        }
        self.content.refresh_selecting();
    }

    /// Shows the upload list's state: the foot, the header's button and the list.
    pub fn uploads_changed(&self, state: &UploadListState) {
        self.progress.set_state(state);
    }

    /// Opens the list of files being added, if there is anything in it.
    pub fn show_uploads(&self) {
        self.progress.open();
    }

    /// Goes to the Inbox, as a visit.
    pub fn show_inbox(&self) {
        self.sidebar.choose(Place::Inbox);
    }

    /// Whether the window is shown and in front.
    pub fn is_active(&self) -> bool {
        self.window.is_visible() && self.window.is_active()
    }

    /// Says `text` in a toast whose button Show goes to the Inbox.
    pub fn toast_with_show(&self, text: &str) {
        self.toasts.add(
            adw::Toast::builder()
                .title(text)
                .button_label(strings::show())
                .action_name("win.show-inbox")
                .build(),
        );
    }

    /// A toast with no button.
    pub fn toast(&self, text: &str) {
        self.toasts.add(adw::Toast::new(text));
    }

    /// Hides the window, which stops what the viewer plays: the app may run on in the
    /// background without it.
    pub fn hide(&self) {
        if let Some(viewer) = &*self.content.viewer.borrow() {
            // What is being typed in the details is saved, and counted among the edits
            // quitting waits for.
            viewer.save_typed();
            viewer.stop_playback();
        }
        self.window.set_visible(false);
    }

    /// Shows what the content shows for `state`.
    pub fn draw(&self, state: &LibraryState) {
        self.content.set_library(state);
    }

    /// Puts `details` on the clipboard and says so.
    pub fn copy(&self, details: &str) {
        self.window.clipboard().set_text(details);
        self.toasts.add(adw::Toast::new(strings::details_copied()));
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

/// The item the viewer shows: `own`, else `by_id`.
fn shown_item(own: Option<String>, by_id: Option<String>) -> Option<String> {
    own.or(by_id)
}

/// Gives `dialog` the shortcut Ctrl+W for the window's `close` action, once: a dialog is
/// seen again when the one over it closes.
fn close_with_ctrl_w(dialog: &adw::Dialog) {
    const NAME: &str = "hoard-close";
    let controllers = dialog.observe_controllers();
    let has_it = (0..controllers.n_items())
        .filter_map(|at| controllers.item(at).and_downcast::<gtk::EventController>())
        .any(|controller| controller.name().as_deref() == Some(NAME));
    if has_it {
        return;
    }
    let shortcuts = gtk::ShortcutController::new();
    shortcuts.set_name(Some(NAME));
    shortcuts.add_shortcut(gtk::Shortcut::new(
        Some(gtk::KeyvalTrigger::new(
            gtk::gdk::Key::w,
            gtk::gdk::ModifierType::CONTROL_MASK,
        )),
        Some(gtk::NamedAction::new("win.close")),
    ));
    dialog.add_controller(shortcuts);
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoard_core::libraries::LibraryRole;
    use hoard_core::shell::{Abilities, ShellConnection};

    #[test]
    fn the_grid_takes_the_focus_from_an_entry_that_is_to_be_hidden() {
        assert!(grid_takes_focus(false, shell::Place::Trash, true));
        assert!(!grid_takes_focus(false, shell::Place::Trash, false));
        assert!(!grid_takes_focus(false, shell::Place::All, true));
        assert!(grid_takes_focus(true, shell::Place::All, false));
    }

    #[test]
    fn every_place_but_the_trash_can_be_searched() {
        for place in [
            shell::Place::All,
            shell::Place::Inbox,
            shell::Place::Tags,
            shell::Place::Tag { id: 1 },
            shell::Place::Collection { id: 1 },
        ] {
            assert!(searchable(place), "{place:?}");
        }
        assert!(!searchable(shell::Place::Trash));
    }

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
    fn the_viewers_own_item_comes_before_the_one_it_was_opened_on() {
        assert_eq!(
            shown_item(Some("a".into()), Some("b".into())).as_deref(),
            Some("a")
        );
        assert_eq!(shown_item(None, Some("b".into())).as_deref(), Some("b"));
        assert_eq!(shown_item(None, None), None);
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
                edit: false,
                make_tags: false,
                triage: false,
                delete_for_good: false,
                manage_tags: false,
                arrange_collections: false,
            },
            sensitive_granted: false,
            shows_sensitive: false,
            inbox_count: None,
            collections: None,
            connection: ShellConnection::Connecting,
            emptying: hoard_core::shell::TrashEmptying::No,
        };
        assert_eq!(can_add(&state), None);
        state.role = Some(LibraryRole::Viewer);
        assert_eq!(can_add(&state), Some(false));
        state.role = Some(LibraryRole::Editor);
        state.abilities.add = true;
        assert_eq!(can_add(&state), Some(true));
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
