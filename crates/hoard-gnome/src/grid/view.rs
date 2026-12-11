//! The page of one grid: the `GtkGridView` in its scrolled window, or the page of its
//! state in its place (docs/design/gnome-screens.md, A grid and States).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::glib;
use hoard_core::grid::{EmptyKind, GridError, GridFailure, GridModel, GridState, GridStatus};
use hoard_core::libraries::HoardCore;
use hoard_core::query::TextUnits;
use hoard_core::shell::Place;

use super::layout::{self, GAP, TileSize};
use super::model::{self, GridListModel};
use super::thumbnails::Thumbnails;
use super::tile;
use crate::strings;
use hoard_core::api::ThumbnailSize;

/// How long counting may take before the spinner shows.
const COUNTING_SHOWN_AFTER: Duration = Duration::from_secs(1);

/// What a grid's page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// The place could not be read: the reason, and whether to offer Try Again.
    Failed {
        reason: &'static str,
        can_retry: bool,
    },
}

/// The page for a grid's `status`; `can_add` from the shell, unknown until the user's
/// role is read; `counting_long` once counting has taken over a second.
pub fn page_for(status: &GridStatus, can_add: Option<bool>, counting_long: bool) -> Page {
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
        // All is the library; the only other place with a grid yet is the Inbox.
        GridStatus::Empty {
            kind: EmptyKind::Place,
        } => Page::EmptyInbox,
        // No search is set on a grid yet (`gnome-search`).
        GridStatus::Empty {
            kind: EmptyKind::NoMatches { .. },
        } => Page::Grid,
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

/// Whether a state that says the place may have changed reloads it: at the grid's top,
/// once, until a state comes that no longer says so (a reload clears the flag; the
/// states queued before it still carry it).
#[derive(Debug, Default)]
pub struct Changes {
    reloading: bool,
}

impl Changes {
    /// A state came, with `may_have_changed`, while the grid is `at_top` or not: whether
    /// to reload.
    pub fn take(&mut self, may_have_changed: bool, at_top: bool) -> bool {
        if !may_have_changed {
            self.reloading = false;
            return false;
        }
        if self.reloading || !at_top {
            return false;
        }
        self.reloading = true;
        true
    }
}

/// The stack's pages.
const GRID: &str = "grid";
const COUNTING: &str = "counting";
const EMPTY_LIBRARY: &str = "empty-library";
const NOTHING_HERE_YET: &str = "nothing-here-yet";
const EMPTY_INBOX: &str = "empty-inbox";
const FAILED: &str = "failed";

/// The grid of one place, for as long as it is shown.
pub struct GridPage {
    stack: gtk::Stack,
    scrolled: gtk::ScrolledWindow,
    view: gtk::GridView,
    list: GridListModel,
    grid: Arc<GridModel>,
    watch: u64,
    loader: Rc<Thumbnails>,
    failed: adw::StatusPage,
    try_again: gtk::Button,
    size: Cell<TileSize>,
    /// A tile's side as laid out.
    side: Rc<Cell<i32>>,
    columns: Cell<u32>,
    /// The thumbnails' size the tiles were last filled for.
    thumbnail: Cell<Option<ThumbnailSize>>,
    status: RefCell<GridStatus>,
    changes: RefCell<Changes>,
    can_add: Cell<Option<bool>>,
    counting_long: Cell<bool>,
    counting: RefCell<Option<glib::SourceId>>,
    /// The position kept from the last run, until it is scrolled to.
    scroll_to: Cell<Option<u64>>,
    layout_queued: Cell<bool>,
    /// Whether the columns have been worked out from a real width.
    laid_out: Cell<bool>,
}

impl GridPage {
    /// A grid of `place` (All or the Inbox) in the active library of `core`, scrolled to
    /// `position` once its count is known.
    pub fn new(
        core: &HoardCore,
        place: Place,
        loader: Rc<Thumbnails>,
        can_add: Option<bool>,
        position: Option<u64>,
    ) -> Result<Rc<GridPage>, GridError> {
        let grid = core.grid(place, utc_offset_minutes(), TextUnits::Chars)?;
        let list = GridListModel::new(grid.clone());
        let size = TileSize::default();
        let side = Rc::new(Cell::new(size.side()));
        let view = gtk::GridView::builder()
            .model(&gtk::NoSelection::new(Some(list.clone())))
            .factory(&tile::factory(loader.clone(), side.clone()))
            .enable_rubberband(false)
            .single_click_activate(false)
            .min_columns(1)
            .max_columns(1)
            .css_classes(["hoard-grid"])
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&view)
            .build();

        let stack = gtk::Stack::new();
        stack.add_named(&scrolled, Some(GRID));
        let counting = adw::StatusPage::new();
        counting.set_paintable(Some(&adw::SpinnerPaintable::new(Some(&counting))));
        stack.add_named(&counting, Some(COUNTING));
        stack.add_named(
            &status_page(
                "image-symbolic",
                strings::grid_empty_library(),
                strings::grid_empty_library_body(),
            ),
            Some(EMPTY_LIBRARY),
        );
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

        let (watch, mut states) = model::watch(&grid);
        let page = Rc::new(GridPage {
            stack,
            scrolled,
            view,
            list,
            grid,
            watch,
            loader,
            failed,
            try_again,
            size: Cell::new(size),
            side,
            columns: Cell::new(1),
            thumbnail: Cell::new(None),
            status: RefCell::new(GridStatus::Loading),
            changes: RefCell::new(Changes::default()),
            can_add: Cell::new(can_add),
            counting_long: Cell::new(false),
            counting: RefCell::new(None),
            scroll_to: Cell::new(position),
            layout_queued: Cell::new(false),
            laid_out: Cell::new(false),
        });

        let weak = Rc::downgrade(&page);
        page.try_again.connect_clicked({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.reload();
                }
            }
        });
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
                    page.queue_layout();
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
        let vertical = page.scrolled.vadjustment();
        vertical.connect_value_changed({
            let page = weak.clone();
            move |_| {
                if let Some(page) = page.upgrade() {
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
        page.draw();
        Ok(page)
    }

    pub fn widget(&self) -> &gtk::Stack {
        &self.stack
    }

    /// Puts the keyboard's focus in the grid.
    pub fn focus(&self) {
        self.view.grab_focus();
    }

    /// Reads the place again (F5, Ctrl+R, Try Again, and a change at the grid's top),
    /// and the thumbnails that failed.
    pub fn reload(&self) {
        self.grid.reload();
        self.retry_thumbnails();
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

    /// The first tile shown, as the shell keeps it: the position kept from the last run
    /// while it is not yet scrolled to.
    pub fn first_shown(&self) -> u64 {
        self.scroll_to
            .get()
            .or_else(|| self.shown_range().map(|(first, _)| first))
            .unwrap_or(0)
    }

    /// Takes a state of the grid. A new `tiles_version` refreshes the tiles' objects,
    /// and only a tile whose item or thumbnail changed asks for its thumbnail again.
    fn take(self: &Rc<Self>, state: GridState) {
        self.list.update(&state);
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
        *self.status.borrow_mut() = state.status.clone();
        self.draw();
        // At its top a grid that may have changed reads again at once; scrolled down
        // it waits (the New Items pill is `gnome-places`'s).
        let at_top = self.scrolled.vadjustment().value() <= 0.0;
        if self
            .changes
            .borrow_mut()
            .take(state.may_have_changed, at_top)
        {
            self.reload();
        }
        self.queue_scroll();
        self.show_shown();
    }

    /// Shows the page of the grid's state.
    fn draw(&self) {
        let page = page_for(
            &self.status.borrow(),
            self.can_add.get(),
            self.counting_long.get(),
        );
        let name = match page {
            Page::Grid => GRID,
            Page::Counting => COUNTING,
            Page::EmptyLibrary => EMPTY_LIBRARY,
            Page::NothingHereYet => NOTHING_HERE_YET,
            Page::EmptyInbox => EMPTY_INBOX,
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
        let width = self.scrolled.width();
        if width <= 0 {
            return;
        }
        let margin = layout::margin(width);
        let inside = width - 2 * margin;
        let columns = layout::columns(inside, self.size.get());
        if margin < layout::margin(i32::MAX) {
            self.view.add_css_class("narrow");
        } else {
            self.view.remove_css_class("narrow");
        }
        let side = (inside + GAP) / columns.max(1) as i32 - GAP;
        self.side.set(side);
        if self.columns.replace(columns) != columns || self.view.max_columns() != columns {
            self.view.set_max_columns(columns);
        }
        // The bound tiles change to the thumbnails of the new size.
        let thumbnail = layout::thumbnail_for(side, self.view.scale_factor());
        if self
            .thumbnail
            .replace(Some(thumbnail))
            .is_some_and(|was| was != thumbnail)
        {
            self.list.refill();
        }
        self.laid_out.set(true);
        self.queue_scroll();
        self.show_shown();
    }

    /// A row's height: a tile and the space around it.
    fn row_height(&self) -> f64 {
        f64::from(self.side.get() + GAP)
    }

    /// The tiles on screen, `(first, count)`, from the scroll position.
    fn shown_range(&self) -> Option<(u64, u64)> {
        let adjustment = self.scrolled.vadjustment();
        shown_range(
            u64::from(self.list.count()),
            u64::from(self.columns.get()),
            self.row_height(),
            adjustment.value(),
            adjustment.page_size(),
        )
    }

    /// Tells the core which tiles are on screen, so that their pages are read first,
    /// and the loader, so that their thumbnails are.
    fn show_shown(&self) {
        let shown = self.shown_range();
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

    /// Scrolls to the position kept from the last run, once the count is known and the
    /// grid laid out for it.
    fn try_scroll(&self) {
        let Some(position) = self.scroll_to.get() else {
            return;
        };
        let adjustment = self.scrolled.vadjustment();
        let laid = Laid {
            count: u64::from(self.list.count()),
            columns: u64::from(self.columns.get()),
            row: self.row_height(),
            upper: adjustment.upper(),
            page: adjustment.page_size(),
            laid_out: self.laid_out.get(),
        };
        let empty = matches!(*self.status.borrow(), GridStatus::Empty { .. });
        match restore(position, laid, empty) {
            Restore::Wait => {}
            Restore::Done => self.scroll_to.set(None),
            Restore::To(value) => {
                adjustment.set_value(value);
                self.scroll_to.set(None);
            }
        }
    }
}

impl Drop for GridPage {
    fn drop(&mut self) {
        self.grid.unwatch(self.watch);
        if let Some(timer) = self.counting.borrow_mut().take() {
            timer.remove();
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
fn utc_offset_minutes() -> i32 {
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

    #[test]
    fn each_status_has_its_page() {
        let empty = |kind| GridStatus::Empty { kind };
        let yes = Some(true);
        assert_eq!(page_for(&GridStatus::Loading, yes, false), Page::Grid);
        assert_eq!(page_for(&GridStatus::Loading, yes, true), Page::Counting);
        assert_eq!(page_for(&GridStatus::Ready, yes, true), Page::Grid);
        assert_eq!(
            page_for(&empty(EmptyKind::Library), yes, false),
            Page::EmptyLibrary
        );
        assert_eq!(
            page_for(&empty(EmptyKind::Library), Some(false), false),
            Page::NothingHereYet
        );
        assert_eq!(
            page_for(&empty(EmptyKind::Place), yes, false),
            Page::EmptyInbox
        );
        assert_eq!(
            page_for(&failed(GridFailure::NoAnswer, true), yes, false),
            Page::Failed {
                reason: "The library did not answer",
                can_retry: true
            }
        );
        assert_eq!(
            page_for(&failed(GridFailure::NotAllowed, false), yes, false),
            Page::Failed {
                reason: "This library does not let you see this place",
                can_retry: false
            }
        );
    }

    #[test]
    fn the_empty_library_waits_for_the_role_to_say_which_page() {
        let empty = GridStatus::Empty {
            kind: EmptyKind::Library,
        };
        assert_eq!(page_for(&empty, None, false), Page::Grid);
        // The Inbox's page is the same for every role.
        let inbox = GridStatus::Empty {
            kind: EmptyKind::Place,
        };
        assert_eq!(page_for(&inbox, None, false), Page::EmptyInbox);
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
        assert!(changes.take(true, true));
        // States queued before the reload still say so.
        assert!(!changes.take(true, true));
        assert!(!changes.take(true, true));
        // The reload's own state clears the flag; a later change reloads again.
        assert!(!changes.take(false, true));
        assert!(changes.take(true, true));
    }

    #[test]
    fn a_change_waits_while_the_grid_is_scrolled_down() {
        let mut changes = Changes::default();
        assert!(!changes.take(true, false));
        // Back at the top, the next state that says so reloads.
        assert!(changes.take(true, true));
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
