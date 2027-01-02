//! The page of one grid: the `GtkGridView` in its scrolled window, or the page of its
//! state in its place (docs/design/gnome-screens.md, A grid and States).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::{gdk, gio, glib};
use hoard_core::grid::{
    EmptyKind, GridChild, GridError, GridFailure, GridItem, GridModel, GridOrder, GridState,
    GridStatus, SelectedSensitive, SelectionState, Tile,
};
use hoard_core::query::QueryState;
use hoard_core::shell::{Abilities, Place, ShellCollectionKind, TrashEmptying};
use hoard_core::viewer::ItemViewer;

use super::layout::{self, GAP, TileSize};
use super::model::{self, GridListModel, Movement, Slot};
use super::place_row::{self, End, PlaceRow};
use super::selection::{self, GridSelection};
use super::thumbnails::Thumbnails;
use super::tile::{self, Click};
use super::tile_menu;
use crate::item_actions::Verb;
use crate::item_states::{
    self, Change as StateChange, Command, Dimming, Leaving, Run, Selections, SentSelection, Shows,
    Stage, StateActions, Subject,
};
use crate::navigation::{count_leads, count_text, path_parts};
use crate::search::{self, ResultLine, Width};
use crate::selection_actions::StateChangeAsked;
use crate::strings;
use hoard_core::api::ThumbnailSize;

/// How long counting may take before the spinner shows.
const COUNTING_SHOWN_AFTER: Duration = Duration::from_secs(1);

/// What a grid's page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// The grid: empty wells while its tiles load.
    Grid,
    /// The spinner, once counting has taken over a second.
    Counting,
    /// The empty library, for a role that can add.
    EmptyLibrary,
    /// The empty library, for a role that cannot.
    NothingHereYet,
    EmptyInbox,
    EmptyTrash,
    /// A Trash that holds only what the person does not see.
    HiddenTrash,
    /// An empty regular collection, with how to put items in it.
    EmptyCollection {
        name: String,
    },
    /// An empty regular collection, for a role that cannot add: no body.
    EmptyCollectionReadOnly,
    EmptySmartCollection,
    /// A tag no item carries.
    NoItems {
        tag: String,
    },
    /// No item has a tag.
    NoTags,
    /// A search matches nothing: the place's name for a collection or tag, whether it is
    /// the Inbox, and whether the search was limited to the place.
    NoMatches {
        place: Option<String>,
        inbox: bool,
        scoped: bool,
    },
    /// The place could not be read: the reason, and whether to offer Try Again.
    Failed {
        reason: &'static str,
        can_retry: bool,
    },
}

/// What a grid shows, for choosing the page of an empty place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageKind {
    All,
    Inbox,
    Tags,
    /// `unseen` is whether it holds items hidden from the person.
    Trash {
        unseen: bool,
    },
    Collection {
        smart: bool,
        name: String,
    },
    Tag {
        name: String,
    },
}

impl PageKind {
    /// What `state`'s place is. A name not yet read is empty.
    pub fn of(state: &GridState) -> PageKind {
        let name = || state.name.clone().unwrap_or_default();
        match state.place {
            Place::Inbox => PageKind::Inbox,
            Place::Tags => PageKind::Tags,
            Place::Collection { .. } => PageKind::Collection {
                smart: state.collection_kind == Some(ShellCollectionKind::Smart),
                name: name(),
            },
            Place::Tag { .. } => PageKind::Tag { name: name() },
            Place::Trash => PageKind::Trash {
                unseen: state.unseen,
            },
            Place::All | Place::Collections => PageKind::All,
        }
    }
}

/// The page for a grid's `status` in a place of `kind`; `can_add` from the shell,
/// unknown until the user's role is read; `counting_long` once counting has taken over a
/// second.
pub fn page_for(
    status: &GridStatus,
    kind: &PageKind,
    can_add: Option<bool>,
    counting_long: bool,
) -> Page {
    match status {
        GridStatus::Loading if counting_long => Page::Counting,
        GridStatus::Loading | GridStatus::Ready => Page::Grid,
        GridStatus::Empty {
            kind: EmptyKind::Library,
        } => match can_add {
            Some(true) => Page::EmptyLibrary,
            Some(false) => Page::NothingHereYet,
            // Which of the two waits for the role: the empty grid until then.
            None => Page::Grid,
        },
        GridStatus::Empty {
            kind: EmptyKind::Place,
        } => match kind {
            PageKind::All | PageKind::Inbox => Page::EmptyInbox,
            PageKind::Tags => Page::NoTags,
            PageKind::Trash { unseen: false } => Page::EmptyTrash,
            PageKind::Trash { unseen: true } => Page::HiddenTrash,
            PageKind::Tag { name } => Page::NoItems { tag: name.clone() },
            PageKind::Collection { smart: true, .. } => Page::EmptySmartCollection,
            PageKind::Collection { name, .. } => match can_add {
                Some(true) => Page::EmptyCollection { name: name.clone() },
                Some(false) => Page::EmptyCollectionReadOnly,
                None => Page::Grid,
            },
        },
        GridStatus::Empty {
            kind: EmptyKind::NoMatches { scoped },
        } => Page::NoMatches {
            place: match kind {
                PageKind::Collection { name, .. } | PageKind::Tag { name } => Some(name.clone()),
                _ => None,
            },
            inbox: *kind == PageKind::Inbox,
            scoped: *scoped,
        },
        GridStatus::Failed { reason, can_retry } => Page::Failed {
            reason: reason_in_words(reason),
            can_retry: *can_retry,
        },
    }
}

/// Why a place could not be read, in a sentence.
fn reason_in_words(failure: &GridFailure) -> &'static str {
    match failure {
        GridFailure::NoAnswer => strings::grid_no_answer(),
        GridFailure::Gone => strings::grid_gone(),
        GridFailure::NotAllowed => strings::grid_not_allowed(),
        GridFailure::DeviceRevoked => strings::grid_device_revoked(),
        GridFailure::SavedQueryWrong => strings::grid_saved_query_wrong(),
        // Their detail is not worded for people.
        GridFailure::Refused { .. } | GridFailure::Failed { .. } => strings::grid_failed(),
    }
}

/// The tiles on screen, `(first, count)`, of a grid of `count` tiles in `columns`, each
/// row `row` high, scrolled to `top` with `page` of it seen. The view's padding is
/// outside what it scrolls.
pub fn shown_range(count: u64, columns: u64, row: f64, top: f64, page: f64) -> Option<(u64, u64)> {
    if count == 0 || row <= 0.0 {
        return None;
    }
    let columns = columns.max(1);
    let top = top.max(0.0);
    let first_row = (top / row).floor() as u64;
    let last_row = ((top + page.max(0.0)) / row).floor() as u64;
    let first = (first_row * columns).min(count - 1);
    let end = ((last_row + 1) * columns).min(count);
    Some((first, end - first))
}

/// A grid page's width, and the width it would have with nothing beside it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Widths {
    pub grid: i32,
    pub full: i32,
}

/// A grid as laid out, for the restore of its kept position.
#[derive(Clone, Copy, Debug)]
pub struct Laid {
    pub count: u64,
    pub columns: u64,
    /// A row's height.
    pub row: f64,
    /// The scrolled height, and the height seen, from the vertical adjustment.
    pub upper: f64,
    pub page: f64,
    /// Whether the columns have been worked out from a real width.
    pub laid_out: bool,
}

/// What the restore of a kept position does now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Restore {
    /// Wait for the count, the layout, or the view's height to match them.
    Wait,
    /// Nothing to scroll: drop the position.
    Done,
    /// Scroll to this value and drop the position.
    To(f64),
}

/// The restore of `position` in a grid `laid` out so; `empty` once the grid is known to
/// have nothing in it. A grid that failed, or is loading, keeps the position.
pub fn restore(position: u64, laid: Laid, empty: bool) -> Restore {
    if laid.count == 0 {
        return if empty { Restore::Done } else { Restore::Wait };
    }
    if !laid.laid_out || laid.row <= 0.0 || laid.page <= 0.0 {
        return Restore::Wait;
    }
    let columns = laid.columns.max(1);
    let height = laid.count.div_ceil(columns) as f64 * laid.row;
    // The whole grid is seen: there is nowhere to scroll, now or as it grows.
    if height <= laid.page {
        return Restore::Done;
    }
    // The view's height is not yet that of these columns.
    if (laid.upper - height).abs() > laid.row {
        return Restore::Wait;
    }
    let target = (position.min(laid.count - 1) / columns) as f64 * laid.row;
    Restore::To(target.min(laid.upper - laid.page).max(0.0))
}

/// What a state that may say the place has changed asks of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Read the place again, quietly: the grid is at its top.
    Reload,
    /// Show the New Items pill: the grid is scrolled down.
    Pill,
    /// Hide the pill: the grid has been read again.
    Clear,
    Nothing,
}

/// What a grid does when a state says the place may have changed: at its top, reload,
/// once, until a state comes that no longer says so (a reload clears the flag; the states
/// queued before it still carry it); scrolled down, show the pill until then.
#[derive(Debug, Default)]
pub struct Changes {
    reloading: bool,
    pill: bool,
    /// A viewer is open over the grid.
    covered: bool,
}

impl Changes {
    /// A viewer opened over the grid, or closed: under one the grid is not read again,
    /// which would move what the viewer goes through.
    pub fn set_covered(&mut self, covered: bool) {
        self.covered = covered;
    }

    /// A state came, with `may_have_changed`, while the grid is `at_top` or not.
    pub fn take(&mut self, may_have_changed: bool, at_top: bool) -> Change {
        if !may_have_changed {
            self.reloading = false;
            return if std::mem::take(&mut self.pill) {
                Change::Clear
            } else {
                Change::Nothing
            };
        }
        if self.reloading {
            return Change::Nothing;
        }
        if at_top && !self.covered {
            self.reloading = true;
            return Change::Reload;
        }
        self.pill = true;
        Change::Pill
    }

    /// The grid was scrolled to its top: whether, with the pill shown, to reload it
    /// quietly.
    pub fn reached_top(&mut self) -> bool {
        if self.pill && !self.reloading && !self.covered {
            self.reloading = true;
            return true;
        }
        false
    }

    /// The pill was clicked: the grid is reloaded and the pill goes.
    pub fn clicked(&mut self) {
        self.pill = false;
        self.reloading = true;
    }
}

/// The stack's pages.
const GRID: &str = "grid";
const COUNTING: &str = "counting";
const EMPTY_LIBRARY: &str = "empty-library";
const NOTHING_HERE_YET: &str = "nothing-here-yet";
const EMPTY_INBOX: &str = "empty-inbox";
const EMPTY_TRASH: &str = "empty-trash";
const HIDDEN_TRASH: &str = "hidden-trash";
const EMPTY_COLLECTION: &str = "empty-collection";
const EMPTY_SMART_COLLECTION: &str = "empty-smart-collection";
const NO_ITEMS: &str = "no-items";
const NO_TAGS: &str = "no-tags";
const NO_MATCHES: &str = "no-matches";
const FAILED: &str = "failed";

/// Where a page was left, in the core's positions (children, then items), to come back
/// to: the first tile shown, and the tile the keyboard's focus was on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    pub first_shown: u64,
    pub focused: Option<u64>,
}

/// What a page tells the window.
pub struct PageEvents {
    /// A folder tile was opened.
    pub open_child: Box<dyn Fn(GridChild)>,
    /// An item tile was opened: the viewer of it, which follows this page's grid, and
    /// whether the details are to be shown (Alt+Enter).
    pub open_item: Box<dyn Fn(Arc<ItemViewer>, bool)>,
    /// A state of the grid came, after the page has taken it.
    pub state: Box<dyn Fn(&GridState)>,
    /// A printable key was typed in the grid: it starts or goes on a search.
    pub typed: Box<dyn Fn(char)>,
    /// Search Everywhere was pressed on the page of a search that matched nothing.
    pub search_everywhere: Box<dyn Fn()>,
    /// Copy or Open in Another App was chosen for the item with this id.
    pub item_action: Box<dyn Fn(Verb, String)>,
    /// Move to Trash, Mark as Triaged or Restore was chosen for an item.
    pub state_action: Box<dyn Fn(StateChange, Subject)>,
    /// Delete Permanently was chosen for an item, which is asked about first.
    pub ask_delete: Box<dyn Fn(Subject)>,
    /// An action was taken on the selection, by a selected tile's menu or by a key.
    pub selection_action: Box<dyn Fn(StateChangeAsked)>,
    /// "Empty Trash…" above the Trash's grid was pressed; whether the Trash holds items
    /// hidden from the person.
    pub empty_trash: Box<dyn Fn(bool)>,
    /// Whether the key being pressed repeats because it is held.
    pub is_repeat: Box<dyn Fn() -> bool>,
    /// The library changed under a range being selected, so part of it was given up.
    pub range_lost: Box<dyn Fn()>,
}

/// The classes of the grid while items are being selected.
const SELECTING: &str = "selecting";

