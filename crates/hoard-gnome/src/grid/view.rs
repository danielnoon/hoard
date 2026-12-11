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

/// The page for a grid's `status`; `can_add` from the shell, `counting_long` once
/// counting has taken over a second.
pub fn page_for(status: &GridStatus, can_add: bool, counting_long: bool) -> Page {
    match status {
        GridStatus::Loading if counting_long => Page::Counting,
        GridStatus::Loading | GridStatus::Ready => Page::Grid,
        GridStatus::Empty {
            kind: EmptyKind::Library,
        } if can_add => Page::EmptyLibrary,
        GridStatus::Empty {
            kind: EmptyKind::Library,
        } => Page::NothingHereYet,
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
    status: RefCell<GridStatus>,
    version: Cell<u64>,
    can_add: Cell<bool>,
    counting_long: Cell<bool>,
    counting: RefCell<Option<glib::SourceId>>,
    /// The position to scroll to once the count is known.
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
        can_add: bool,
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
            status: RefCell::new(GridStatus::Loading),
            version: Cell::new(0),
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

    /// Reads the place again (F5, Ctrl+R, Try Again).
    pub fn reload(&self) {
        self.grid.reload();
    }

    /// Whether the user's role can add: the empty library's page says how to.
    pub fn set_can_add(&self, can_add: bool) {
        if self.can_add.replace(can_add) != can_add {
            self.draw();
        }
    }

    /// The first tile shown, as the shell keeps it.
    pub fn first_shown(&self) -> u64 {
        self.shown_range().map_or(0, |(first, _)| first)
    }

    /// Takes a state of the grid.
    fn take(self: &Rc<Self>, state: GridState) {
        if self.version.replace(state.tiles_version) != state.tiles_version {
            self.loader.new_generation();
        }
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
        if state.may_have_changed && self.scrolled.vadjustment().value() <= 0.0 {
            self.grid.reload();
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
        self.side.set((inside + GAP) / columns.max(1) as i32 - GAP);
        if self.columns.replace(columns) != columns || self.view.max_columns() != columns {
            self.view.set_max_columns(columns);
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
        let count = u64::from(self.list.count());
        let columns = u64::from(self.columns.get().max(1));
        let row = self.row_height();
        if count == 0 || row <= 0.0 {
            return None;
        }
        let adjustment = self.scrolled.vadjustment();
        // The view's padding is outside what it scrolls.
        let top = adjustment.value().max(0.0);
        let bottom = top + adjustment.page_size();
        let first_row = (top / row).floor() as u64;
        let last_row = (bottom / row).floor() as u64;
        let first = (first_row * columns).min(count - 1);
        let end = ((last_row + 1) * columns).min(count);
        Some((first, end - first))
    }

    /// Tells the core which tiles are on screen, so that their pages are read first.
    fn show_shown(&self) {
        if let Some((first, count)) = self.shown_range() {
            self.list.show(first, count);
        }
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
        let count = u64::from(self.list.count());
        let status = self.status.borrow().clone();
        if count == 0 {
            // Nothing to scroll in, once it is known there is nothing.
            if !matches!(status, GridStatus::Loading) {
                self.scroll_to.set(None);
            }
            return;
        }
        let columns = u64::from(self.columns.get().max(1));
        let row = self.row_height();
        let adjustment = self.scrolled.vadjustment();
        let rows = count.div_ceil(columns);
        let height = rows as f64 * row;
        // Laid out for this width, and the view's height is that of these columns.
        if !self.laid_out.get() || (adjustment.upper() - height).abs() > row {
            return;
        }
        let target = (position.min(count - 1) / columns) as f64 * row;
        adjustment.set_value(target.min(adjustment.upper() - adjustment.page_size()));
        self.scroll_to.set(None);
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
        assert_eq!(page_for(&GridStatus::Loading, true, false), Page::Grid);
        assert_eq!(page_for(&GridStatus::Loading, true, true), Page::Counting);
        assert_eq!(page_for(&GridStatus::Ready, true, true), Page::Grid);
        assert_eq!(
            page_for(&empty(EmptyKind::Library), true, false),
            Page::EmptyLibrary
        );
        assert_eq!(
            page_for(&empty(EmptyKind::Library), false, false),
            Page::NothingHereYet
        );
        assert_eq!(
            page_for(&empty(EmptyKind::Place), true, false),
            Page::EmptyInbox
        );
        assert_eq!(
            page_for(&failed(GridFailure::NoAnswer, true), true, false),
            Page::Failed {
                reason: "The library did not answer",
                can_retry: true
            }
        );
        assert_eq!(
            page_for(&failed(GridFailure::NotAllowed, false), true, false),
            Page::Failed {
                reason: "This library does not let you see this place",
                can_retry: false
            }
        );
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
