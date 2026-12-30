//! Editing an item from the details, its tags and the text of its rows: each change is
//! one command of the core's viewer, spawned on the main loop, counted for quitting, and
//! answered with a toast when it did not work and its item was left (docs/design/
//! gnome-screens.md, Saving, An edit that is not saved). A row of text still shown says
//! so in its own note, from the answer it is given.
//!
//! What decides is in functions without GTK: [`failure_toast`] and [`escape_step`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk::glib;
use hoard_core::upload_queue::TagToAdd;
use hoard_core::viewer::{EditError, ItemViewer};

use crate::pending;
use crate::strings;

use super::text_rows::{Change, dropped_toast};

/// The wait for an answer after which a spinner shows.
const SPINNER_AFTER: Duration = Duration::from_secs(1);

/// One edit of an item, as the toast tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The text of the row called `name`.
    Field {
        name: String,
    },
    /// A star, a day or a choice picked in the row called `name`.
    Pick {
        name: String,
    },
    /// `suggested`: the tag was chosen from the suggestions, not typed as a name.
    Add {
        name: String,
        suggested: bool,
    },
    Remove {
        name: String,
    },
}

/// What a toast says, and whether it has Try Again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastText {
    pub text: String,
    pub retry: bool,
}

/// The toast for `error` of `edit`. `make_tags` is whether the role may make tags;
/// `left` is the name (title or file name) of the item when the viewer has left it: an
/// empty name is an item with neither, and the toast then does not name it.
pub fn failure_toast(
    error: &EditError,
    edit: &Edit,
    make_tags: bool,
    left: Option<&str>,
) -> ToastText {
    let said = |text: String| ToastText { text, retry: false };
    if matches!(error, EditError::NotAllowed) {
        return said(match edit {
            Edit::Add {
                suggested: false, ..
            } if !make_tags => strings::cannot_make_tags().to_owned(),
            _ => strings::can_no_longer_edit().to_owned(),
        });
    }
    let named = left.map(|name| (!name.trim().is_empty()).then_some(name));
    let text = match (edit, named.flatten()) {
        (Edit::Field { name }, None) => strings::field_not_saved_unnamed(name),
        (Edit::Field { name }, Some(item)) => strings::field_not_saved(name, item),
        (Edit::Pick { name }, None) => strings::could_not_save_field(name),
        (Edit::Pick { name }, Some(item)) => strings::could_not_save_field_of_item(name, item),
        (Edit::Add { name, .. }, None) => strings::could_not_add_tag(name),
        (Edit::Remove { name }, None) => strings::could_not_remove_tag(name),
        (Edit::Add { name, .. }, Some(item)) => strings::could_not_add_tag_to_item(name, item),
        (Edit::Remove { name }, Some(item)) => strings::could_not_remove_tag_from_item(name, item),
    };
    // Only a failure that may pass is tried again, and not once its item is left.
    let retry =
        left.is_none() && matches!(error, EditError::NoAnswer { .. } | EditError::Failed { .. });
    ToastText { text, retry }
}

/// What the viewer's page holds that Escape looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EscapeState {
    /// One of the menus is open.
    pub menu: bool,
    /// The tag entry's suggestions are open.
    pub suggestions: bool,
    /// A date's popover or a list of choices, in the details, is open.
    pub popover: bool,
    /// The focus is in a row typed in that holds text not saved.
    pub row_text: bool,
    /// The focus is in the tag entry, which holds text that was not entered.
    pub tag_text: bool,
    pub focus_in_details: bool,
    pub fullscreen: bool,
    /// The details are a sheet, and it is open.
    pub sheet: bool,
}

/// What Escape does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscapeStep {
    CloseMenu,
    ClosePopover,
    CloseSuggestions,
    EmptyTagText,
    PutBackText,
    FocusMedia,
    LeaveFullscreen,
    CloseSheet,
    Back,
}

/// The first of Escape's steps that has something to do, in the order of
/// docs/design/gnome-screens.md, Keys in the details.
pub fn escape_step(state: EscapeState) -> EscapeStep {
    if state.menu {
        EscapeStep::CloseMenu
    } else if state.popover {
        EscapeStep::ClosePopover
    } else if state.suggestions {
        EscapeStep::CloseSuggestions
    } else if state.tag_text {
        EscapeStep::EmptyTagText
    } else if state.row_text {
        EscapeStep::PutBackText
    } else if state.focus_in_details {
        EscapeStep::FocusMedia
    } else if state.fullscreen {
        EscapeStep::LeaveFullscreen
    } else if state.sheet {
        EscapeStep::CloseSheet
    } else {
        EscapeStep::Back
    }
}