/// What of the selection the page showed last, for telling what is new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Followed {
    /// The selection's version and the tiles', while items are being selected.
    versions: Option<(u64, u64)>,
    range_lost: bool,
}

impl Followed {
    fn of(selection: Option<&SelectionState>, tiles_version: u64) -> Followed {
        Followed {
            versions: selection.map(|selection| (selection.version, tiles_version)),
            range_lost: selection.is_some_and(|selection| selection.range_lost),
        }
    }

    /// Whether the view is to ask again which tiles are selected.
    fn asks_again(self, before: Followed) -> bool {
        self.versions != before.versions
    }

    /// Whether a range was given up since: it is told once.
    fn lost_a_range(self, before: Followed) -> bool {
        self.range_lost && !before.range_lost
    }
}

/// Where `key` moves the focus, with a page of `rows`, in a layout from left to right or
/// not; none for any other key.
fn movement(key: gdk::Key, rows: i64, ltr: bool) -> Option<Movement> {
    let forward = if ltr { 1 } else { -1 };
    Some(match key {
        gdk::Key::Right | gdk::Key::KP_Right => Movement::Along(forward),
        gdk::Key::Left | gdk::Key::KP_Left => Movement::Along(-forward),
        gdk::Key::Down | gdk::Key::KP_Down => Movement::Rows(1),
        gdk::Key::Up | gdk::Key::KP_Up => Movement::Rows(-1),
        gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Movement::Rows(rows),
        gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Movement::Rows(-rows),
        gdk::Key::Home | gdk::Key::KP_Home => Movement::First,
        gdk::Key::End | gdk::Key::KP_End => Movement::Last,
        _ => return None,
    })
}

/// What a key does to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectionKey {
    /// Selects the focused item, or takes it out.
    Toggle,
    All,
    /// Moves the focus and selects what it passes.
    Extend(Movement),
    /// Opens the focused item, with its details shown or not.
    Open {
        details: bool,
    },
    /// Does a change to the selection, if the place and the role offer it: Delete and
    /// Ctrl+M.
    State(StateChange),
    /// Does nothing while items are being selected.
    Nothing,
}

/// What `key` does to the selection for someone who may select, while items are being
/// selected (`selecting`) or not; none for a key that does what it always does.
fn selection_key(
    key: gdk::Key,
    modifiers: gdk::ModifierType,
    selecting: bool,
    rows: i64,
    ltr: bool,
    run: Run,
) -> Option<SelectionKey> {
    use gdk::ModifierType as Held;
    let held = modifiers & (Held::CONTROL_MASK | Held::ALT_MASK | Held::SHIFT_MASK);
    match key {
        gdk::Key::space | gdk::Key::KP_Space if held.is_empty() => {
            return Some(SelectionKey::Toggle);
        }
        gdk::Key::a | gdk::Key::A if held == Held::CONTROL_MASK => return Some(SelectionKey::All),
        _ if held == Held::SHIFT_MASK => {
            if let Some(movement) = movement(key, rows, ltr) {
                return Some(SelectionKey::Extend(movement));
            }
        }
        _ => {}
    }
    if !selecting {
        return None;
    }
    match key {
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
            if held.is_empty() || held == Held::ALT_MASK =>
        {
            Some(SelectionKey::Open {
                details: !held.is_empty(),
            })
        }
        _ if search::typed_char(key, modifiers).is_some() => Some(SelectionKey::Nothing),
        _ => state_key(key, modifiers, run).map(SelectionKey::State),
    }
}

/// Where the focus goes when the list of `count` got shorter than the position it was
/// on: the last one. None while it is still there, or nothing is.
fn focus_past_end(focused: Option<u32>, count: u32) -> Option<u32> {
    focused.filter(|&at| at >= count)?;
    count.checked_sub(1)
}

/// No role yet: nothing is offered.
const NO_ABILITIES: Abilities = Abilities {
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
};

/// The change `key` asks of the item under the focus in a grid of `run`: Delete, which
/// in the Trash deletes for good, and Ctrl+M.
fn state_key(key: gdk::Key, modifiers: gdk::ModifierType, run: Run) -> Option<StateChange> {
    let held = modifiers
        & (gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SHIFT_MASK);
    match key {
        gdk::Key::Delete | gdk::Key::KP_Delete if held.is_empty() => Some(if run == Run::Trash {
            StateChange::DeleteForGood
        } else {
            StateChange::Trash
        }),
        gdk::Key::m | gdk::Key::M if held == gdk::ModifierType::CONTROL_MASK => {
            Some(StateChange::Triage)
        }
        _ => None,
    }
}

/// What a key that changes an item's state asks of a selection.
fn asked_by_key(change: StateChange) -> Option<StateChangeAsked> {
    match change {
        StateChange::Trash => Some(StateChangeAsked::Trash),
        StateChange::Triage => Some(StateChangeAsked::Triage),
        StateChange::Restore => Some(StateChangeAsked::Restore),
        StateChange::DeleteForGood => Some(StateChangeAsked::DeleteForGood),
        StateChange::MarkSensitive => Some(StateChangeAsked::MarkSensitive),
        StateChange::MarkNotSensitive => Some(StateChangeAsked::MarkNotSensitive),
        StateChange::ReturnToInbox => None,
    }
}

/// The text scale: the `gtk-xft-dpi` setting over 96 dpi in thousandths, as libadwaita
/// reads it; 1 when unset.
pub fn text_scale(settings: &gtk::Settings) -> f64 {
    let dpi = settings.gtk_xft_dpi();
    if dpi > 0 {
        f64::from(dpi) / 98304.0
    } else {
        1.0
    }
}

/// The grid of one place, for as long as it is shown.
pub struct GridPage {
    root: gtk::Box,
    row: PlaceRow,
    stack: gtk::Stack,
    scrolled: gtk::ScrolledWindow,
    view: gtk::GridView,
    pill: gtk::Button,
    list: GridListModel,
    /// What the view asks which tiles are selected.
    selection: GridSelection,
    selecting: Rc<tile::Selecting>,
    followed: Cell<Followed>,
    /// The tile that had the focus when the mouse's button last went down: a range runs
    /// from it.
    pressed_from: Cell<Option<u64>>,
    grid: Arc<GridModel>,
    watch: u64,
    loader: Rc<Thumbnails>,
    events: PageEvents,
    failed: adw::StatusPage,
    try_again: gtk::Button,
    empty_collection: adw::StatusPage,
    no_items: adw::StatusPage,
    no_matches: adw::StatusPage,
    everywhere: gtk::Button,
    size: Cell<TileSize>,
    /// A tile's side as laid out.
    side: Rc<Cell<i32>>,
    /// A tile's side with nothing beside the grid, which the tiles' thumbnails are
    /// chosen by: the details pane shrinks a tile and changes no thumbnail.
    full_side: Rc<Cell<i32>>,
    columns: Cell<u32>,
    /// The thumbnails' size the tiles were last filled for.
    thumbnail: Cell<Option<ThumbnailSize>>,
    /// What a folder's tile has room for at the size laid out.
    folder_fit: Cell<Option<layout::FolderFit>>,
    status: RefCell<GridStatus>,
    /// The last state taken.
    state: RefCell<Option<GridState>>,
    changes: RefCell<Changes>,
    can_add: Cell<Option<bool>>,
    window: Cell<Width>,
    /// A search waiting to be shown is not good: this page's grid is dimmed.
    dim_waiting: Cell<bool>,
    /// A waiting search's mistake, shown in this page's row.
    line_override: RefCell<Option<ResultLine>>,
    counting_long: Cell<bool>,
    counting: RefCell<Option<glib::SourceId>>,
    /// The first tile kept, until it is scrolled to: the core's position.
    scroll_to: Cell<Option<u64>>,
    /// The tile to focus once the scroll is done: the core's position.
    focus_to: Cell<Option<u64>>,
    /// The scroll pending is a change of size's.
    sizing: Cell<bool>,
    /// The tile a change of size last scrolled to, with the view's scroll value there
    /// (`layout::tile_to_keep`).
    held: Cell<Option<(u64, f64)>>,
    /// The width the grid was last laid out at.
    laid_width: Cell<i32>,
    /// The width it would have had then with nothing beside it.
    laid_full: Cell<i32>,
    /// Whether the last layout found the details pane on its way in or out.
    sliding: Cell<bool>,
    /// Whether the focus has been put on a tile since a layout found the pane in place:
    /// that tile is kept in view while the pane slides.
    follow_focus: Cell<bool>,
    /// The window the focus is followed in.
    focus_followed: RefCell<Option<(gtk::Window, glib::SignalHandlerId)>>,
    /// The rows above the view's top, with the scroll value that says so: what a change
    /// of the width beside a pane keeps.
    anchor: Cell<(f64, f64)>,
    /// The frame clock's layout phase, followed while the page is shown.
    after_layout: RefCell<Option<(gdk::FrameClock, glib::SignalHandlerId)>>,
    layout_queued: Cell<bool>,
    /// Whether the columns have been worked out from a real width.
    laid_out: Cell<bool>,
    /// Until when a press on a tile is the second of a double-click that made this page.
    guarded_until: Instant,
    xft_dpi: RefCell<Option<glib::SignalHandlerId>>,
    /// The tile's menu, a popover of the grid view, and the tile it was last opened for
    /// (the core's position), which its actions are for.
    menu: gtk::PopoverMenu,
    menu_for: RefCell<Option<tile_menu::Target>>,
    folder_menu: gio::Menu,
    /// The run of the tiles shown and what was done to their items: which tiles the
    /// factory dims.
    dimming: Rc<Dimming>,
    abilities: Cell<Abilities>,
    /// Whether the person sees sensitive items here.
    shows_sensitive: Cell<bool>,
    /// The menu's Mark as Sensitive, Mark as Sensitive… and Mark as Not Sensitive.
    mark_sensitive: gio::SimpleAction,
    mark_not_sensitive: gio::SimpleAction,
    /// The menu's Mark as Triaged, Move to Trash, Restore and Delete Permanently.
    triage: gio::SimpleAction,
    trash: gio::SimpleAction,
    restore: gio::SimpleAction,
    delete: gio::SimpleAction,
    /// What the shell says of emptying the Trash.
    emptying: Cell<TrashEmptying>,
}

