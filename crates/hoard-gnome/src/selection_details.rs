//! The details of a selection (docs/design/gnome-screens.md, The details of a selection):
//! the count and the tags, drawn into a toolbar view with a header of its own.
//!
//! It is one widget, which the window moves between the end pane beside the grid and the
//! sheet over it. What it shows comes from [`body`], without GTK.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use hoard_api::SELECTION_IDS;
use hoard_core::grid::{GridModel, PathStep, SelectionSize, SelectionState, SelectionSummaryState};
use hoard_core::query::QueryEditor;
use hoard_core::shell::Place;
use hoard_core::upload_queue::TagToAdd;
use hoard_core::viewer::DetailsTag;

use crate::item_states::Run;
use crate::strings;
use crate::tag_entry::{DetailsEvents, TagEntry};
use crate::viewer::editing::{self, EscapeState, EscapeStep};

/// The wait for the summary after which a spinner shows.
const SPINNER_AFTER: Duration = Duration::from_secs(1);

/// What the tag entry calls the item it adds to: one name for any selection, since each
/// edit takes what is selected when it is made, and text typed is no item's value.
const SELECTION: &str = "selection";

const SECTIONS: &str = "sections";
const EMPTY: &str = "empty";
const TOO_MANY: &str = "too-many";
const FAILED: &str = "failed";

/// What the pane shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// Nothing is selected.
    Empty,
    /// More hand-picked items than a request can name.
    TooMany,
    Failed {
        can_retry: bool,
    },
    /// The count and the tags; `reading` until what the items have in common is known.
    Sections {
        count: u64,
        tags: Vec<DetailsTag>,
        reading: bool,
    },
}

/// What the pane shows of `selection`.
pub fn body(selection: &SelectionState) -> Body {
    if selection.count == 0 {
        return Body::Empty;
    }
    if selection.size == SelectionSize::TooMany {
        return Body::TooMany;
    }
    let (tags, reading) = match &selection.summary {
        SelectionSummaryState::Failed { can_retry } => {
            return Body::Failed {
                can_retry: *can_retry,
            };
        }
        SelectionSummaryState::Ready { summary } => (summary.tags.clone(), false),
        SelectionSummaryState::None | SelectionSummaryState::Reading => (Vec::new(), true),
    };
    Body::Sections {
        count: selection.count,
        tags,
        reading,
    }
}

/// Whether there are details of a selection to show: while items are being selected, for
/// someone who may edit them, and not in the Trash.
pub fn offered(selecting: bool, may_edit: bool, run: Run) -> bool {
    selecting && may_edit && run != Run::Trash
}

/// Whether the pane is there: `on` is the setting. The mode begins only as the pointer
/// is released, so the tiles never lay out again under a drag.
pub fn shows(selecting: bool, may_edit: bool, run: Run, on: bool) -> bool {
    on && offered(selecting, may_edit, run)
}

/// The selection the pane shows: the grid's, since each grid counts the versions of its
/// selections from 0, and the version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Of {
    pub grid: usize,
    pub version: u64,
}

impl Of {
    pub fn new(grid: &Arc<GridModel>, version: u64) -> Of {
        Of {
            grid: Arc::as_ptr(grid) as usize,
            version,
        }
    }
}

/// The wait for the summary, after which the spinner shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wait {
    #[default]
    Off,
    Running,
    Over,
}

/// What the pane keeps from one state of the selection to the next, without GTK.
#[derive(Debug, Default)]
pub struct Kept {
    /// The selection shown last; `None` out of the mode.
    of: Option<Of>,
    /// The tags whose chips were taken off, and stay away while an older summary shows.
    hidden: HashSet<i64>,
    wait: Wait,
}

impl Kept {
    /// The selection of `of` is shown now.
    pub fn show(&mut self, of: Of) {
        if self.of.replace(of) != Some(of) {
            self.hidden.clear();
        }
    }

    /// The chips of `tags`, what the selection is known to share. A hidden tag that is no
    /// more among them is forgotten; `read` is false while the summary is being read, and
    /// forgets nothing.
    pub fn chips(&mut self, tags: Vec<DetailsTag>, read: bool) -> Vec<DetailsTag> {
        if read {
            self.hidden
                .retain(|id| tags.iter().any(|tag| tag.id == *id));
        }
        tags.into_iter()
            .filter(|tag| !self.hidden.contains(&tag.id))
            .collect()
    }

    /// Takes the chip of tag `id` off the selection of `of`, if it is the one shown.
    pub fn hide(&mut self, of: Of, id: i64) {
        if self.of == Some(of) {
            self.hidden.insert(id);
        }
    }