/// The lane of the tags, in [`Slow`]; a row's is its field's key.
pub const TAGS: &str = "tags";

/// The edits past a second without an answer, counted by item and lane (the tags, or a
/// field by its key): a spinner shows at the end of the place the edit is of, for the
/// item shown only.
#[derive(Debug, Default)]
struct Slow(HashMap<(String, String), u32>);

impl Slow {
    fn begin(&mut self, item: &str, lane: &str) {
        *self
            .0
            .entry((item.to_owned(), lane.to_owned()))
            .or_default() += 1;
    }

    fn end(&mut self, item: &str, lane: &str) {
        let key = (item.to_owned(), lane.to_owned());
        if let Some(count) = self.0.get_mut(&key) {
            *count -= 1;
            if *count == 0 {
                self.0.remove(&key);
            }
        }
    }

    fn busy(&self, shown: Option<&str>, lane: &str) -> bool {
        shown.is_some_and(|item| self.0.contains_key(&(item.to_owned(), lane.to_owned())))
    }
}

/// What a command does.
#[derive(Clone, Debug)]
enum Command {
    Add(TagToAdd),
    Remove(i64),
    Field { key: String, change: Change },
}

impl Command {
    fn lane(&self) -> &str {
        match self {
            Command::Field { key, .. } => key,
            _ => TAGS,
        }
    }
}

/// Told the answer to a command on a field, before any toast. It says whether the row
/// took a failure: one it did not is a toast.
pub type Answered = Box<dyn FnOnce(&Result<(), EditError>) -> bool>;

/// The commands that edit the tags of an item, begun from the details.
pub struct Edits {
    viewer: Arc<ItemViewer>,
    toasts: adw::ToastOverlay,
    /// The id of the item the viewer shows.
    shown: RefCell<Option<String>>,
    make_tags: Cell<bool>,
    /// The toast with Try Again that is up.
    retry: RefCell<Option<adw::Toast>>,
    slow: RefCell<Slow>,
    /// Told that a command on the item shown became slow or was answered, or the item
    /// shown changed: what is busy is asked of [`Edits::busy`].
    on_slow: Box<dyn Fn()>,
}

impl Edits {
    pub fn new(
        viewer: Arc<ItemViewer>,
        toasts: adw::ToastOverlay,
        on_slow: Box<dyn Fn()>,
    ) -> Rc<Edits> {
        Rc::new(Edits {
            viewer,
            toasts,
            shown: RefCell::new(None),
            make_tags: Cell::new(false),
            retry: RefCell::new(None),
            slow: RefCell::default(),
            on_slow,
        })
    }

    pub fn set_make_tags(&self, make_tags: bool) {
        self.make_tags.set(make_tags);
    }

    /// The viewer shows `item` now: a toast that tries again an edit of another is gone.
    pub fn shows(&self, item: Option<String>) {
        if *self.shown.borrow() != item {
            self.dismiss_retry();
            *self.shown.borrow_mut() = item;
            self.refresh_busy();
        }
    }

    fn refresh_busy(&self) {
        (self.on_slow)();
    }

    /// A toast that text typed in the rows called `fields` of the item named `item` was
    /// dropped, when the item was left or the row went.
    pub fn dropped(&self, fields: &[String], item: &str) {
        if let Some(text) = dropped_toast(fields, item) {
            let toast = adw::Toast::new(&text);
            toast.set_use_markup(false);
            self.toasts.add_toast(toast);
        }
    }

    /// Whether a command of `lane` ([`TAGS`], or a field's key) on the item shown is
    /// past a second without an answer.
    pub fn busy(&self, lane: &str) -> bool {
        self.slow
            .borrow()
            .busy(self.shown.borrow().as_deref(), lane)
    }

    fn dismiss_retry(&self) {
        if let Some(toast) = self.retry.borrow_mut().take() {
            toast.dismiss();
        }
    }

    /// Adds `tag` to the item `item`, named `title` for a toast that comes late.
    pub fn add(
        self: &Rc<Self>,
        item: String,
        title: String,
        tag: TagToAdd,
        name: String,
        suggested: bool,
    ) {
        let edit = Edit::Add { name, suggested };
        self.send(item, title, edit, Command::Add(tag), None);
    }