impl GridPage {
    /// A grid over `grid`, which the page watches and which outlives it:
    /// scrolled to `restore` once its count is known. `window` is how wide the window is.
    /// `leaving` is the commands on their way, whose items' tiles are dimmed from the
    /// start. `width` is that of the page this one replaces, 0 when there is none:
    /// the grid is laid out from it at once, so that its first frame is drawn, and the
    /// real width corrects it.
    #[allow(
        clippy::too_many_arguments,
        reason = "each is one thing the caller has at hand, and a record of them would only be built to be taken apart"
    )]
    pub fn new(
        grid: Arc<GridModel>,
        loader: Rc<Thumbnails>,
        can_add: Option<bool>,
        restore: Option<Kept>,
        size: TileSize,
        window: Width,
        width: Widths,
        leaving: Leaving,
        selections: Selections,
        events: PageEvents,
    ) -> Rc<GridPage> {
        let list = GridListModel::new(grid.clone());
        let full_side = Rc::new(Cell::new(size.side()));
        let side = Rc::new(Cell::new(size.side()));
        let (watch, mut states) = model::watch(&grid);
        let guard = gtk::Settings::default()
            .map_or(400, |settings| settings.gtk_double_click_time())
            .max(0) as u64;
        let dimming: Rc<Dimming> = Rc::default();
        dimming.leaving.replace(leaving);
        dimming.selections.replace(selections);
        let state = grid.state();
        dimming
            .shows
            .replace(Some(Shows::of(state.place, state.search.as_ref())));
        dimming
            .run
            .set(item_states::run_of(&grid.state(), Run::default()));
        let selecting: Rc<tile::Selecting> = Rc::default();
        let selection = GridSelection::new(&list, grid.clone());
        let page = Rc::new_cyclic(|weak: &std::rc::Weak<GridPage>| {
            let tile_events = tile::TileEvents {
                pressed: Box::new({
                    let page = weak.clone();
                    move || {
                        if let Some(page) = page.upgrade() {
                            page.pressed_from.set(page.focused());
                        }
                    }
                }),
                clicked: Box::new({
                    let page = weak.clone();
                    move |position, click| {
                        if let Some(page) = page.upgrade() {
                            page.clicked(position, click);
                        }
                    }
                }),
                menu: Box::new({
                    let page = weak.clone();
                    move |tile, position, at| {
                        if let Some(page) = page.upgrade() {
                            page.open_menu(tile, position, at);
                        }
                    }
                }),
            };
            let view = gtk::GridView::builder()
                .model(&selection)
                .factory(&tile::factory(
                    loader.clone(),
                    tile::Sides {
                        drawn: side.clone(),
                        full: full_side.clone(),
                    },
                    dimming.clone(),
                    selecting.clone(),
                    tile_events,
                ))
                .enable_rubberband(false)
                .single_click_activate(false)
                .min_columns(1)
                .max_columns(1)
                .css_classes(["hoard-grid"])
                .build();
            selection.set_view(&view);
            let scrolled = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                // Not drawn until the columns are set from a real width: before that
                // the first tile fills the view.
                .opacity(0.0)
                .child(&view)
                .build();

            let stack = gtk::Stack::new();
            stack.add_named(&scrolled, Some(GRID));
            let counting = adw::StatusPage::new();
            counting.set_paintable(Some(&adw::SpinnerPaintable::new(Some(&counting))));
            stack.add_named(&counting, Some(COUNTING));
            // The empty library's page, for a role that can add, offers the chooser.
            let add_files = gtk::Button::builder()
                .label(strings::add_files_item())
                .css_classes(["pill", "suggested-action"])
                .halign(gtk::Align::Center)
                .action_name("win.add-files")
                .build();
            let empty_library = status_page(
                "image-symbolic",
                strings::grid_empty_library(),
                strings::grid_empty_library_body(),
            );
            empty_library.set_child(Some(&add_files));
            stack.add_named(&empty_library, Some(EMPTY_LIBRARY));
            stack.add_named(
                &status_page(
                    "image-symbolic",
                    strings::grid_nothing_here_yet(),
                    strings::grid_nothing_here_yet_body(),
                ),
                Some(NOTHING_HERE_YET),
            );
            stack.add_named(
                &status_page(
                    "inbox-symbolic",
                    strings::grid_empty_inbox(),
                    strings::grid_empty_inbox_body(),
                ),
                Some(EMPTY_INBOX),
            );
            stack.add_named(
                &status_page(
                    "user-trash-symbolic",
                    strings::grid_empty_trash(),
                    strings::grid_empty_trash_body(),
                ),
                Some(EMPTY_TRASH),
            );
            stack.add_named(
                &status_page(
                    "user-trash-symbolic",
                    strings::nothing_to_show(),
                    strings::trash_holds_hidden(),
                ),
                Some(HIDDEN_TRASH),
            );
            let empty_collection =
                status_page("collection-symbolic", strings::grid_empty_collection(), "");
            stack.add_named(&empty_collection, Some(EMPTY_COLLECTION));
            stack.add_named(
                &status_page(
                    "folder-loupe-symbolic",
                    strings::grid_empty_collection(),
                    strings::grid_empty_smart_collection_body(),
                ),
                Some(EMPTY_SMART_COLLECTION),
            );
            let no_items = status_page("tag-symbolic", strings::grid_no_items(), "");
            stack.add_named(&no_items, Some(NO_ITEMS));
            stack.add_named(
                &status_page(
                    "tag-symbolic",
                    strings::grid_no_tags(),
                    strings::grid_no_tags_body(),
                ),
                Some(NO_TAGS),
            );
            let everywhere = gtk::Button::builder()
                .label(strings::search_everywhere_button())
                .css_classes(["pill", "suggested-action"])
                .halign(gtk::Align::Center)
                .build();
            let no_matches = adw::StatusPage::builder()
                .icon_name("system-search-symbolic")
                .title(strings::search_no_results())
                .child(&everywhere)
                .build();
            stack.add_named(&no_matches, Some(NO_MATCHES));
            let try_again = gtk::Button::builder()
                .label(strings::try_again())
                .css_classes(["pill", "suggested-action"])
                .halign(gtk::Align::Center)
                .build();
            let failed = adw::StatusPage::builder()
                .icon_name("dialog-warning-symbolic")
                .title(strings::grid_could_not_load())
                .child(&try_again)
                .build();
            stack.add_named(&failed, Some(FAILED));

            // The pill over the top of the grid, for a place that may have changed.
            let pill = gtk::Button::builder()
                .label(strings::new_items())
                .css_classes(["pill", "suggested-action"])
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Start)
                .margin_top(12)
                .visible(false)
                .build();
            let overlay = gtk::Overlay::builder().vexpand(true).child(&stack).build();
            overlay.add_overlay(&pill);

            let row = PlaceRow::new();
            row.set_visible(false);
            let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
            root.append(&row);
            root.append(&overlay);

            GridPage {
                root,
                row,
                stack,
                scrolled,
                view,
                pill,
                list: list.clone(),
                selection: selection.clone(),
                selecting: selecting.clone(),
                followed: Cell::default(),
                pressed_from: Cell::new(None),
                grid: grid.clone(),
                watch,
                loader: loader.clone(),
                events,
                failed,
                try_again,
                empty_collection,
                no_items,
                no_matches,
                everywhere,
                size: Cell::new(size),
                side: side.clone(),
                full_side: full_side.clone(),
                columns: Cell::new(1),
                thumbnail: Cell::new(None),
                folder_fit: Cell::new(None),
                status: RefCell::new(GridStatus::Loading),
                state: RefCell::new(None),
                changes: RefCell::new(Changes::default()),
                can_add: Cell::new(can_add),
                window: Cell::new(window),
                dim_waiting: Cell::new(false),
                line_override: RefCell::new(None),
                counting_long: Cell::new(false),
                counting: RefCell::new(None),
                scroll_to: Cell::new(restore.map(|kept| kept.first_shown)),
                focus_to: Cell::new(restore.and_then(|kept| kept.focused)),
                sizing: Cell::new(false),
                held: Cell::new(None),
                laid_width: Cell::new(0),
                laid_full: Cell::new(0),
                sliding: Cell::new(false),
                follow_focus: Cell::new(false),
                focus_followed: RefCell::new(None),
                anchor: Cell::new((0.0, 0.0)),
                after_layout: RefCell::new(None),
                layout_queued: Cell::new(false),
                laid_out: Cell::new(false),
                guarded_until: Instant::now() + Duration::from_millis(guard),
                xft_dpi: RefCell::new(None),
                menu: gtk::PopoverMenu::from_model(None::<&gio::MenuModel>),
                menu_for: RefCell::new(None),
                folder_menu: tile_menu::folder(),
                dimming: dimming.clone(),
                abilities: Cell::new(NO_ABILITIES),
                shows_sensitive: Cell::default(),
                mark_sensitive: gio::SimpleAction::new("mark-sensitive", None),
                mark_not_sensitive: gio::SimpleAction::new("mark-not-sensitive", None),
                triage: gio::SimpleAction::new("triage", None),
                trash: gio::SimpleAction::new("trash", None),
                restore: gio::SimpleAction::new("restore", None),
                delete: gio::SimpleAction::new("delete", None),
                emptying: Cell::new(TrashEmptying::No),
            }
        });
        page.menu.set_parent(&page.view);
        page.menu.set_has_arrow(false);
        page.menu.set_halign(gtk::Align::Start);
        page.install_tile_actions();
        page.row.connect_empty({
            let page = Rc::downgrade(&page);
            move || {
                if let Some(page) = page.upgrade() {
                    let unseen = page.state.borrow().as_ref().is_some_and(|s| s.unseen);
                    (page.events.empty_trash)(unseen);
                }
            }
        });

        let weak = Rc::downgrade(&page);
        page.try_again.connect_clicked({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.reload_asked();
                }
            }
        });
        page.everywhere.connect_clicked({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    (page.events.search_everywhere)();
                }
            }
        });
        page.pill.connect_clicked({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.changes.borrow_mut().clicked();
                    page.pill.set_visible(false);
                    page.reload_asked();
                    page.scrolled.vadjustment().set_value(0.0);
                }
            }
        });
        page.view.connect_activate({
            let page = weak.clone();
            move |_, list| {
                let Some(page) = page.upgrade() else { return };
                // Enter is the key handler's then, and a double-click is a click.
                if page.selecting.on.get() {
                    return;
                }
                if let Slot::Tile(core) = page.list.spaced().slot(list) {
                    page.open(core);
                }
            }
        });
        // GTK stops at the fillers after the folder tiles when the arrows, Page Up and
        // Page Down move onto one: they go over them.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let page = weak.clone();
            move |_, key, _, state| {
                let plain = !state.intersects(
                    gtk::gdk::ModifierType::CONTROL_MASK
                        | gtk::gdk::ModifierType::ALT_MASK
                        | gtk::gdk::ModifierType::SHIFT_MASK,
                );
                let Some(page) = page.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                // An open menu has the keys, Escape apart: typing in it is not a search.
                if tile_menu::left_to_menu(page.menu.is_visible(), key) {
                    return glib::Propagation::Proceed;
                }
                let ltr = page.view.direction() != gtk::TextDirection::Rtl;
                let columns = page.columns.get();
                let rows = page.page_step() / i64::from(columns.max(1));
                let selecting = page.selecting.on.get();
                if page.may_select()
                    && let Some(key) = selection_key(key, state, selecting, rows, ltr, page.run())
                {
                    page.selection_key(key);
                    return glib::Propagation::Stop;
                }
                // Alt+Enter opens the item under the focus with its details shown.
                if matches!(
                    key,
                    gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter | gtk::gdk::Key::ISO_Enter
                ) && state.contains(gtk::gdk::ModifierType::ALT_MASK)
                    && !state.intersects(
                        gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK,
                    )
                {
                    if let Some(position) = page.focused() {
                        page.open_with(position, true);
                    }
                    return glib::Propagation::Stop;
                }
                // Ctrl+C copies the item under the focus.
                if matches!(key, gtk::gdk::Key::c | gtk::gdk::Key::C)
                    && state.contains(gtk::gdk::ModifierType::CONTROL_MASK)
                    && !state.intersects(
                        gtk::gdk::ModifierType::ALT_MASK | gtk::gdk::ModifierType::SHIFT_MASK,
                    )
                {
                    if let Some(position) = page.focused()
                        && let Some(item) = page.item_at(position)
                    {
                        (page.events.item_action)(Verb::Copy, item.id);
                    }
                    return glib::Propagation::Stop;
                }
                // Delete and Ctrl+M act on the item under the focus.
                if let Some(change) = state_key(key, state, page.run()) {
                    if let Some(position) = page.focused()
                        && !(page.events.is_repeat)()
                    {
                        page.state_change(position, change);
                    }
                    return glib::Propagation::Stop;
                }
                // Shift+F10 and the Menu key open the menu of the tile under the focus.
                let shift_only = state.contains(gtk::gdk::ModifierType::SHIFT_MASK)
                    && !state.intersects(
                        gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK,
                    );
                if key == gtk::gdk::Key::Menu && plain || key == gtk::gdk::Key::F10 && shift_only {
                    page.menu_at_focus();
                    return glib::Propagation::Stop;
                }
                let step = movement(key, rows, ltr).and_then(|by| by.step(columns));
                let Some(step) = step else {
                    return match search::typed_char(key, state) {
                        Some(typed) => {
                            (page.events.typed)(typed);
                            glib::Propagation::Stop
                        }
                        None => glib::Propagation::Proceed,
                    };
                };
                if plain && page.step_over_fillers(step) {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        });
        page.view.add_controller(keys);
        // The columns follow the width; the shown tiles follow the scroll.
        page.scrolled.hadjustment().connect_page_size_notify({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.queue_layout();
                }
            }
        });
        page.scrolled.connect_map({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.follow_layout();
                    page.queue_layout();
                }
            }
        });
        page.scrolled.connect_unmap({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.unfollow_layout();
                }
            }
        });
        // A change of scale may change the thumbnails' size.
        page.view.connect_scale_factor_notify({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.queue_layout();
                }
            }
        });
        // The text scale moves the margin's breakpoint.
        if let Some(settings) = gtk::Settings::default() {
            let handler = settings.connect_gtk_xft_dpi_notify({
                let page = weak.clone();
                move |_| {
                    if let Some(page) = page.upgrade() {
                        page.queue_layout();
                    }
                }
            });
            *page.xft_dpi.borrow_mut() = Some(handler);
        }
        let vertical = page.scrolled.vadjustment();
        vertical.connect_value_changed({
            let page = weak.clone();
            move |adjustment| {
                if let Some(page) = page.upgrade() {
                    // Scrolled by the person, not to a kept position: the tile a change
                    // of size held is let go.
                    if page.scroll_to.get().is_none() {
                        let held = layout::still_held(page.held.get(), adjustment.value());
                        page.held.set(held);
                    }
                    page.note_anchor();
                    // Back at the top with the pill shown, the place is read again
                    // quietly and the pill goes.
                    if adjustment.value() <= 0.0
                        && page.scroll_to.get().is_none()
                        && page.changes.borrow_mut().reached_top()
                    {
                        page.pill.set_visible(false);
                        page.reload();
                    }
                    page.show_shown();
                }
            }
        });
        vertical.connect_changed({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.queue_scroll();
                    page.show_shown();
                }
            }
        });
        glib::spawn_future_local(async move {
            while let Some(state) = states.next().await {
                let Some(page) = weak.upgrade() else { return };
                page.take(state);
            }
        });
        page.lay_out_at(width.grid, width.full);
        page.draw();
        page
    }

    /// The widths the page is laid out for; 0 before its first allocation.
    pub fn width(&self) -> Widths {
        let grid = self.scrolled.width();
        // The details' split view, which keeps its width as their pane comes and goes.
        let full = (self.scrolled)
            .ancestor(adw::OverlaySplitView::static_type())
            .map_or(grid, |split| split.width().max(grid));
        Widths { grid, full }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// The model the page shows, which outlives it for a visit to come back to.
    pub fn model(&self) -> Arc<GridModel> {
        self.grid.clone()
    }

    /// Whether the grid itself shows, rather than a page in its place.
    pub fn shows_grid(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some(GRID)
    }

    /// Puts the keyboard's focus in the grid.
    pub fn focus(&self) {
        self.view.grab_focus();
    }

    /// Reads the place again (asked for, or for a change at the grid's top),
    /// and the thumbnails that failed.
    pub fn reload(&self) {
        self.grid.reload();
        self.retry_thumbnails();
    }

    /// Reads the place again because the person asked (F5, Ctrl+R, Try Again, the
    /// pill): the answered items are forgotten.
    pub fn reload_asked(&self) {
        self.dimming.leaving.borrow_mut().forget_answered();
        self.dimming.selections.borrow_mut().forget_answered();
        self.reload();
    }

    /// Asks again for the thumbnails that failed, not those the library has none of (a
    /// 404): on a reload, and when the library is back.
    pub fn retry_thumbnails(&self) {
        self.loader.new_generation();
        self.list.refill();
    }

    /// Whether the user's role can add, once it is read: the empty library's page says
    /// how to.
    pub fn set_can_add(&self, can_add: Option<bool>) {
        if self.can_add.replace(can_add) != can_add {
            self.draw();
        }
    }

    /// What the user's role lets the app offer.
    pub fn set_abilities(&self, abilities: Abilities) {
        self.abilities.set(abilities);
        self.offer();
        self.show_row();
        self.offer_selecting();
    }

    /// Whether sensitive items show here, without which no mark is offered.
    pub fn set_shows_sensitive(&self, shows: bool) {
        self.shows_sensitive.set(shows);
        self.offer();
    }

    /// What is offered in the place for items of which `known` is known.
    pub fn offered(&self, known: SelectedSensitive) -> StateActions {
        let shown = self.shows_sensitive.get();
        item_states::offered(self.run(), self.abilities.get(), shown, known)
    }

    /// Whether the person may select the items here: their role, and the place.
    pub fn may_select(&self) -> bool {
        selection::may_select(self.abilities.get())
            && self
                .state
                .borrow()
                .as_ref()
                .is_some_and(selection::has_selectable_tiles)
    }

    /// Whether there are items here to select.
    pub fn has_items(&self) -> bool {
        self.state
            .borrow()
            .as_ref()
            .is_some_and(selection::has_items)
    }

    /// The selection as the core has it now; none while nothing is being selected.
    pub fn selection(&self) -> Option<SelectionState> {
        self.grid.state().selection
    }

    /// Begins selecting, with nothing selected.
    pub fn begin_selecting(&self) {
        if self.may_select() {
            self.grid.begin_selecting();
            self.follow_selection();
        }
    }

    /// Selects everything in the grid; nothing in one with no items.
    pub fn select_all(&self) {
        if self.may_select() && self.has_items() {
            self.grid.select_all();
            self.follow_selection();
        }
    }

    /// Stops selecting, and forgets what was selected.
    pub fn end_selecting(&self) {
        self.grid.end_selecting();
        self.follow_selection();
    }

    /// Has the tiles and the rubber band offer selecting as the role and the place do;
    /// a selection someone may no longer act on ends.
    fn offer_selecting(&self) {
        let allowed = self.may_select();
        if self.selecting.allowed.replace(allowed) != allowed {
            self.view.set_enable_rubberband(allowed);
        }
        if !allowed && self.selecting.on.get() {
            self.end_selecting();
        }
    }

    /// Shows the selection as the core has it now: at each state, and at once after a
    /// call of the page's own, whose state comes a turn of the main loop later.
    fn follow_selection(&self) {
        let state = self.grid.state();
        let now = Followed::of(state.selection.as_ref(), state.tiles_version);
        let before = self.followed.replace(now);
        let on = state.selection.is_some();
        if self.selecting.on.replace(on) != on {
            if on {
                self.view.add_css_class(SELECTING);
            } else {
                self.view.remove_css_class(SELECTING);
            }
            // The tiles say whether they are selected, or no longer do.
            self.list.refill();
        }
        if now.asks_again(before) {
            self.selection.changed();
        }
        if now.lost_a_range(before) {
            (self.events.range_lost)();
        }
    }

    /// Does what a click on the tile at `position` asks.
    fn clicked(&self, position: u64, click: Click) {
        match click {
            Click::Open => self.open(position),
            Click::Toggle => self.toggle(position),
            Click::Range if self.item_at(position).is_some() => {
                self.select(self.pressed_from.get().unwrap_or(position), position);
            }
            Click::Range | Click::Nothing => {}
        }
    }

    /// Selects the item at `position` of the core's, or takes it out; nothing at a
    /// folder's or at a tile on its way out.
    fn toggle(&self, position: u64) {
        if self.item_at(position).is_some() {
            self.grid.toggle(position);
            self.follow_selection();
        }
    }

    /// Selects the items from one tile of the core's positions to another, either first;
    /// nothing when there are only folders.
    fn select(&self, from: u64, to: u64) {
        if from.max(to) >= u64::from(self.list.spaced().children) {
            self.grid.select(from, to, true);
            self.follow_selection();
        }
    }

    /// Does what a key asks of the selection.
    fn selection_key(&self, key: SelectionKey) {
        match key {
            SelectionKey::Toggle => {
                if let Some(position) = self.focused()
                    && !(self.events.is_repeat)()
                {
                    self.toggle(position);
                }
            }
            SelectionKey::All => self.select_all(),
            SelectionKey::Extend(movement) => self.extend(movement),
            SelectionKey::Open { details } => {
                if let Some(position) = self.focused()
                    && self.item_at(position).is_some()
                {
                    self.open_with(position, details);
                }
            }
            SelectionKey::State(change) => {
                if !(self.events.is_repeat)() {
                    self.selection_change(asked_by_key(change));
                }
            }
            SelectionKey::Nothing => {}
        }
    }

    /// Asks the window to do `asked` to the selection, if the place and the role offer
    /// it and something is still being selected.
    fn selection_change(&self, asked: Option<StateChangeAsked>) {
        let offered = self.offered(self.selected_known());
        if let Some(asked) = asked
            && asked.offered(offered)
            && self.selecting.on.get()
        {
            (self.events.selection_action)(asked);
        }
    }

    /// What is known of whether the selected items are sensitive.
    fn selected_known(&self) -> SelectedSensitive {
        self.selection()
            .map_or(SelectedSensitive::SomeOrUnknown, |selection| {
                selection.sensitive
            })
    }

    /// Moves the focus and selects the tiles it passes, both ends included.
    fn extend(&self, movement: Movement) {
        let Some(from) = self.focused() else { return };
        let spaced = self.list.spaced();
        let target = spaced.moved(spaced.to_list(from), movement, self.columns.get());
        let Slot::Tile(to) = spaced.slot(target) else {
            return;
        };
        self.view
            .scroll_to(target, gtk::ListScrollFlags::FOCUS, None);
        self.select(from, to);
    }

    /// Whether the Trash is being emptied, which the row above its grid shows.
    pub fn set_emptying(&self, emptying: TrashEmptying) {
        if self.emptying.replace(emptying) != emptying {
            self.show_row();
        }
    }

    /// Has the menu's actions on an item's state as the place and the role offer
    /// them.
    fn offer(&self) {
        // Every mark a tile or a selection could have: the menu holds those it has.
        let offered = self.offered(SelectedSensitive::SomeOrUnknown);
        self.mark_sensitive.set_enabled(offered.mark_sensitive);
        self.mark_not_sensitive
            .set_enabled(offered.mark_not_sensitive);
        self.triage.set_enabled(offered.triage);
        self.trash.set_enabled(offered.trash);
        self.restore.set_enabled(offered.restore);
        self.delete.set_enabled(offered.delete);
    }

    /// The run of the tiles shown, for which items leave it.
    pub fn run(&self) -> Run {
        self.dimming.run.get()
    }

    /// What was done to the items of the grid, for a viewer opened over it.
    pub fn leaving(&self) -> Leaving {
        self.dimming.leaving.borrow().clone()
    }

    /// A viewer opened over the grid, or closed. Uncovered at its top, a grid that may
    /// have changed reads itself again.
    pub fn set_covered(&self, covered: bool) {
        self.changes.borrow_mut().set_covered(covered);
        if !covered && self.at_top() && self.changes.borrow_mut().reached_top() {
            self.pill.set_visible(false);
            self.reload();
        }
    }

    fn at_top(&self) -> bool {
        self.scrolled.vadjustment().value() <= 0.0 && self.scroll_to.get().is_none()
    }

    /// A command got to `stage`: its item's tile dims, or is as it was.
    pub fn stage(&self, command: &Command, stage: Stage) {
        self.dimming.leaving.borrow_mut().stage(command, stage);
        self.prune_leaving();
        self.list.refill();
    }

    /// A selection's action got to `stage`: its items' tiles dim, or are as they were.
    pub fn selection_stage(&self, sent: &SentSelection, stage: Stage) {
        // That of the state the page shows, so that the reload after the answer is later.
        let version = self.tiles_version();
        self.dimming
            .selections
            .borrow_mut()
            .stage(sent, stage, version);
        self.prune_leaving();
        self.list.refill();
    }

    fn tiles_version(&self) -> u64 {
        self.state
            .borrow()
            .as_ref()
            .map_or(0, |state| state.tiles_version)
    }

    /// Forgets the answered items no tile shows any more.
    fn prune_leaving(&self) {
        self.dimming.prune(
            || self.list.shows_an_item(),
            |id| self.list.shows(id),
            self.tiles_version(),
            |of| self.list.shows_any(|id| of.holds(id.to_owned())),
        );
    }

    /// The item at `position` of the core's, unless it is on its way out: such a tile
    /// takes no click, key or menu.
    fn item_at(&self, position: u64) -> Option<GridItem> {
        match self.grid.tiles(position, 1).pop() {
            Some(Tile::Item { item }) if !self.dimming.dims(&item.id) => Some(item),
            _ => None,
        }
    }

    /// Whether the tile at `position` is on its way out.
    fn is_leaving(&self, position: u64) -> bool {
        matches!(
            self.grid.tiles(position, 1).pop(),
            Some(Tile::Item { item }) if self.dimming.dims(&item.id)
        )
    }

    /// Does `change` to the item at `position`, if the place and the role offer it.
    fn state_change(&self, position: u64, change: StateChange) {
        let Some(item) = self.item_at(position) else {
            return;
        };
        let offered = self.offered(item_states::known(Some(item.sensitive)));
        let allowed = match change {
            StateChange::Trash => offered.trash,
            StateChange::Triage => offered.triage,
            StateChange::Restore => offered.restore,
            StateChange::DeleteForGood => offered.delete,
            StateChange::MarkSensitive => offered.mark_sensitive,
            StateChange::MarkNotSensitive => offered.mark_not_sensitive,
            StateChange::ReturnToInbox => false,
        };
        if allowed {
            let subject = Subject::new(item.id, item.title);
            if change == StateChange::DeleteForGood {
                (self.events.ask_delete)(subject);
            } else {
                (self.events.state_action)(change, subject);
            }
        }
    }

    /// How wide the window is: under 700 sp the count above the grid is shorter.
    pub fn set_width(&self, window: Width) {
        if self.window.replace(window) != window {
            self.show_row();
        }
    }

    /// Dims the grid while the search shown, or one waiting to be shown, is not good: the
    /// last result stays, dimmed.
    fn show_dim(&self, state: &GridState) {
        let unfinished = state
            .search
            .as_ref()
            .is_some_and(|search| search.check.state != QueryState::Good);
        if unfinished || self.dim_waiting.get() {
            self.view.add_css_class("dim-label");
        } else {
            self.view.remove_css_class("dim-label");
        }
    }

    /// What a search waiting to be shown asks of this page: its grid dimmed, and a
    /// mistake in its row. None of either with `None`.
    pub fn set_waiting(&self, dim: bool, line: Option<ResultLine>) {
        self.dim_waiting.set(dim);
        *self.line_override.borrow_mut() = line;
        if let Some(state) = self.state.borrow().as_ref() {
            self.show_dim(state);
        }
        self.show_row();
    }

    /// Whether the keyboard's focus is in the grid.
    pub fn holds_focus(&self) -> bool {
        selection::holds_focus(&self.view)
    }

    /// Shows the row again: the switch at its start may have appeared or gone.
    pub fn refresh_row(&self) {
        self.show_row();
    }

    /// Puts `widget` at the start of the row above a search's grid, taking it from where
    /// it was; none takes the one there away.
    pub fn set_row_start(&self, widget: Option<&gtk::Widget>) {
        self.row.set_start(widget);
    }

    /// The first tile shown, in the core's positions (the children and the items, with
    /// no filler): the position kept while it is not yet scrolled to.
    pub fn first_shown(&self) -> u64 {
        self.scroll_to.get().unwrap_or_else(|| {
            self.shown_range()
                .and_then(|(first, count)| {
                    self.list.spaced().core_range(first as u32, count as u32)
                })
                .map_or(0, |(first, _)| first)
        })
    }

    /// Lays the grid out at tile size `size`, keeping the tile at the top of the view in
    /// view, and the same one through further steps (`layout::tile_to_keep`).
    pub fn set_size(self: &Rc<Self>, size: TileSize) {
        if self.size.get() == size {
            return;
        }
        if self.scroll_to.get().is_none() {
            let value = self.scrolled.vadjustment().value();
            let keep = layout::tile_to_keep(self.held.get(), value, || self.first_shown());
            self.scroll_to.set(Some(keep));
        }
        self.sizing.set(true);
        self.size.set(size);
        self.lay_out();
    }

    /// The last state taken.
    pub fn state(&self) -> Option<GridState> {
        self.state.borrow().clone()
    }

    /// Orders the grid and shows it from its top.
    pub fn set_order(&self, order: GridOrder) -> Result<(), GridError> {
        self.grid.set_order(order)?;
        self.scroll_to.set(None);
        self.focus_to.set(None);
        self.sizing.set(false);
        self.held.set(None);
        // Before the scroll, whose arrival at the top would read the place again.
        self.changes.borrow_mut().clicked();
        self.pill.set_visible(false);
        self.scrolled.vadjustment().set_value(0.0);
        Ok(())
    }

    /// The tile the keyboard's focus is on, in the core's positions, if it is in the
    /// grid.
    pub fn focused(&self) -> Option<u64> {
        let focus = gtk::prelude::RootExt::focus(&self.view.root()?)?;
        if !focus.is_ancestor(&self.view) {
            return None;
        }
        tile::position_of(&focus)
    }

    /// Puts the tile's actions on the grid, for its menu.
    fn install_tile_actions(self: &Rc<Self>) {
        let group = gio::SimpleActionGroup::new();
        let weak = Rc::downgrade(self);
        let add = |name: &str, run: fn(&GridPage, &tile_menu::Target)| {
            let action = gio::SimpleAction::new(name, None);
            let weak = weak.clone();
            action.connect_activate(move |_, _| {
                if let Some(page) = weak.upgrade() {
                    let target = page.menu_for.borrow().clone();
                    if let Some(target) = target {
                        run(&page, &target);
                    }
                }
            });
            group.add_action(&action);
        };
        add("select", |page, target| {
            let at = target.position();
            if page.may_select() && page.item_at(at).is_some() && page.is_still_there(target) {
                page.select(at, at);
            }
        });
        add("open", |page, target| page.open_target(target, false));
        add("details", |page, target| page.open_target(target, true));
        add("copy", |page, target| page.item_action(Verb::Copy, target));
        add("open-with", |page, target| {
            page.item_action(Verb::OpenWith, target);
        });
        add("open-original", |page, target| {
            page.item_action(Verb::OpenOriginalWith, target);
        });
        for (action, change, asked) in [
            (
                &self.mark_sensitive,
                StateChange::MarkSensitive,
                StateChangeAsked::MarkSensitive,
            ),
            (
                &self.mark_not_sensitive,
                StateChange::MarkNotSensitive,
                StateChangeAsked::MarkNotSensitive,
            ),
            (&self.triage, StateChange::Triage, StateChangeAsked::Triage),
            (&self.trash, StateChange::Trash, StateChangeAsked::Trash),
            (
                &self.restore,
                StateChange::Restore,
                StateChangeAsked::Restore,
            ),
            (
                &self.delete,
                StateChange::DeleteForGood,
                StateChangeAsked::DeleteForGood,
            ),
        ] {
            let asked = Some(asked);
            let weak = weak.clone();
            action.connect_activate(move |_, _| {
                let Some(page) = weak.upgrade() else { return };
                let target = page.menu_for.borrow().clone();
                match target {
                    // Nothing once the mode has ended under the menu.
                    Some(tile_menu::Target::Selection { .. }) => page.selection_change(asked),
                    Some(target) if page.is_still_there(&target) => {
                        page.state_change(target.position(), change);
                    }
                    _ => {}
                }
            });
            group.add_action(action);
        }
        self.view
            .insert_action_group(tile_menu::GROUP, Some(&group));
    }

    /// Opens what the menu opened on, if it is still where it was.
    fn open_target(&self, target: &tile_menu::Target, details: bool) {
        if self.is_still_there(target) {
            self.open_with(target.position(), details);
        }
    }

    /// Whether what the menu opened on is still where it was.
    fn is_still_there(&self, target: &tile_menu::Target) -> bool {
        let tile = self.grid.tiles(target.position(), 1).pop();
        tile.is_some_and(|tile| target.is_still(&tile))
    }

    /// Asks the window to do `verb` to the item the menu opened on.
    fn item_action(&self, verb: Verb, target: &tile_menu::Target) {
        if let tile_menu::Target::Item { id, .. } = target
            && !self.dimming.dims(id)
        {
            (self.events.item_action)(verb, id.clone());
        }
    }

    /// Opens the menu of the tile under the keyboard's focus, at the tile.
    fn menu_at_focus(&self) {
        let Some(root) = self.view.root() else { return };
        let Some(focus) = gtk::prelude::RootExt::focus(&root) else {
            return;
        };
        if focus.is_ancestor(&self.view)
            && let Some((tile, position)) = tile::tile_of(&focus)
        {
            self.open_menu(&tile, position, None);
        }
    }

    /// Opens the menu of the tile at `position`: at the pointer, whose place in the
    /// tile's coordinates is `at`, or at the tile when the keyboard asked.
    fn open_menu(&self, tile: &gtk::Widget, position: u64, at: Option<(f64, f64)>) {
        if self.is_leaving(position) {
            return;
        }
        let Some(loaded) = self.grid.tiles(position, 1).pop() else {
            return;
        };
        let Some(mut target) = tile_menu::Target::of(position, &loaded) else {
            return;
        };
        // A selected tile's menu is the selection's.
        if matches!(target, tile_menu::Target::Item { .. })
            && !self.grid.selected_in(position, 1).is_empty()
        {
            target = tile_menu::Target::Selection { position };
        }
        // A folder's menu is Open alone, which a folder does not do while items are being
        // selected.
        let selecting = self.selecting.on.get();
        if selecting && matches!(target, tile_menu::Target::Folder { .. }) {
            return;
        }
        self.offer();
        let model = match target {
            tile_menu::Target::Item { .. } => {
                let (has_original, sensitive) = match &loaded {
                    Tile::Item { item } => (item.has_original, Some(item.sensitive)),
                    _ => (false, None),
                };
                let offered = self.offered(item_states::known(sensitive));
                tile_menu::item(offered, has_original, self.may_select())
            }
            tile_menu::Target::Selection { .. } => {
                let menu = tile_menu::selection(self.offered(self.selected_known()));
                if menu.n_items() == 0 {
                    return;
                }
                menu
            }
            tile_menu::Target::Folder { .. } => self.folder_menu.clone(),
        };
        let rect = match at {
            Some((x, y)) => tile
                .compute_point(&self.view, &gtk::graphene::Point::new(x as f32, y as f32))
                .map(|point| gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1)),
            None => tile.compute_bounds(&self.view).map(|bounds| {
                gdk::Rectangle::new(
                    bounds.x() as i32,
                    bounds.y() as i32,
                    bounds.width() as i32,
                    bounds.height() as i32,
                )
            }),
        };
        let Some(rect) = rect else { return };
        *self.menu_for.borrow_mut() = Some(target);
        self.menu.set_menu_model(Some(&model));
        self.menu.set_pointing_to(Some(&rect));
        // A menu popped up in the turn its model was set in is given a height without its
        // last row, and keeps it: seen on Wayland and X11, 2026-12-23.
        let menu = self.menu.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(menu) = menu.upgrade()
                && menu.parent().is_some()
            {
                menu.popup();
            }
        });
    }

    /// The positions a page moves by: the rows on screen, less the one that stays.
    fn page_step(&self) -> i64 {
        let columns = i64::from(self.columns.get());
        let rows = (self.scrolled.vadjustment().page_size() / self.row_height()) as i64;
        (rows - 1).max(1) * columns
    }

    /// Moves the focus by `step` list positions when that lands on a filler, which GTK
    /// leaves the focus in front of; whether it did.
    fn step_over_fillers(&self, step: i64) -> bool {
        let spaced = self.list.spaced();
        let Some(core) = self.focused() else {
            return false;
        };
        let columns = self.columns.get();
        let Some(target) = spaced.across_filler(spaced.to_list(core), step, columns) else {
            return false;
        };
        self.view
            .scroll_to(target, gtk::ListScrollFlags::FOCUS, None);
        true
    }

    /// Opens the tile at `position` of the core's: a folder goes into its place; an item
    /// into the viewer. A press on a page just made, by the first click of a
    /// double-click, is not one.
    fn open(&self, position: u64) {
        self.open_with(position, false);
    }

    /// Opens the tile at `position`; an item with its details shown when `details`.
    fn open_with(&self, position: u64, details: bool) {
        if Instant::now() < self.guarded_until || self.is_leaving(position) {
            return;
        }
        match self.grid.tiles(position, 1).pop() {
            Some(Tile::Child { child }) => (self.events.open_child)(child),
            Some(Tile::Item { .. }) => (self.events.open_item)(self.grid.open(position), details),
            _ => {}
        }
    }

    /// Scrolls to the tile at `position` of the core's and puts the focus on it: coming
    /// back from the viewer.
    pub fn reveal(&self, position: u64) {
        let list = self.list.spaced().to_list(position);
        self.view.scroll_to(list, gtk::ListScrollFlags::FOCUS, None);
    }

    /// Takes a state of the grid. A new `tiles_version` refreshes the tiles' objects,
    /// and only a tile whose item or thumbnail changed asks for its thumbnail again.
    fn take(self: &Rc<Self>, state: GridState) {
        let focused = self.focused();
        // Before the tiles are filled, which the run dims by.
        let run = item_states::run_of(&state, self.run());
        let run_changed = self.dimming.run.replace(run) != run;
        let shows = Some(Shows::of(state.place, state.search.as_ref()));
        let shows_changed =
            *self.dimming.shows.borrow() != shows && !self.dimming.selections.borrow().is_empty();
        self.dimming.shows.replace(shows);
        self.list.update(&state);
        self.prune_leaving();
        if run_changed {
            self.offer();
        }
        if run_changed || shows_changed {
            self.list.refill();
        }
        // The list got shorter than the tile the focus was on: the focus goes to the
        // last one.
        let spaced = self.list.spaced();
        let focused = focused.map(|core| spaced.to_list(core));
        if let Some(last) = focus_past_end(focused, spaced.n_items()) {
            self.view.scroll_to(last, gtk::ListScrollFlags::FOCUS, None);
        }
        let loading = state.status == GridStatus::Loading;
        if !loading {
            if let Some(timer) = self.counting.borrow_mut().take() {
                timer.remove();
            }
            self.counting_long.set(false);
        } else if self.counting.borrow().is_none() && !self.counting_long.get() {
            let page = Rc::downgrade(self);
            let timer = glib::timeout_add_local_once(COUNTING_SHOWN_AFTER, move || {
                if let Some(page) = page.upgrade() {
                    page.counting.borrow_mut().take();
                    page.counting_long.set(true);
                    page.draw();
                }
            });
            *self.counting.borrow_mut() = Some(timer);
        }
        // Other tiles: what a change of size held is none of them.
        let search = |state: &GridState| {
            let search = state.search.as_ref()?;
            Some((search.text.clone(), search.everywhere, search.answer))
        };
        if self.state.borrow().as_ref().and_then(search) != search(&state) {
            self.held.set(None);
        }
        self.show_dim(&state);
        *self.status.borrow_mut() = state.status.clone();
        let may_have_changed = state.may_have_changed;
        *self.state.borrow_mut() = Some(state.clone());
        self.offer_selecting();
        self.follow_selection();
        self.draw();
        self.show_row();
        // At its top a grid that may have changed reads again at once; scrolled down
        // (or with a kept position still to scroll to) it shows the pill.
        let at_top = self.at_top();
        let change = self.changes.borrow_mut().take(may_have_changed, at_top);
        match change {
            Change::Reload => {
                self.pill.set_visible(false);
                self.reload();
            }
            Change::Pill => self.pill.set_visible(true),
            Change::Clear => self.pill.set_visible(false),
            Change::Nothing => {}
        }
        self.queue_scroll();
        self.show_shown();
        (self.events.state)(&state);
    }

    /// Shows the row above the grid for the last state: the path and the count, once the
    /// place is read.
    fn show_row(&self) {
        let state = self.state.borrow();
        let Some(state) = &*state else { return };
        if let Some(line) = &*self.line_override.borrow() {
            self.set_row_end(End::None);
            self.row.set_visible(true);
            self.row.set_line(Some(line.clone()));
            return;
        }
        if state.search.is_some() {
            self.set_row_end(End::None);
            self.row.set_visible(true);
            self.row
                .set_line(Some(search::result_line(state, self.window.get())));
            return;
        }
        self.row.set_line(None);
        let has_row = matches!(
            state.place,
            Place::Tags | Place::Tag { .. } | Place::Collection { .. } | Place::Trash
        );
        let read = matches!(state.place, Place::Tags | Place::Trash) || state.name.is_some();
        self.row.set_count_leads(count_leads(state.place));
        self.set_row_end(if state.place == Place::Trash {
            let empty = place_row::trash_is_empty(state.item_count, state.unseen);
            place_row::trash_end(&self.emptying.get(), self.abilities.get(), empty)
        } else {
            End::None
        });
        // A place with no row of its own still has one while it holds the scope switch.
        self.row
            .set_visible((has_row && read) || self.row.has_visible_start());
        if has_row && read {
            self.row.set(
                path_parts(state.place, state.name.as_deref(), &state.path),
                count_text(
                    state.place,
                    state.children_count,
                    state.item_count,
                    state.unseen,
                    self.window.get() != Width::Wide,
                ),
            );
        }
    }

    /// The question "Empty Trash…" asked has closed: the button it was asked from may
    /// have gone meanwhile, and with it where the focus goes back to.
    pub fn empty_question_closed(&self) {
        if !self.row.has_empty_button() {
            self.view.grab_focus();
        }
    }

    fn set_row_end(&self, end: End) {
        // The keyboard is not left nowhere by the button's going.
        if self.row.set_end(end) {
            self.view.grab_focus();
        }
    }

    /// Shows the page of the grid's state.
    fn draw(&self) {
        let kind = self
            .state
            .borrow()
            .as_ref()
            .map_or(PageKind::All, PageKind::of);
        let page = page_for(
            &self.status.borrow(),
            &kind,
            self.can_add.get(),
            self.counting_long.get(),
        );
        let name = match page {
            Page::Grid => GRID,
            Page::Counting => COUNTING,
            Page::EmptyLibrary => EMPTY_LIBRARY,
            Page::NothingHereYet => NOTHING_HERE_YET,
            Page::EmptyInbox => EMPTY_INBOX,
            Page::EmptyTrash => EMPTY_TRASH,
            Page::HiddenTrash => HIDDEN_TRASH,
            Page::EmptyCollection { name } => {
                self.empty_collection
                    .set_description(Some(&strings::grid_empty_collection_body(&name)));
                EMPTY_COLLECTION
            }
            Page::EmptyCollectionReadOnly => {
                self.empty_collection.set_description(None);
                EMPTY_COLLECTION
            }
            Page::EmptySmartCollection => EMPTY_SMART_COLLECTION,
            Page::NoItems { tag } => {
                self.no_items
                    .set_description(Some(&strings::grid_no_items_body(&tag)));
                NO_ITEMS
            }
            Page::NoTags => NO_TAGS,
            Page::NoMatches {
                place,
                inbox,
                scoped,
            } => {
                let body = match (scoped, inbox, place) {
                    (true, true, _) => strings::search_no_results_in_inbox().to_owned(),
                    (true, false, Some(place)) => strings::search_no_results_in(&place),
                    _ => strings::search_no_results_everywhere().to_owned(),
                };
                self.no_matches.set_description(Some(&body));
                self.everywhere.set_visible(scoped);
                NO_MATCHES
            }
            Page::Failed { reason, can_retry } => {
                self.failed.set_description(Some(reason));
                self.try_again.set_visible(can_retry);
                FAILED
            }
        };
        self.stack.set_visible_child_name(name);
    }

    /// Lays the grid out again once the width has settled.
    fn queue_layout(self: &Rc<Self>) {
        if self.layout_queued.replace(true) {
            return;
        }
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(page) = page.upgrade() {
                page.layout_queued.set(false);
                page.lay_out();
            }
        });
    }

    /// The columns, margins and tile side for the present width.
    fn lay_out(self: &Rc<Self>) {
        let Widths { grid, full } = self.width();
        self.lay_out_at(grid, full);
    }

    /// Lays the grid out as soon as a frame's layout has given it another width, ahead of
    /// the frame's drawing: the pane beside it slides, and every step keeps the rows.
    fn follow_layout(self: &Rc<Self>) {
        self.unfollow_layout();
        let Some(clock) = self.scrolled.frame_clock() else {
            return;
        };
        let page = Rc::downgrade(self);
        let handler = clock.connect_closure(
            "layout",
            // After GTK's own layout, which has given the grid its width.
            true,
            glib::closure_local!(move |_: gdk::FrameClock| {
                let Some(page) = page.upgrade() else {
                    return;
                };
                let sliding = page.sliding();
                // A fling would go on in the old rows' height.
                if !page.sliding.replace(sliding) && sliding {
                    page.stop_fling();
                }
                if page.scrolled.width() != page.laid_width.get() {
                    page.lay_out();
                }
                if !sliding {
                    page.follow_focus.set(false);
                }
            }),
        );
        *self.after_layout.borrow_mut() = Some((clock, handler));
        self.follow_the_focus();
    }

    /// Notes that the focus has been put on a tile, by a key or by the window.
    fn follow_the_focus(self: &Rc<Self>) {
        let Some(window) = (self.scrolled.root()).and_downcast::<gtk::Window>() else {
            return;
        };
        let page = Rc::downgrade(self);
        let handler = window.connect_focus_widget_notify(move |window| {
            if let Some(page) = page.upgrade()
                && let Some(focus) = GtkWindowExt::focus(window)
                && focus.is_ancestor(&page.view)
            {
                page.follow_focus.set(true);
                // So that a layout comes to end it, with the pane in place.
                page.view.queue_allocate();
            }
        });
        *self.focus_followed.borrow_mut() = Some((window, handler));
    }

    /// Whether the details pane beside the grid is on its way in or out: the grid is not
    /// yet as wide as it will be.
    fn sliding(&self) -> bool {
        let Some(split) = (self.scrolled)
            .ancestor(adw::OverlaySplitView::static_type())
            .and_downcast::<adw::OverlaySplitView>()
        else {
            return false;
        };
        let beside = if split.shows_sidebar() && !split.is_collapsed() {
            split.sidebar().map_or(0, |pane| pane.width())
        } else {
            0
        };
        let Widths { grid, full } = self.width();
        grid != full - beside
    }

    /// Stops the scroll that goes on after a finger has left it.
    fn stop_fling(&self) {
        // Turning kinetic scrolling off is what cancels it.
        if self.scrolled.is_kinetic_scrolling() {
            self.scrolled.set_kinetic_scrolling(false);
            self.scrolled.set_kinetic_scrolling(true);
        }
    }

    fn unfollow_layout(&self) {
        if let Some((clock, handler)) = self.after_layout.take() {
            clock.disconnect(handler);
        }
        if let Some((window, handler)) = self.focus_followed.take() {
            window.disconnect(handler);
        }
    }

    /// The grid's rows.
    fn rows(&self) -> u64 {
        u64::from(self.list.spaced().n_items()).div_ceil(u64::from(self.columns.get().max(1)))
    }

    /// Takes the scroll position for the one to keep, unless it is the one last set to
    /// keep it, or GTK's own while the width it is laid out for is another.
    fn note_anchor(&self) {
        let adjustment = self.scrolled.vadjustment();
        let value = adjustment.value();
        if self.scrolled.width() == self.laid_width.get()
            && layout::scrolled(value, self.anchor.get().1)
        {
            self.take_anchor();
        }
    }

    /// Takes the position the view stands at for the one to keep.
    fn take_anchor(&self) {
        let adjustment = self.scrolled.vadjustment();
        // The view sets whole pixels, after it has said the value it cuts to one.
        let value = adjustment.value().floor();
        let above = layout::rows_above(value, adjustment.upper(), self.rows());
        self.anchor.set((above, value));
    }

    /// Scrolls so that the row at the top stays there, by the same part of it, unless the
    /// focus was put on a tile during the slide, which is then in view.
    fn keep_anchor(&self) {
        let adjustment = self.scrolled.vadjustment();
        let mut above = self.anchor.get().0;
        let (upper, page, rows) = (adjustment.upper(), adjustment.page_size(), self.rows());
        let mut value = layout::scroll_to_rows(above, upper, page, rows);
        if self.follow_focus.get()
            && let Some(position) = self.focused()
        {
            let list = self.list.spaced().to_list(position);
            let row = u64::from(list / self.columns.get().max(1));
            let shown = layout::keep_row_in_view(value, row, upper, page, rows);
            if shown != value {
                (above, value) = (layout::rows_above(shown, upper, rows), shown);
            }
        }
        // A whole pixel, as the view would cut it to one.
        let value = value.round();
        // Noted before it is set, so that the change it makes is not taken for another.
        self.anchor.set((above, value));
        adjustment.set_value(value);
    }

    /// The same for a grid `width` wide that is `full` wide with nothing beside it, none
    /// if `width` is not above 0.
    fn lay_out_at(self: &Rc<Self>, width: i32, full: i32) {
        if width <= 0 {
            return;
        }
        let was = self.laid_width.replace(width);
        let was_full = self.laid_full.replace(full);
        self.held
            .set(layout::held_at_width(self.held.get(), was, width));
        let scale = gtk::Settings::default().map_or(1.0, |settings| text_scale(&settings));
        let fit = layout::fit(width, full, self.size.get(), scale);
        let (margin, columns) = (fit.margin, fit.columns);
        // Whether the width changed and left the rows as they were, and whether that was
        // only what is beside the grid coming, going or moving.
        let same_rows = was != width && self.columns.get() == columns;
        let slid = same_rows && was_full == full;
        let narrow = margin < layout::margin(i32::MAX, scale);
        if narrow {
            self.view.add_css_class("narrow");
        } else {
            self.view.remove_css_class("narrow");
        }
        self.row.set_narrow(narrow);
        self.side.set(fit.side);
        self.full_side.set(fit.full_side);
        let folder = layout::folder_fit(fit.side, scale);
        let refit = self.folder_fit.replace(Some(folder)) != Some(folder);
        // The fillers after the folder tiles follow the columns.
        self.list.set_columns(columns);
        if self.columns.replace(columns) != columns || self.view.max_columns() != columns {
            self.view.set_max_columns(columns);
        }
        // The bound tiles change to the thumbnails of the new size, and the folders'
        // to what they now have room for.
        let thumbnail = layout::thumbnail_for(fit.full_side, self.view.scale_factor());
        let resized = self
            .thumbnail
            .replace(Some(thumbnail))
            .is_some_and(|was| was != thumbnail);
        if resized || refit {
            self.list.refill();
        }
        self.laid_out.set(true);
        self.scrolled.set_opacity(1.0);
        if self.scroll_to.get().is_none() {
            if slid {
                self.keep_anchor();
            } else if same_rows {
                // The window's own change of width, where GTK has placed the view: the
                // change of value it made was passed over.
                self.take_anchor();
            }
        }
        self.queue_scroll();
        self.show_shown();
    }

    /// A row's height: a tile and the space around it.
    fn row_height(&self) -> f64 {
        f64::from(self.side.get() + GAP)
    }

    /// The list's positions on screen, `(first, count)`, from the scroll position.
    fn shown_range(&self) -> Option<(u64, u64)> {
        let adjustment = self.scrolled.vadjustment();
        shown_range(
            u64::from(self.list.spaced().n_items()),
            u64::from(self.columns.get()),
            self.row_height(),
            adjustment.value(),
            adjustment.page_size(),
        )
    }

    /// Tells the core which tiles are on screen, so that their pages are read first,
    /// and the loader, so that their thumbnails are: the core's positions, with no
    /// filler.
    fn show_shown(&self) {
        let shown = self
            .shown_range()
            .and_then(|(first, count)| self.list.spaced().core_range(first as u32, count as u32));
        if let Some((first, count)) = shown {
            self.list.show(first, count);
        }
        self.loader.show(shown);
    }

    /// Tries to scroll to the position kept, in an idle: the adjustment changes during
    /// the view's allocation, which would set its value back.
    fn queue_scroll(self: &Rc<Self>) {
        if self.scroll_to.get().is_none() {
            return;
        }
        let page = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(page) = page.upgrade() {
                page.try_scroll();
            }
        });
    }

    /// Scrolls to the position kept, once the count is known and the grid laid out for
    /// it, then puts the focus back on the tile it was on.
    fn try_scroll(&self) {
        let Some(kept) = self.scroll_to.get() else {
            return;
        };
        let spaced = self.list.spaced();
        let adjustment = self.scrolled.vadjustment();
        let laid = Laid {
            count: u64::from(spaced.n_items()),
            columns: u64::from(self.columns.get()),
            row: self.row_height(),
            upper: adjustment.upper(),
            page: adjustment.page_size(),
            laid_out: self.laid_out.get(),
        };
        let empty = matches!(*self.status.borrow(), GridStatus::Empty { .. });
        // Where the view ends up: at its top when the whole grid is seen.
        let value = match restore(u64::from(spaced.to_list(kept)), laid, empty) {
            Restore::Wait => return,
            Restore::Done => 0.0,
            Restore::To(value) => {
                adjustment.set_value(value);
                adjustment.value()
            }
        };
        if self.sizing.replace(false) {
            self.held.set(Some((kept, value)));
        }
        self.scroll_to.set(None);
        // A restore that ends at the top (the grid fits, or the kept place was the top)
        // with the pill shown, which the places changing meanwhile put up: scrolling
        // there changes no value, so it is the place's reading again that is owed here.
        if adjustment.value() <= 0.0 && self.changes.borrow_mut().reached_top() {
            self.pill.set_visible(false);
            self.reload();
        }
        if let Some(core) = self.focus_to.take() {
            let (view, list) = (self.view.clone(), spaced.to_list(core));
            glib::idle_add_local_once(move || {
                view.scroll_to(list, gtk::ListScrollFlags::FOCUS, None);
            });
        }
    }
}