    /// Brings the chip back, if the selection of `of` is still the one shown.
    pub fn unhide(&mut self, of: Of, id: i64) {
        if self.of == Some(of) {
            self.hidden.remove(&id);
        }
    }

    /// The mode ended. Whether there was one shown, whose entries then empty.
    pub fn end(&mut self) -> bool {
        self.hidden.clear();
        self.of.take().is_some()
    }

    /// The wait after a state whose summary is `reading` or not.
    pub fn reading(&mut self, reading: bool) -> Wait {
        self.wait = match (reading, self.wait) {
            (false, _) => Wait::Off,
            (true, Wait::Off) => Wait::Running,
            (true, wait) => wait,
        };
        self.wait
    }

    /// The wait has ended.
    pub fn waited(&mut self) {
        self.wait = Wait::Over;
    }

    /// The pane is no longer there.
    pub fn went(&mut self) {
        self.wait = Wait::Off;
    }
}

/// Escape's step in the details of a selection, where `tag_text` is whether the focus is
/// in a tag entry that holds text not entered. The entry closes its own suggestions first.
pub fn escape_step(tag_text: bool) -> EscapeStep {
    editing::escape_step(EscapeState {
        tag_text,
        ..EscapeState::default()
    })
}

/// Whether F9, and whether Ctrl+T, are on: `library` is that no viewer is open, `offered`
/// that there are details of a selection to show, `collapsed` that the sidebar is over the
/// content, which F9 shows otherwise.
pub fn keys(library: bool, offered: bool, collapsed: bool) -> (bool, bool) {
    (library && (offered || collapsed), library && offered)
}

/// What the pane asks of the window.
pub struct PaneEvents {
    /// A tag was entered: the tag, its name, and whether it was chosen from the
    /// suggestions.
    pub add: Box<dyn Fn(TagToAdd, String, bool)>,
    /// A chip's × was pressed, or a tag entered in Remove a Tag: its id and name.
    pub remove: Box<dyn Fn(i64, String)>,
    /// Whether an edit can be made now: the selection can be named, which everything in a
    /// collection whose kind is not read yet cannot.
    pub named: Box<dyn Fn() -> bool>,
    /// The tag called so, entered in Remove a Tag, could not be looked up.
    pub unknown: Box<dyn Fn(String)>,
    /// Try Again was pressed.
    pub retry: Box<dyn Fn()>,
    /// A chip's name was pressed: go to that tag as a place, whose name and path these are.
    pub go_to: Box<dyn Fn(Place, String, Vec<PathStep>)>,
}

pub struct SelectionDetails {
    root: adw::ToolbarView,
    header: adw::HeaderBar,
    stack: gtk::Stack,
    scrolled: gtk::ScrolledWindow,
    count: gtk::Label,
    spinner: adw::Spinner,
    entry: TagEntry,
    remove: TagEntry,
    retry: gtk::Button,
    kept: RefCell<Kept>,
    /// The selection shown last, to show again when a chip goes or comes back.
    selection: RefCell<Option<(Of, SelectionState)>>,
    /// Ends the spinner's wait.
    timer: RefCell<Option<glib::SourceId>>,
}