    /// Takes the tag `tag`, called `name`, off the item `item`.
    pub fn remove(self: &Rc<Self>, item: String, title: String, tag: i64, name: String) {
        self.send(
            item,
            title,
            Edit::Remove { name },
            Command::Remove(tag),
            None,
        );
    }

    /// Sets or clears the field `key` of the item `item`, whose row is called `name`,
    /// `title` naming the item for a toast that comes late. `answered` is told first,
    /// and a failure is a toast only when the item has been left.
    pub fn field(
        self: &Rc<Self>,
        item: String,
        title: String,
        (key, name): (String, String),
        change: Change,
        answered: Answered,
    ) {
        let edit = Edit::Field { name };
        self.send(
            item,
            title,
            edit,
            Command::Field { key, change },
            Some(answered),
        );
    }

    /// Sets or clears the field `key` of the item `item` as a pick of the row called
    /// `name`: a failure is always a toast, which tries it again when it may pass.
    pub fn pick(
        self: &Rc<Self>,
        item: String,
        title: String,
        (key, name): (String, String),
        change: Change,
    ) {
        let edit = Edit::Pick { name };
        self.send(item, title, edit, Command::Field { key, change }, None);
    }

    fn send(
        self: &Rc<Self>,
        item: String,
        title: String,
        edit: Edit,
        command: Command,
        answered: Option<Answered>,
    ) {
        // The field is edited again: an older Try Again must not send over this.
        self.dismiss_retry();
        let this = self.clone();
        let guard = pending::app().begin();
        let is_slow = Rc::new(Cell::new(false));
        let lane = command.lane().to_owned();
        let slow = glib::timeout_add_local_once(SPINNER_AFTER, {
            let this = self.clone();
            let is_slow = is_slow.clone();
            let item = item.clone();
            let lane = lane.clone();
            move || {
                is_slow.set(true);
                this.slow.borrow_mut().begin(&item, &lane);
                this.refresh_busy();
            }
        });
        glib::spawn_future_local(async move {
            let answer = match &command {
                Command::Add(tag) => this.viewer.add_tag(item.clone(), tag.clone()).await,
                Command::Remove(tag) => this.viewer.remove_tag(item.clone(), *tag).await,
                Command::Field { key, change } => match change {
                    Change::Set(value) => {
                        this.viewer
                            .set_field(item.clone(), key.clone(), value.clone())
                            .await
                    }
                    Change::Clear => this.viewer.clear_field(item.clone(), key.clone()).await,
                },
            };
            drop(guard);
            if is_slow.get() {
                this.slow.borrow_mut().end(&item, &lane);
                this.refresh_busy();
            } else {
                slow.remove();
            }
            let handled = answered.is_some_and(|answered| answered(&answer));
            if let Err(error) = answer {
                this.failed(item, title, edit, command, &error, handled);
            }
        });
    }