impl Drop for GridPage {
    fn drop(&mut self) {
        self.unfollow_layout();
        self.menu.unparent();
        self.grid.unwatch(self.watch);
        if let Some(timer) = self.counting.borrow_mut().take() {
            timer.remove();
        }
        if let (Some(handler), Some(settings)) =
            (self.xft_dpi.borrow_mut().take(), gtk::Settings::default())
        {
            settings.disconnect(handler);
        }
    }
}

/// A status page with an icon, a title and a body.
fn status_page(icon: &str, title: &str, body: &str) -> adw::StatusPage {
    adw::StatusPage::builder()
        .icon_name(icon)
        .title(title)
        .description(body)
        .build()
}

/// Where the device is, in minutes east of UTC.
pub fn utc_offset_minutes() -> i32 {
    glib::DateTime::now_local()
        .map(|now| now.utc_offset().as_minutes() as i32)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(reason: GridFailure, can_retry: bool) -> GridStatus {
        GridStatus::Failed { reason, can_retry }
    }

    fn collection(smart: bool) -> PageKind {
        PageKind::Collection {
            smart,
            name: "Hands".to_owned(),
        }
    }

    fn tag() -> PageKind {
        PageKind::Tag {
            name: "sketch".to_owned(),
        }
    }

    #[test]
    fn each_status_has_its_page() {
        let empty = |kind| GridStatus::Empty { kind };
        let yes = Some(true);
        let all = PageKind::All;
        assert_eq!(page_for(&GridStatus::Loading, &all, yes, false), Page::Grid);
        assert_eq!(
            page_for(&GridStatus::Loading, &all, yes, true),
            Page::Counting
        );
        assert_eq!(page_for(&GridStatus::Ready, &all, yes, true), Page::Grid);
        assert_eq!(
            page_for(&empty(EmptyKind::Library), &all, yes, false),
            Page::EmptyLibrary
        );
        assert_eq!(
            page_for(&empty(EmptyKind::Library), &all, Some(false), false),
            Page::NothingHereYet
        );
        assert_eq!(
            page_for(&empty(EmptyKind::Place), &PageKind::Inbox, yes, false),
            Page::EmptyInbox
        );
        assert_eq!(
            page_for(&failed(GridFailure::NoAnswer, true), &all, yes, false),
            Page::Failed {
                reason: "The library did not answer",
                can_retry: true
            }
        );
        assert_eq!(
            page_for(&failed(GridFailure::NotAllowed, false), &all, yes, false),
            Page::Failed {
                reason: "This library does not let you see this place",
                can_retry: false
            }
        );
    }

    #[test]
    fn each_empty_place_has_its_page() {
        let nothing = GridStatus::Empty {
            kind: EmptyKind::Place,
        };
        let page = |kind: &PageKind, can_add| page_for(&nothing, kind, can_add, false);
        assert_eq!(
            page(&collection(false), Some(true)),
            Page::EmptyCollection {
                name: "Hands".to_owned()
            }
        );
        // A role that cannot add has the title alone.
        assert_eq!(
            page(&collection(false), Some(false)),
            Page::EmptyCollectionReadOnly
        );
        // Which of the two waits for the role.
        assert_eq!(page(&collection(false), None), Page::Grid);
        // A smart collection fills itself: the same for every role.
        for can_add in [Some(true), Some(false), None] {
            assert_eq!(page(&collection(true), can_add), Page::EmptySmartCollection);
            assert_eq!(
                page(&tag(), can_add),
                Page::NoItems {
                    tag: "sketch".to_owned()
                }
            );
            assert_eq!(page(&PageKind::Tags, can_add), Page::NoTags);
            assert_eq!(
                page(&PageKind::Trash { unseen: false }, can_add),
                Page::EmptyTrash
            );
        }
    }

    #[test]
    fn a_search_that_matches_nothing_has_its_page() {
        let none = |scoped| GridStatus::Empty {
            kind: EmptyKind::NoMatches { scoped },
        };
        assert_eq!(
            page_for(&none(true), &collection(false), None, false),
            Page::NoMatches {
                place: Some("Hands".to_owned()),
                inbox: false,
                scoped: true,
            }
        );
        assert_eq!(
            page_for(&none(true), &PageKind::Inbox, None, false),
            Page::NoMatches {
                place: None,
                inbox: true,
                scoped: true,
            }
        );
        assert_eq!(
            page_for(&none(false), &PageKind::All, None, false),
            Page::NoMatches {
                place: None,
                inbox: false,
                scoped: false,
            }
        );
    }

    #[test]
    fn the_kind_of_a_page_follows_the_state() {
        use hoard_core::shell::Place;
        let mut state = GridState {
            place: Place::Collection { id: 1 },
            name: Some("Hands".to_owned()),
            path: vec![],
            collection_kind: Some(ShellCollectionKind::Smart),
            children_count: None,
            item_count: None,
            status: GridStatus::Loading,
            order: None,
            default_order: None,
            sortable: vec![],
            own_order: false,
            trashed_order: false,
            may_have_changed: false,
            refreshing: false,
            tiles_version: 0,
            searchable: true,
            scoped_search: false,
            search: None,
            selection: None,
            unseen: false,
        };
        assert_eq!(PageKind::of(&state), collection(true));
        assert!(selection::has_selectable_tiles(&state));
        state.collection_kind = Some(ShellCollectionKind::Regular);
        assert_eq!(PageKind::of(&state), collection(false));
        state.name = None;
        assert_eq!(
            PageKind::of(&state),
            PageKind::Collection {
                smart: false,
                name: String::new()
            }
        );
        state.place = Place::Tag { id: 2 };
        state.name = Some("sketch".to_owned());
        assert_eq!(PageKind::of(&state), tag());
        state.place = Place::Tags;
        assert_eq!(PageKind::of(&state), PageKind::Tags);
        // Everything in a place with no items is nothing to select.
        assert!(!selection::has_items(&state));
        state.item_count = Some(0);
        assert!(!selection::has_items(&state));
        state.item_count = Some(3);
        assert!(selection::has_items(&state));
        // The tiles of Tags are folders, until a search begun there shows items.
        assert!(!selection::has_selectable_tiles(&state));
        state.place = Place::Inbox;
        assert_eq!(PageKind::of(&state), PageKind::Inbox);
        state.place = Place::All;
        assert_eq!(PageKind::of(&state), PageKind::All);
        state.place = Place::Trash;
        assert_eq!(PageKind::of(&state), PageKind::Trash { unseen: false });
        state.unseen = true;
        assert_eq!(PageKind::of(&state), PageKind::Trash { unseen: true });
        assert_eq!(
            page_for(
                &GridStatus::Empty {
                    kind: EmptyKind::Place
                },
                &PageKind::of(&state),
                None,
                false
            ),
            Page::HiddenTrash
        );
    }

    #[test]
    fn the_empty_library_waits_for_the_role_to_say_which_page() {
        let empty = GridStatus::Empty {
            kind: EmptyKind::Library,
        };
        assert_eq!(page_for(&empty, &PageKind::All, None, false), Page::Grid);
        // The Inbox's page is the same for every role.
        let inbox = GridStatus::Empty {
            kind: EmptyKind::Place,
        };
        assert_eq!(
            page_for(&inbox, &PageKind::Inbox, None, false),
            Page::EmptyInbox
        );
    }

    #[test]
    fn the_tiles_shown_follow_the_scroll() {
        // 7 columns of 204 px rows, 600 px seen.
        assert_eq!(shown_range(1000, 7, 204.0, 0.0, 600.0), Some((0, 21)));
        // Scrolled half a row: the first row is still partly seen.
        assert_eq!(shown_range(1000, 7, 204.0, 102.0, 600.0), Some((0, 28)));
        assert_eq!(shown_range(1000, 7, 204.0, 2040.0, 600.0), Some((70, 21)));
        // The last row, short.
        assert_eq!(shown_range(10, 7, 204.0, 0.0, 600.0), Some((0, 10)));
        // Overscrolled past the top.
        assert_eq!(shown_range(10, 7, 204.0, -40.0, 600.0), Some((0, 10)));
        assert_eq!(shown_range(0, 7, 204.0, 0.0, 600.0), None);
        assert_eq!(shown_range(10, 7, 0.0, 0.0, 600.0), None);
    }

    fn laid(count: u64, upper: f64) -> Laid {
        Laid {
            count,
            columns: 7,
            row: 204.0,
            upper,
            page: 600.0,
            laid_out: true,
        }
    }

    /// A grid of `count` tiles in a view 600 high, as the page changes its size.
    struct Sizes {
        count: u64,
        width: i32,
        size: TileSize,
        value: f64,
        held: Option<(u64, f64)>,
    }

    impl Sizes {
        /// At Medium, 1100 wide, the row of tile `top` at the top of the view.
        fn new(count: u64, top: u64) -> Sizes {
            let mut grid = Sizes {
                count,
                width: 1100,
                size: TileSize::Medium,
                value: 0.0,
                held: None,
            };
            let end = (grid.height() - 600.0).max(0.0);
            grid.value = ((top / grid.columns()) as f64 * grid.row()).min(end);
            grid
        }

        fn columns(&self) -> u64 {
            u64::from(layout::columns(self.width, self.size))
        }

        fn row(&self) -> f64 {
            f64::from((self.width + GAP) / layout::columns(self.width, self.size) as i32)
        }

        fn height(&self) -> f64 {
            self.count.div_ceil(self.columns()) as f64 * self.row()
        }

        fn first_shown(&self) -> u64 {
            let range = shown_range(self.count, self.columns(), self.row(), self.value, 600.0);
            range.expect("tiles shown").0
        }

        fn size(&mut self, size: TileSize) {
            let keep = layout::tile_to_keep(self.held, self.value, || self.first_shown());
            self.size = size;
            let laid = Laid {
                columns: self.columns(),
                row: self.row(),
                ..laid(self.count, self.height())
            };
            self.value = match restore(keep, laid, false) {
                Restore::To(value) => value,
                Restore::Done => 0.0,
                Restore::Wait => panic!("no scroll to {keep}"),
            };
            self.held = Some((keep, self.value));
        }

        /// The person scrolls to `value`.
        fn scroll(&mut self, value: f64) {
            self.value = value;
            self.held = layout::still_held(self.held, value);
        }

        fn widen(&mut self, width: i32) {
            self.held = layout::held_at_width(self.held, self.width, width);
            self.width = width;
        }
    }

    #[test]
    fn sizes_one_way_and_back_end_where_they_began() {
        use TileSize::*;
        for run in [
            &[Large, ExtraLarge, Large, Medium][..],
            &[Small, ExtraLarge, Small, Large, Small, Medium],
        ] {
            // Tile 49 starts a row of 5 in this view at Medium, or is in it.
            let mut grid = Sizes::new(1000, 49);
            let start = grid.value;
            run.iter().for_each(|&size| grid.size(size));
            assert_eq!(grid.value, start);
        }
    }

    #[test]
    fn scrolling_away_and_back_keeps_the_tile_then_at_the_top() {
        let mut grid = Sizes::new(1000, 999);
        grid.size(TileSize::ExtraLarge);
        grid.scroll(grid.height() - 600.0);
        grid.size(TileSize::Large);
        let end = grid.value;
        grid.scroll(end - 2000.0);
        grid.scroll(end);
        let top = grid.first_shown();
        grid.size(TileSize::ExtraLarge);
        assert_eq!(grid.held.map(|held| held.0), Some(top));
    }

    #[test]
    fn a_grid_that_fits_holds_its_tile_until_the_width_changes() {
        let mut grid = Sizes::new(30, 6);
        let start = grid.value;
        grid.size(TileSize::Small);
        assert_eq!(grid.value, 0.0);
        grid.size(TileSize::Medium);
        assert_eq!(grid.value, start);
        // Narrowed while it fits, it stops fitting, still at 0.
        grid.size(TileSize::Small);
        grid.widen(500);
        grid.size(TileSize::Medium);
        assert_eq!(grid.value, 0.0);
    }

    #[test]
    fn the_kept_position_is_scrolled_to_once_the_view_is_laid_out_for_the_count() {
        // 1000 tiles in 7 columns: 143 rows.
        let height = 143.0 * 204.0;
        assert_eq!(
            restore(130, laid(1000, height), false),
            Restore::To(18.0 * 204.0)
        );
        // The view not yet as tall as the rows.
        assert_eq!(restore(130, laid(1000, 600.0), false), Restore::Wait);
        let unlaid = Laid {
            laid_out: false,
            ..laid(1000, height)
        };
        assert_eq!(restore(130, unlaid, false), Restore::Wait);
        // Near the end: no further than the last page.
        assert_eq!(
            restore(999, laid(1000, height), false),
            Restore::To(height - 600.0)
        );
        // Past the end, after items went.
        assert_eq!(
            restore(5000, laid(1000, height), false),
            Restore::To(height - 600.0)
        );
    }

    #[test]
    fn a_grid_that_fits_in_the_view_drops_the_kept_position() {
        // 2 rows in 600 px: the view is the page's height, never the rows'.
        assert_eq!(restore(10, laid(14, 600.0), false), Restore::Done);
    }

    #[test]
    fn the_kept_position_waits_for_the_count_unless_the_grid_is_empty() {
        // Loading, or failed: Try Again restores it.
        assert_eq!(restore(130, laid(0, 600.0), false), Restore::Wait);
        assert_eq!(restore(130, laid(0, 600.0), true), Restore::Done);
    }

    #[test]
    fn a_backlog_of_changes_reloads_once() {
        let mut changes = Changes::default();
        assert_eq!(changes.take(true, true), Change::Reload);
        // States queued before the reload still say so.
        assert_eq!(changes.take(true, true), Change::Nothing);
        assert_eq!(changes.take(true, true), Change::Nothing);
        // The reload's own state clears the flag; a later change reloads again.
        assert_eq!(changes.take(false, true), Change::Nothing);
        assert_eq!(changes.take(true, true), Change::Reload);
    }

    #[test]
    fn a_change_shows_the_pill_while_the_grid_is_scrolled_down() {
        let mut changes = Changes::default();
        assert_eq!(changes.take(true, false), Change::Pill);
        assert_eq!(changes.take(true, false), Change::Pill);
        // A state without the flag: the grid was reloaded, and the pill goes, once.
        assert_eq!(changes.take(false, false), Change::Clear);
        assert_eq!(changes.take(false, false), Change::Nothing);
        // Back at the top, the next state that says so reloads.
        assert_eq!(changes.take(true, false), Change::Pill);
        assert_eq!(changes.take(true, true), Change::Reload);
    }

    #[test]
    fn reaching_the_top_with_the_pill_shown_reloads_quietly_once() {
        let mut changes = Changes::default();
        // No pill: nothing to reload for.
        assert!(!changes.reached_top());
        assert_eq!(changes.take(true, false), Change::Pill);
        assert!(changes.reached_top());
        // The states queued before the reload do not show the pill again, and the
        // reload's own clears it.
        assert_eq!(changes.take(true, false), Change::Nothing);
        assert!(!changes.reached_top());
        assert_eq!(changes.take(false, true), Change::Clear);
        assert_eq!(changes.take(true, false), Change::Pill);
    }

    #[test]
    fn a_restore_that_ends_at_the_top_reloads_a_pill_put_up_meanwhile() {
        let mut changes = Changes::default();
        // The kept position is still to scroll to, so the place says so with the pill.
        assert_eq!(changes.take(true, false), Change::Pill);
        assert_eq!(changes.take(true, false), Change::Pill);
        // The restore ends at the top: reload once, the pill going with the reload's
        // state, and nothing reloads twice.
        assert!(changes.reached_top());
        assert!(!changes.reached_top());
        assert_eq!(changes.take(true, false), Change::Nothing);
        assert_eq!(changes.take(false, true), Change::Clear);
        // A restore that ends at the top with no pill reloads nothing.
        assert!(!changes.reached_top());
    }

    #[test]
    fn the_focus_past_a_shortened_list_goes_to_the_last_tile() {
        assert_eq!(focus_past_end(Some(9), 9), Some(8));
        assert_eq!(focus_past_end(Some(12), 9), Some(8));
        assert_eq!(focus_past_end(Some(8), 9), None);
        assert_eq!(focus_past_end(Some(0), 0), None);
        assert_eq!(focus_past_end(None, 9), None);
    }

    #[test]
    fn a_range_given_up_is_told_once() {
        let at = |version, range_lost| Followed {
            versions: Some((version, 1)),
            range_lost,
        };
        assert!(at(2, true).lost_a_range(at(1, false)));
        // The states after it still say so.
        assert!(!at(2, true).lost_a_range(at(2, true)));
        assert!(!at(3, false).lost_a_range(at(2, true)));
        // Another range given up later.
        assert!(at(4, true).lost_a_range(at(3, false)));
        assert!(!Followed::default().lost_a_range(at(2, true)));
    }

    #[test]
    fn the_view_asks_again_when_the_selection_or_its_tiles_change() {
        let at = |version, tiles| Followed {
            versions: Some((version, tiles)),
            range_lost: false,
        };
        assert!(at(2, 1).asks_again(at(1, 1)));
        assert!(at(1, 2).asks_again(at(1, 1)));
        assert!(!at(1, 1).asks_again(at(1, 1)));
        // The mode begins, and ends.
        assert!(at(0, 1).asks_again(Followed::default()));
        assert!(Followed::default().asks_again(at(1, 1)));
        // Out of it a tile that loads changes no selection.
        assert_eq!(Followed::of(None, 1), Followed::of(None, 2));
    }

    #[test]
    fn the_keys_that_select() {
        use gdk::{Key, ModifierType as Held};
        let key = |key, held, selecting| selection_key(key, held, selecting, 3, true, Run::Inbox);
        let none = Held::empty();
        for selecting in [false, true] {
            assert_eq!(key(Key::space, none, selecting), Some(SelectionKey::Toggle));
            assert_eq!(
                key(Key::a, Held::CONTROL_MASK, selecting),
                Some(SelectionKey::All)
            );
            for (pressed, movement) in [
                (Key::Right, Movement::Along(1)),
                (Key::Left, Movement::Along(-1)),
                (Key::Down, Movement::Rows(1)),
                (Key::Up, Movement::Rows(-1)),
                (Key::Page_Down, Movement::Rows(3)),
                (Key::Page_Up, Movement::Rows(-3)),
                (Key::Home, Movement::First),
                (Key::End, Movement::Last),
            ] {
                assert_eq!(
                    key(pressed, Held::SHIFT_MASK, selecting),
                    Some(SelectionKey::Extend(movement))
                );
                // Without Shift, and with more, the key moves the focus or is another's.
                assert_eq!(key(pressed, none, selecting), None);
                let more = Held::SHIFT_MASK | Held::CONTROL_MASK;
                assert_eq!(key(pressed, more, selecting), None);
            }
            // Escape, the menu's keys, Copy and Reload are not the selection's.
            assert_eq!(key(Key::Escape, none, selecting), None);
            assert_eq!(key(Key::F10, Held::SHIFT_MASK, selecting), None);
            assert_eq!(key(Key::c, Held::CONTROL_MASK, selecting), None);
            assert_eq!(key(Key::r, Held::CONTROL_MASK, selecting), None);
        }
        // A right-to-left layout turns Left and Right round.
        assert_eq!(
            selection_key(Key::Left, Held::SHIFT_MASK, false, 3, false, Run::Inbox),
            Some(SelectionKey::Extend(Movement::Along(1)))
        );
        assert_eq!(movement(Key::Right, 3, false), Some(Movement::Along(-1)));
        assert_eq!(movement(Key::Up, 3, false), Some(Movement::Rows(-1)));
    }

    #[test]
    fn the_state_keys_act_on_a_selection_where_the_place_offers_it() {
        use gdk::{Key, ModifierType as Held};
        use hoard_core::shell::Abilities;

        let admin = Abilities {
            add: true,
            make_collection: true,
            see_trash: true,
            arrange_collections: true,
            manage_tags: true,
            administer: true,
            edit: true,
            make_tags: true,
            triage: true,
            delete_for_good: true,
        };
        // What the key asks of the selection, if the window is asked at all.
        let asks = |key, held, run| {
            let Some(SelectionKey::State(change)) = selection_key(key, held, true, 3, true, run)
            else {
                return None;
            };
            asked_by_key(change).filter(|asked| {
                asked.offered(item_states::offered(
                    run,
                    admin,
                    true,
                    SelectedSensitive::None,
                ))
            })
        };
        let (none, ctrl) = (Held::empty(), Held::CONTROL_MASK);
        assert_eq!(
            asks(Key::Delete, none, Run::Trash),
            Some(StateChangeAsked::DeleteForGood)
        );
        assert_eq!(
            asks(Key::Delete, none, Run::Elsewhere),
            Some(StateChangeAsked::Trash)
        );
        assert_eq!(
            asks(Key::m, ctrl, Run::Inbox),
            Some(StateChangeAsked::Triage)
        );
        assert_eq!(asks(Key::m, ctrl, Run::Elsewhere), None);
        assert_eq!(asks(Key::m, ctrl, Run::Trash), None);
    }

    #[test]
    fn some_keys_change_while_items_are_being_selected() {
        use gdk::{Key, ModifierType as Held};
        let none = Held::empty();
        for (pressed, held, does) in [
            (Key::Return, none, SelectionKey::Open { details: false }),
            (Key::KP_Enter, none, SelectionKey::Open { details: false }),
            (
                Key::Return,
                Held::ALT_MASK,
                SelectionKey::Open { details: true },
            ),
            (Key::Delete, none, SelectionKey::State(StateChange::Trash)),
            (
                Key::m,
                Held::CONTROL_MASK,
                SelectionKey::State(StateChange::Triage),
            ),
            (Key::x, none, SelectionKey::Nothing),
            (Key::X, Held::SHIFT_MASK, SelectionKey::Nothing),
        ] {
            assert_eq!(
                selection_key(pressed, held, true, 3, true, Run::Inbox),
                Some(does)
            );
            assert_eq!(
                selection_key(pressed, held, false, 3, true, Run::Inbox),
                None
            );
        }
    }

    #[test]
    fn delete_and_control_m_ask_a_change_of_the_item() {
        use gtk::gdk::{Key, ModifierType};
        let none = ModifierType::empty();
        let ctrl = ModifierType::CONTROL_MASK;
        for run in [Run::Inbox, Run::Elsewhere] {
            assert_eq!(state_key(Key::Delete, none, run), Some(StateChange::Trash));
        }
        for key in [Key::Delete, Key::KP_Delete] {
            assert_eq!(
                state_key(key, none, Run::Trash),
                Some(StateChange::DeleteForGood)
            );
        }
        assert_eq!(
            state_key(Key::KP_Delete, none, Run::Inbox),
            Some(StateChange::Trash)
        );
        assert_eq!(
            state_key(Key::m, ctrl, Run::Inbox),
            Some(StateChange::Triage)
        );
        assert_eq!(
            state_key(Key::M, ctrl, Run::Inbox),
            Some(StateChange::Triage)
        );
        assert_eq!(
            state_key(Key::Delete, ModifierType::SHIFT_MASK, Run::Trash),
            None
        );
        assert_eq!(state_key(Key::m, none, Run::Inbox), None);
        assert_eq!(
            state_key(Key::m, ctrl | ModifierType::SHIFT_MASK, Run::Trash),
            None
        );
    }

    #[test]
    fn a_grid_under_a_viewer_does_not_read_again_until_it_is_closed() {
        let mut changes = Changes::default();
        changes.set_covered(true);
        // At its top, but behind the viewer: the pill, and no reload from the scroll.
        assert_eq!(changes.take(true, true), Change::Pill);
        assert!(!changes.reached_top());
        changes.set_covered(false);
        assert!(changes.reached_top());
        assert_eq!(changes.take(false, true), Change::Clear);
    }

    #[test]
    fn a_click_on_the_pill_reloads_and_hides_it() {
        let mut changes = Changes::default();
        assert_eq!(changes.take(true, false), Change::Pill);
        changes.clicked();
        // Scrolling to the top does not reload twice; queued states say nothing.
        assert!(!changes.reached_top());
        assert_eq!(changes.take(true, false), Change::Nothing);
        assert_eq!(changes.take(false, true), Change::Nothing);
    }

    #[test]
    fn each_failure_has_its_sentence() {
        let detail = || "500 internal".to_owned();
        assert_eq!(
            reason_in_words(&GridFailure::Gone),
            "This place is no longer in the library"
        );
        assert_eq!(
            reason_in_words(&GridFailure::DeviceRevoked),
            "This device is no longer allowed in this library"
        );
        assert_eq!(
            reason_in_words(&GridFailure::SavedQueryWrong),
            "This collection's search can no longer be read"
        );
        for failure in [
            GridFailure::Refused {
                status: 500,
                detail: detail(),
            },
            GridFailure::Failed { detail: detail() },
        ] {
            assert_eq!(
                reason_in_words(&failure),
                "The library could not show this place"
            );
        }
    }
}
