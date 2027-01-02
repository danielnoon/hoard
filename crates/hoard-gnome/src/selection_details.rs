//! The details of a selection (docs/design/gnome-screens.md, The details of a selection):
//! the count and the tags, drawn into a toolbar view with a header of its own.
//!
//! It is one widget, which the window moves between the end pane beside the grid and the
//! sheet over it. What it shows comes from [`body`], without GTK.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use hoard_api::SELECTION_IDS;
use hoard_core::grid::{PathStep, SelectionSize, SelectionState, SelectionSummaryState};
use hoard_core::query::QueryEditor;
use hoard_core::shell::Place;
use hoard_core::upload_queue::TagToAdd;
use hoard_core::viewer::DetailsTag;

use crate::item_states::Run;
use crate::strings;
use crate::tag_entry::{DetailsEvents, TagEntry};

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

/// The tags whose chips were taken off, and stay away while an older summary shows.
#[derive(Debug, Default)]
pub struct Removed {
    /// The selection they were taken off.
    version: u64,
    ids: HashSet<i64>,
}

impl Removed {
    /// The chips of `tags`, what the selection of `version` is known to share. A tag that
    /// is no more among them is forgotten, and all are for another selection; `read` is
    /// false while the summary is being read, and forgets nothing.
    pub fn filter(&mut self, version: u64, tags: Vec<DetailsTag>, read: bool) -> Vec<DetailsTag> {
        if self.version != version {
            self.version = version;
            self.ids.clear();
        }
        if read {
            self.ids.retain(|id| tags.iter().any(|tag| tag.id == *id));
        }
        tags.into_iter()
            .filter(|tag| !self.ids.contains(&tag.id))
            .collect()
    }

    /// Takes the chip of tag `id` off the selection of `version`, if it is the one shown.
    pub fn hide(&mut self, version: u64, id: i64) {
        if self.version == version {
            self.ids.insert(id);
        }
    }

    /// Brings the chip back.
    pub fn unhide(&mut self, id: i64) {
        self.ids.remove(&id);
    }
}

/// What the pane asks of the window.
pub struct PaneEvents {
    /// A tag was entered: the tag, its name, and whether it was chosen from the
    /// suggestions.
    pub add: Box<dyn Fn(TagToAdd, String, bool)>,
    /// A chip's × was pressed, or a tag entered in Remove a Tag: its id and name.
    pub remove: Box<dyn Fn(i64, String)>,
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
    removed: RefCell<Removed>,
    /// The selection shown last, to show again when a chip goes or comes back.
    selection: RefCell<Option<SelectionState>>,
    /// The spinner's wait, and whether it has ended.
    wait: RefCell<Option<glib::SourceId>>,
    waited: Cell<bool>,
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
        );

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
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            // A sheet is as tall as what is in it, up to what the window leaves.
            .propagate_natural_height(true)
            .child(&sections)
            .build();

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
        stack.add_named(&scrolled, Some(SECTIONS));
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

        let root = adw::ToolbarView::builder().content(&stack).build();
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
            removed: RefCell::default(),
            selection: RefCell::new(None),
            wait: RefCell::new(None),
            waited: Cell::new(false),
        })
    }

    pub fn widget(&self) -> &adw::ToolbarView {
        &self.root
    }

    pub fn header(&self) -> &adw::HeaderBar {
        &self.header
    }

    /// The most height the sections ask for, which is what a sheet is: they scroll past
    /// it. `None` for the pane beside the grid, which has all the height.
    pub fn set_max_height(&self, height: Option<i32>) {
        self.scrolled.set_max_content_height(height.unwrap_or(-1));
    }

    pub fn set_may_make(&self, may_make: bool) {
        self.entry.set_may_make(may_make);
    }

    /// Shows what `selection` is.
    pub fn show(self: &Rc<Self>, selection: &SelectionState) {
        *self.selection.borrow_mut() = Some(selection.clone());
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
                let tags =
                    self.removed
                        .borrow_mut()
                        .filter(selection.version, tags.clone(), !reading);
                self.entry.update(Some(SELECTION.to_owned()), &tags);
                SECTIONS
            }
        };
        if page != SECTIONS {
            self.close_suggestions();
        }
        self.stack.set_visible_child_name(page);
    }

    /// Takes the chip of tag `id` off the selection of `version`, or with `hidden` false
    /// brings it back.
    pub fn set_chip_hidden(self: &Rc<Self>, version: u64, id: i64, hidden: bool) {
        if hidden {
            self.removed.borrow_mut().hide(version, id);
        } else {
            self.removed.borrow_mut().unhide(id);
        }
        let selection = self.selection.borrow().clone();
        if let Some(selection) = selection {
            self.show(&selection);
        }
    }

    /// Starts the spinner's wait while the summary is `reading`, and ends it once it is not.
    fn wait_for(self: &Rc<Self>, reading: bool) {
        if !reading {
            if let Some(timer) = self.wait.borrow_mut().take() {
                timer.remove();
            }
            self.waited.set(false);
        } else if !self.waited.get() && self.wait.borrow().is_none() {
            let pane = Rc::downgrade(self);
            let timer = glib::timeout_add_local_once(SPINNER_AFTER, move || {
                if let Some(pane) = pane.upgrade() {
                    pane.wait.borrow_mut().take();
                    pane.waited.set(true);
                    pane.spinner.set_visible(true);
                }
            });
            *self.wait.borrow_mut() = Some(timer);
        }
        self.spinner.set_visible(reading && self.waited.get());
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

    #[test]
    fn a_chip_taken_off_stays_away_while_an_older_summary_shows() {
        let mut removed = Removed::default();
        let tags = || vec![tag(1), tag(2)];
        assert_eq!(removed.filter(1, tags(), true), tags());
        removed.hide(1, 1);
        assert_eq!(removed.filter(1, tags(), true), [tag(2)]);
        assert_eq!(removed.filter(1, tags(), true), [tag(2)]);
        // A failure, or an Undo: it is back.
        removed.unhide(1);
        assert_eq!(removed.filter(1, tags(), true), tags());
        // Once a summary lacks it, one with it again, another device's, shows it.
        removed.hide(1, 1);
        removed.filter(1, vec![tag(2)], true);
        assert_eq!(removed.filter(1, tags(), true), tags());
        // A read that is not yet answered forgets nothing.
        removed.hide(1, 1);
        removed.filter(1, Vec::new(), false);
        assert_eq!(removed.filter(1, tags(), true), [tag(2)]);
        // Another selection's chips are its own, and a hide for the one before is none.
        assert_eq!(removed.filter(2, tags(), true), tags());
        removed.hide(1, 2);
        assert_eq!(removed.filter(2, tags(), true), tags());
    }

    #[test]
    fn a_read_and_a_change_of_the_selection_keep_the_text_typed() {
        // The tag entry empties its text for another item, and the selection is one.
        let mut target = crate::tag_entry::Target::default();
        assert!(!target.set(Some(SELECTION.to_owned())));
        assert!(!target.set(Some(SELECTION.to_owned())));
    }
}