impl SelectionDetails {
    pub fn new(
        events: PaneEvents,
        editor: Arc<QueryEditor>,
        may_make: bool,
    ) -> Rc<SelectionDetails> {
        let events = Rc::new(events);
        let header = adw::HeaderBar::builder()
            .title_widget(&adw::WindowTitle::new(strings::details(), ""))
            .show_start_title_buttons(false)
            .show_back_button(false)
            .build();

        let entry = TagEntry::new_details(
            editor.clone(),
            may_make,
            DetailsEvents {
                add: Box::new({
                    let events = events.clone();
                    move |_, tag, name, suggested| (events.add)(tag, name, suggested)
                }),
                remove: Box::new({
                    let events = events.clone();
                    move |_, id, name| (events.remove)(id, name)
                }),
                go_to: Box::new({
                    let events = events.clone();
                    move |place, name, path| (events.go_to)(place, name, path)
                }),
            },
        );
        let remove = TagEntry::new_remove(
            editor,
            Box::new({
                let events = events.clone();
                move |id, name| (events.remove)(id, name)
            }),
            Box::new({
                let events = events.clone();
                move |name| (events.unknown)(name)
            }),
        );
        for entry in [&entry, &remove] {
            let events = events.clone();
            entry.set_named(Box::new(move || (events.named)()));
        }

        let count = gtk::Label::builder()
            .css_classes(["dim-label"])
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .build();
        let spinner = adw::Spinner::builder()
            .width_request(16)
            .height_request(16)
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.append(&count);
        line.append(&spinner);
        let tags = gtk::Box::new(gtk::Orientation::Vertical, 6);
        tags.append(
            &gtk::Label::builder()
                .label(strings::place_tags())
                .css_classes(["heading"])
                .xalign(0.0)
                .build(),
        );
        tags.append(entry.widget());
        tags.append(remove.widget());
        let sections = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(6)
            .margin_bottom(18)
            .margin_start(12)
            .margin_end(12)
            .build();
        sections.append(&line);
        sections.append(&tags);
        let retry = gtk::Button::builder()
            .label(strings::try_again())
            .css_classes(["pill"])
            .halign(gtk::Align::Center)
            .build();
        retry.connect_clicked({
            let events = events.clone();
            move |_| (events.retry)()
        });

        let stack = gtk::Stack::builder().vhomogeneous(false).build();
        stack.add_named(&sections, Some(SECTIONS));
        stack.add_named(
            &status_page(
                strings::no_items_selected(),
                Some(strings::no_items_selected_body()),
            ),
            Some(EMPTY),
        );
        let limit = strings::too_many_items_selected_body(SELECTION_IDS as u64);
        stack.add_named(
            &status_page(strings::too_many_items_selected(), Some(&limit)),
            Some(TOO_MANY),
        );
        let failed = status_page(strings::details_could_not_load(), None);
        failed.set_child(Some(&retry));
        stack.add_named(&failed, Some(FAILED));

        // One scrolled window for every page, so that a sheet's limit holds on each.
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            // A sheet is as tall as what is in it, up to what the window leaves.
            .propagate_natural_height(true)
            .child(&stack)
            .build();

        let root = adw::ToolbarView::builder().content(&scrolled).build();
        root.add_top_bar(&header);
        Rc::new(SelectionDetails {
            root,
            header,
            stack,
            scrolled,
            count,
            spinner,
            entry,
            remove,
            retry,
            kept: RefCell::default(),
            selection: RefCell::new(None),
            timer: RefCell::new(None),
        })
    }

    pub fn widget(&self) -> &adw::ToolbarView {
        &self.root
    }

    pub fn header(&self) -> &adw::HeaderBar {
        &self.header
    }

    /// The most height the pages ask for, which is what a sheet is: they scroll past
    /// it. `None` for the pane beside the grid, which has all the height.
    pub fn set_max_height(&self, height: Option<i32>) {
        self.scrolled.set_max_content_height(height.unwrap_or(-1));
    }

    pub fn set_may_make(&self, may_make: bool) {
        self.entry.set_may_make(may_make);
    }

    /// Shows what `selection`, the one of `of`, is.
    pub fn show(self: &Rc<Self>, of: Of, selection: &SelectionState) {
        *self.selection.borrow_mut() = Some((of, selection.clone()));
        self.kept.borrow_mut().show(of);
        let body = body(selection);
        let reading = matches!(body, Body::Sections { reading: true, .. });
        self.wait_for(reading);
        let page = match &body {
            Body::Empty => EMPTY,
            Body::TooMany => TOO_MANY,
            Body::Failed { can_retry } => {
                self.retry.set_visible(*can_retry);
                FAILED
            }
            Body::Sections { count, tags, .. } => {
                self.count.set_label(&strings::selection_count(*count));
                let tags = self.kept.borrow_mut().chips(tags.clone(), !reading);
                self.entry.update(Some(SELECTION.to_owned()), &tags);
                SECTIONS
            }
        };
        if page != SECTIONS {
            self.close_suggestions();
        }
        self.stack.set_visible_child_name(page);
    }

    /// Takes the chip of tag `id` off the selection of `of`, or with `hidden` false
    /// brings it back.
    pub fn set_chip_hidden(self: &Rc<Self>, of: Of, id: i64, hidden: bool) {
        if hidden {
            self.kept.borrow_mut().hide(of, id);
        } else {
            self.kept.borrow_mut().unhide(of, id);
        }
        let selection = self.selection.borrow().clone();
        if let Some((of, selection)) = selection {
            self.show(of, &selection);
        }
    }

    /// The mode ended: both entries empty, since a part of a name must never become a tag
    /// by itself, and nothing is kept for another.
    pub fn end(&self) {
        if self.kept.borrow_mut().end() {
            self.selection.take();
            self.entry.empty_text();
            self.remove.empty_text();
        }
    }

