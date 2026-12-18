//! Editing an item's tags from the details: each change is one command of the core's
//! viewer, spawned on the main loop, counted for quitting, and answered with a toast when
//! it did not work (docs/design/gnome-screens.md, Saving, An edit that is not saved).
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

/// The wait for an answer after which a spinner shows.
const SPINNER_AFTER: Duration = Duration::from_secs(1);

/// One edit of an item's tags, as the toast tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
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
    CloseSuggestions,
    EmptyTagText,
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
    } else if state.suggestions {
        EscapeStep::CloseSuggestions
    } else if state.tag_text {
        EscapeStep::EmptyTagText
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

/// The edits past a second without an answer, counted by item: the spinner shows for
/// the item shown only.
#[derive(Debug, Default)]
struct Slow(HashMap<String, u32>);

impl Slow {
    fn begin(&mut self, item: &str) {
        *self.0.entry(item.to_owned()).or_default() += 1;
    }

    fn end(&mut self, item: &str) {
        if let Some(count) = self.0.get_mut(item) {
            *count -= 1;
            if *count == 0 {
                self.0.remove(item);
            }
        }
    }

    fn busy(&self, shown: Option<&str>) -> bool {
        shown.is_some_and(|item| self.0.contains_key(item))
    }
}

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
    /// Told whether a command on the item shown is slow.
    on_slow: Box<dyn Fn(bool)>,
}

impl Edits {
    pub fn new(
        viewer: Arc<ItemViewer>,
        toasts: adw::ToastOverlay,
        on_slow: Box<dyn Fn(bool)>,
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
        let busy = self.slow.borrow().busy(self.shown.borrow().as_deref());
        (self.on_slow)(busy);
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
        self.send(item, title, edit, Some(tag), None);
    }

    /// Takes the tag `tag`, called `name`, off the item `item`.
    pub fn remove(self: &Rc<Self>, item: String, title: String, tag: i64, name: String) {
        self.send(item, title, Edit::Remove { name }, None, Some(tag));
    }

    fn send(
        self: &Rc<Self>,
        item: String,
        title: String,
        edit: Edit,
        add: Option<TagToAdd>,
        remove: Option<i64>,
    ) {
        // The field is edited again: an older Try Again must not send over this.
        self.dismiss_retry();
        let this = self.clone();
        let guard = pending::app().begin();
        let is_slow = Rc::new(Cell::new(false));
        let slow = glib::timeout_add_local_once(SPINNER_AFTER, {
            let this = self.clone();
            let is_slow = is_slow.clone();
            let item = item.clone();
            move || {
                is_slow.set(true);
                this.slow.borrow_mut().begin(&item);
                this.refresh_busy();
            }
        });
        glib::spawn_future_local(async move {
            let answer = match (&add, remove) {
                (Some(tag), _) => this.viewer.add_tag(item.clone(), tag.clone()).await,
                (None, Some(tag)) => this.viewer.remove_tag(item.clone(), tag).await,
                (None, None) => Ok(()),
            };
            drop(guard);
            if is_slow.get() {
                this.slow.borrow_mut().end(&item);
                this.refresh_busy();
            } else {
                slow.remove();
            }
            if let Err(error) = answer {
                this.failed(item, title, edit, add, remove, &error);
            }
        });
    }

    fn failed(
        self: &Rc<Self>,
        item: String,
        title: String,
        edit: Edit,
        add: Option<TagToAdd>,
        remove: Option<i64>,
        error: &EditError,
    ) {
        let left =
            (self.shown.borrow().as_deref() != Some(item.as_str())).then_some(title.as_str());
        let toast_text = failure_toast(error, &edit, self.make_tags.get(), left);
        let toast = adw::Toast::new(&toast_text.text);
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
                        add.clone(),
                        remove,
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
        assert!(!slow.busy(Some("a")));
        slow.begin("a");
        slow.begin("a");
        assert!(slow.busy(Some("a")));
        assert!(!slow.busy(Some("b")));
        assert!(!slow.busy(None));
        slow.end("a");
        assert!(slow.busy(Some("a")));
        slow.end("a");
        assert!(!slow.busy(Some("a")));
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
                EscapeStep::CloseSuggestions => state.suggestions = false,
                EscapeStep::EmptyTagText => state.tag_text = false,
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
                EscapeStep::CloseSuggestions,
                EscapeStep::EmptyTagText,
                EscapeStep::FocusMedia,
                EscapeStep::LeaveFullscreen,
                EscapeStep::CloseSheet,
                EscapeStep::Back,
            ]
        );
    }

    #[test]
    fn escape_with_nothing_open_goes_back() {
        assert_eq!(escape_step(EscapeState::default()), EscapeStep::Back);
    }
}