    fn failed(
        self: &Rc<Self>,
        item: String,
        title: String,
        edit: Edit,
        command: Command,
        error: &EditError,
        handled: bool,
    ) {
        let left =
            (self.shown.borrow().as_deref() != Some(item.as_str())).then_some(title.as_str());
        // A row of text still on its item says so itself; an item that is gone needs no
        // words.
        let gone = matches!(error, EditError::Gone);
        if (matches!(edit, Edit::Field { .. }) && (handled || gone))
            || (matches!(edit, Edit::Pick { .. }) && gone)
        {
            return;
        }
        let toast_text = failure_toast(error, &edit, self.make_tags.get(), left);
        let toast = adw::Toast::new(&toast_text.text);
        toast.set_use_markup(false);
        if toast_text.retry {
            toast.set_button_label(Some(strings::try_again()));
            // Weak, so that a toast left up does not keep the edits, and through them the
            // viewer, alive.
            let weak = Rc::downgrade(self);
            toast.connect_button_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.retry.borrow_mut().take();
                    this.send(
                        item.clone(),
                        title.clone(),
                        edit.clone(),
                        command.clone(),
                        None,
                    );
                }
            });
            toast.connect_dismissed({
                let weak = Rc::downgrade(self);
                move |toast| {
                    if let Some(this) = weak.upgrade() {
                        let mut slot = this.retry.borrow_mut();
                        if slot.as_ref() == Some(toast) {
                            slot.take();
                        }
                    }
                }
            });
            self.dismiss_retry();
            *self.retry.borrow_mut() = Some(toast.clone());
        }
        self.toasts.add_toast(toast);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(suggested: bool) -> Edit {
        Edit::Add {
            name: "ink".to_owned(),
            suggested,
        }
    }

    fn remove() -> Edit {
        Edit::Remove {
            name: "ink".to_owned(),
        }
    }

    fn no_answer() -> EditError {
        EditError::NoAnswer {
            detail: String::new(),
        }
    }

    #[test]
    fn a_failure_that_may_pass_has_try_again() {
        for error in [
            no_answer(),
            EditError::Failed {
                detail: String::new(),
            },
        ] {
            let toast = failure_toast(&error, &add(true), true, None);
            assert_eq!(toast.text, "Couldn't add the tag “ink”");
            assert!(toast.retry);
        }
        let toast = failure_toast(&no_answer(), &remove(), true, None);
        assert_eq!(toast.text, "Couldn't remove the tag “ink”");
        assert!(toast.retry);
    }

    #[test]
    fn no_library_is_not_tried_again() {
        let toast = failure_toast(&EditError::NoLibrary, &add(true), true, None);
        assert_eq!(toast.text, "Couldn't add the tag “ink”");
        assert!(!toast.retry);
    }

    #[test]
    fn an_item_with_no_name_is_not_named() {
        for name in ["", "  "] {
            let toast = failure_toast(&no_answer(), &add(true), true, Some(name));
            assert_eq!(toast.text, "Couldn't add the tag “ink”");
            assert!(!toast.retry);
        }
    }

    #[test]
    fn the_spinner_counts_slow_edits_by_item() {
        let mut slow = Slow::default();
        assert!(!slow.busy(Some("a"), TAGS));
        slow.begin("a", TAGS);
        slow.begin("a", TAGS);
        slow.begin("a", "source");
        assert!(slow.busy(Some("a"), TAGS));
        assert!(slow.busy(Some("a"), "source"));
        assert!(!slow.busy(Some("a"), "artist"));
        assert!(!slow.busy(Some("b"), TAGS));
        assert!(!slow.busy(None, TAGS));
        slow.end("a", TAGS);
        assert!(slow.busy(Some("a"), TAGS));
        slow.end("a", TAGS);
        assert!(!slow.busy(Some("a"), TAGS));
        slow.end("a", "source");
        assert!(!slow.busy(Some("a"), "source"));
    }

    #[test]
    fn a_refusal_says_the_same_with_no_button() {
        for error in [
            EditError::Refused {
                detail: String::new(),
            },
            EditError::Gone,
            EditError::NotValid {
                problem: hoard_core::viewer::ValueProblem::Empty,
            },
        ] {
            let toast = failure_toast(&error, &remove(), true, None);
            assert_eq!(toast.text, "Couldn't remove the tag “ink”");
            assert!(!toast.retry);
        }
    }

    #[test]
    fn not_allowed_is_about_making_tags_or_about_editing() {
        let toast = failure_toast(&EditError::NotAllowed, &add(false), false, None);
        assert_eq!(toast.text, "You can't make new tags in this library");
        assert!(!toast.retry);
        // A suggestion is no new tag, nor is a name when the role may make tags.
        for (edit, make) in [(add(true), false), (add(false), true), (remove(), false)] {
            let toast = failure_toast(&EditError::NotAllowed, &edit, make, None);
            assert_eq!(toast.text, "You can no longer edit items in this library");
            assert!(!toast.retry);
        }
    }

    #[test]
    fn after_the_item_was_left_the_toast_names_it_and_has_no_button() {
        let item = Some("Red panda, study 3");
        let toast = failure_toast(&no_answer(), &add(true), true, item);
        assert_eq!(
            toast.text,
            "Couldn't add the tag “ink” to “Red panda, study 3”"
        );
        assert!(!toast.retry);
        let toast = failure_toast(&no_answer(), &remove(), true, item);
        assert_eq!(
            toast.text,
            "Couldn't remove the tag “ink” from “Red panda, study 3”"
        );
        assert!(!toast.retry);
    }

    #[test]
    fn escape_goes_through_its_steps_in_order() {
        let mut state = EscapeState {
            menu: true,
            suggestions: true,
            popover: true,
            row_text: true,
            tag_text: true,
            focus_in_details: true,
            fullscreen: true,
            sheet: true,
        };
        let mut steps = Vec::new();
        loop {
            let step = escape_step(state);
            steps.push(step);
            match step {
                EscapeStep::CloseMenu => state.menu = false,
                EscapeStep::ClosePopover => state.popover = false,
                EscapeStep::CloseSuggestions => state.suggestions = false,
                EscapeStep::EmptyTagText => state.tag_text = false,
                EscapeStep::PutBackText => state.row_text = false,
                EscapeStep::FocusMedia => state.focus_in_details = false,
                EscapeStep::LeaveFullscreen => state.fullscreen = false,
                EscapeStep::CloseSheet => state.sheet = false,
                EscapeStep::Back => break,
            }
        }
        assert_eq!(
            steps,
            [
                EscapeStep::CloseMenu,
                EscapeStep::ClosePopover,
                EscapeStep::CloseSuggestions,
                EscapeStep::EmptyTagText,
                EscapeStep::PutBackText,
                EscapeStep::FocusMedia,
                EscapeStep::LeaveFullscreen,
                EscapeStep::CloseSheet,
                EscapeStep::Back,
            ]
        );
    }

    #[test]
    fn escape_puts_back_a_rows_text_before_it_leaves_the_details() {
        let state = EscapeState {
            row_text: true,
            focus_in_details: true,
            ..EscapeState::default()
        };
        assert_eq!(escape_step(state), EscapeStep::PutBackText);
        let state = EscapeState {
            row_text: false,
            ..state
        };
        assert_eq!(escape_step(state), EscapeStep::FocusMedia);
    }

    #[test]
    fn text_not_saved_after_its_item_was_left_says_so_with_no_button() {
        let edit = Edit::Field {
            name: "Source".to_owned(),
        };
        let toast = failure_toast(&no_answer(), &edit, true, Some("Red panda, study 3"));
        assert_eq!(toast.text, "“Source” of “Red panda, study 3” was not saved");
        assert!(!toast.retry);
        let toast = failure_toast(&no_answer(), &edit, true, Some(" "));
        assert_eq!(toast.text, "“Source” was not saved");
        let toast = failure_toast(&EditError::NotAllowed, &edit, true, Some("X"));
        assert_eq!(toast.text, "You can no longer edit items in this library");
    }

    #[test]
    fn a_pick_that_failed_says_the_row_could_not_be_saved() {
        let edit = Edit::Pick {
            name: "Rating".to_owned(),
        };
        for error in [
            no_answer(),
            EditError::Failed {
                detail: String::new(),
            },
        ] {
            let toast = failure_toast(&error, &edit, true, None);
            assert_eq!(toast.text, "Couldn't save “Rating”");
            assert!(toast.retry);
        }
        // A refusal has no button, and a pick the core finds not valid is met as one.
        for error in [
            EditError::Refused {
                detail: String::new(),
            },
            EditError::NotValid {
                problem: hoard_core::viewer::ValueProblem::WrongType,
            },
        ] {
            let toast = failure_toast(&error, &edit, true, None);
            assert_eq!(toast.text, "Couldn't save “Rating”");
            assert!(!toast.retry);
        }
        let toast = failure_toast(&EditError::NotAllowed, &edit, true, None);
        assert_eq!(toast.text, "You can no longer edit items in this library");
        assert!(!toast.retry);
    }

    #[test]
    fn a_pick_that_failed_after_its_item_was_left_names_it_with_no_button() {
        let edit = Edit::Pick {
            name: "Rating".to_owned(),
        };
        let toast = failure_toast(&no_answer(), &edit, true, Some("Red panda, study 3"));
        assert_eq!(toast.text, "Couldn't save “Rating” of “Red panda, study 3”");
        assert!(!toast.retry);
        let toast = failure_toast(&no_answer(), &edit, true, Some(""));
        assert_eq!(toast.text, "Couldn't save “Rating”");
        assert!(!toast.retry);
        let toast = failure_toast(&EditError::NotAllowed, &edit, true, Some("X"));
        assert_eq!(toast.text, "You can no longer edit items in this library");
    }

    #[test]
    fn escape_closes_an_open_popover_before_anything_but_a_menu() {
        let state = EscapeState {
            popover: true,
            suggestions: true,
            row_text: true,
            focus_in_details: true,
            ..EscapeState::default()
        };
        assert_eq!(escape_step(state), EscapeStep::ClosePopover);
        let state = EscapeState {
            menu: true,
            ..state
        };
        assert_eq!(escape_step(state), EscapeStep::CloseMenu);
        let state = EscapeState {
            menu: false,
            popover: false,
            ..state
        };
        assert_eq!(escape_step(state), EscapeStep::CloseSuggestions);
    }

    #[test]
    fn escape_with_nothing_open_goes_back() {
        assert_eq!(escape_step(EscapeState::default()), EscapeStep::Back);
    }
}