    /// The pane is no longer there.
    pub fn went(&self) {
        self.kept.borrow_mut().went();
        self.stop_timer();
        self.spinner.set_visible(false);
    }

    fn stop_timer(&self) {
        if let Some(timer) = self.timer.borrow_mut().take() {
            timer.remove();
        }
    }

    /// Runs the spinner's wait while the summary is `reading`.
    fn wait_for(self: &Rc<Self>, reading: bool) {
        let wait = self.kept.borrow_mut().reading(reading);
        if wait != Wait::Running {
            self.stop_timer();
        } else if self.timer.borrow().is_none() {
            let pane = Rc::downgrade(self);
            let timer = glib::timeout_add_local_once(SPINNER_AFTER, move || {
                if let Some(pane) = pane.upgrade() {
                    pane.timer.borrow_mut().take();
                    pane.kept.borrow_mut().waited();
                    pane.spinner.set_visible(true);
                }
            });
            *self.timer.borrow_mut() = Some(timer);
        }
        self.spinner.set_visible(wait == Wait::Over);
    }

    /// The tag entry that has the focus and holds text not entered.
    pub fn typed_entry(&self) -> Option<&TagEntry> {
        [&self.entry, &self.remove]
            .into_iter()
            .find(|entry| entry.has_typed_text())
    }

    /// Puts the focus in the tag entry; whether there is one to take it.
    pub fn focus_tags(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some(SECTIONS) && self.entry.focus_text()
    }

    /// Closes the suggestions of both entries.
    pub fn close_suggestions(&self) {
        self.entry.close_suggestions();
        self.remove.close_suggestions();
    }

    /// Whether the keyboard's focus is in the pane.
    pub fn has_focus(&self) -> bool {
        (self.root.root())
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus.is_ancestor(&self.root))
    }
}

/// A compact page in the place of the sections.
fn status_page(title: &str, body: Option<&str>) -> adw::StatusPage {
    let page = adw::StatusPage::builder()
        .title(title)
        .css_classes(["compact"])
        .build();
    page.set_description(body);
    page
}

#[cfg(test)]
mod tests {
    use hoard_core::grid::{SelectedSensitive, Selecting, SelectionSummary};

    use super::*;

    fn selection(count: u64, summary: SelectionSummaryState) -> SelectionState {
        SelectionState {
            holds: Selecting::Items,
            count,
            everything: false,
            reading: false,
            range_lost: false,
            size: SelectionSize::Fits,
            sensitive: SelectedSensitive::None,
            version: 1,
            summary,
        }
    }

    fn tag(id: i64) -> DetailsTag {
        DetailsTag {
            id,
            name: format!("tag{id}"),
            path: Vec::new(),
        }
    }

    fn ready(count: u64, ids: &[i64]) -> SelectionSummaryState {
        SelectionSummaryState::Ready {
            summary: SelectionSummary {
                count,
                tags: ids.iter().map(|&id| tag(id)).collect(),
                fields: Vec::new(),
            },
        }
    }

    fn sections(count: u64, ids: &[i64], reading: bool) -> Body {
        Body::Sections {
            count,
            tags: ids.iter().map(|&id| tag(id)).collect(),
            reading,
        }
    }

    #[test]
    fn what_the_pane_shows_for_each_state() {
        use SelectionSummaryState::{Failed, None, Reading};
        assert_eq!(body(&selection(0, None)), Body::Empty);
        assert_eq!(body(&selection(12, Reading)), sections(12, &[], true));
        // Asked of the core a turn later than the pane came.
        assert_eq!(body(&selection(12, None)), sections(12, &[], true));
        for count in [1, 12] {
            assert_eq!(
                body(&selection(count, ready(count, &[1, 2]))),
                sections(count, &[1, 2], false)
            );
        }
        for can_retry in [true, false] {
            assert_eq!(
                body(&selection(3, Failed { can_retry })),
                Body::Failed { can_retry }
            );
        }
        let mut too_many = selection(100_001, None);
        too_many.size = SelectionSize::TooMany;
        assert_eq!(body(&too_many), Body::TooMany);
        // The header counts items no tile shows any more, and so does the pane.
        assert_eq!(
            body(&selection(12, ready(11, &[]))),
            sections(12, &[], false)
        );
    }

    #[test]
    fn the_pane_is_there_by_mode_role_place_and_setting() {
        for run in [Run::Inbox, Run::Elsewhere] {
            assert!(shows(true, true, run, true));
            assert!(!shows(false, true, run, true), "not selecting");
            assert!(!shows(true, false, run, true), "a viewer");
            assert!(!shows(true, true, run, false), "the setting");
        }
        assert!(!shows(true, true, Run::Trash, true));
        assert!(offered(true, true, Run::Elsewhere));
        assert!(!offered(true, true, Run::Trash));
    }

    const FIRST: Of = Of {
        grid: 1,
        version: 1,
    };

    fn tags(ids: &[i64]) -> Vec<DetailsTag> {
        ids.iter().map(|&id| tag(id)).collect()
    }

    fn shown(of: Of) -> Kept {
        let mut kept = Kept::default();
        kept.show(of);
        kept
    }

    #[test]
    fn a_chip_taken_off_stays_away_while_an_older_summary_shows() {
        let mut kept = shown(FIRST);
        let both = || tags(&[1, 2]);
        kept.hide(FIRST, 1);
        assert_eq!(kept.chips(both(), true), tags(&[2]));
        assert_eq!(kept.chips(both(), true), tags(&[2]));
        // A failure, an Undo or an add of it: it is back.
        kept.unhide(FIRST, 1);
        assert_eq!(kept.chips(both(), true), both());
        // Once a summary lacks it, one with it again, another device's, shows it.
        kept.hide(FIRST, 1);
        kept.chips(tags(&[2]), true);
        assert_eq!(kept.chips(both(), true), both());
        // A read that is not yet answered forgets nothing.
        kept.hide(FIRST, 1);
        kept.chips(Vec::new(), false);
        assert_eq!(kept.chips(both(), true), tags(&[2]));
    }

    #[test]
    fn hidden_chips_are_of_one_selection_of_one_grid() {
        let next = Of {
            version: 2,
            ..FIRST
        };
        let other_grid = Of { grid: 2, ..FIRST };
        for now in [next, other_grid] {
            let mut kept = shown(FIRST);
            kept.hide(FIRST, 1);
            kept.show(now);
            assert_eq!(kept.chips(tags(&[1]), true), tags(&[1]));
            // A Try Again for the selection before takes no chip off this one.
            kept.hide(FIRST, 1);
            assert_eq!(kept.chips(tags(&[1]), true), tags(&[1]));
            // Nor does its late failure bring back one of this selection's own.
            kept.hide(now, 1);
            kept.unhide(FIRST, 1);
            assert_eq!(kept.chips(tags(&[1]), true), tags(&[]));
        }
    }

    #[test]
    fn only_the_modes_end_empties_the_entries_and_a_change_of_selection_the_chips() {
        let mut kept = shown(FIRST);
        assert_eq!(kept.chips(tags(&[1]), true), tags(&[1]));
        kept.hide(FIRST, 1);
        // The selection changes: the chips go with the summary, and the text stays, the
        // entry's item being one name for any selection.
        kept.show(Of {
            version: 2,
            ..FIRST
        });
        assert_eq!(kept.chips(Vec::new(), false), tags(&[]));
        let mut target = crate::tag_entry::Target::default();
        assert!(!target.set(Some(SELECTION.to_owned())));
        assert!(!target.set(Some(SELECTION.to_owned())));
        assert!(kept.end(), "the entries empty");
        assert!(!kept.end(), "once");
        // Nothing is hidden for the mode after, of the same grid and version.
        let mut kept = shown(FIRST);
        kept.hide(FIRST, 1);
        kept.end();
        kept.show(FIRST);
        assert_eq!(kept.chips(tags(&[1]), true), tags(&[1]));
    }

    #[test]
    fn the_spinners_wait_starts_again_after_the_pane_went() {
        let mut kept = Kept::default();
        assert_eq!(kept.reading(true), Wait::Running);
        kept.waited();
        assert_eq!(kept.reading(true), Wait::Over);
        kept.went();
        assert_eq!(kept.reading(true), Wait::Running);
        assert_eq!(kept.reading(false), Wait::Off);
    }

    #[test]
    fn escape_empties_a_tag_entrys_text_before_it_leaves_the_mode() {
        assert_eq!(escape_step(true), EscapeStep::EmptyTagText);
        assert_eq!(escape_step(false), EscapeStep::Back);
    }

    #[test]
    fn f9_and_ctrl_t_are_on_as_they_have_something_to_do() {
        // (no viewer, details offered, sidebar collapsed) -> (F9, Ctrl+T)
        for (state, on) in [
            ((true, true, false), (true, true)),
            ((true, true, true), (true, true)),
            ((true, false, true), (true, false)),
            ((true, false, false), (false, false)),
            ((false, true, true), (false, false)),
        ] {
            assert_eq!(keys(state.0, state.1, state.2), on, "{state:?}");
        }
    }
}
