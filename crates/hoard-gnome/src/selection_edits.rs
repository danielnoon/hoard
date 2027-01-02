//! Editing the tags of every selected item (docs/design/gnome-screens.md, The details of a
//! selection): the toasts, the question and the failures in functions without GTK, and
//! [`SelectionEdits`], which sends the commands. Beside [`crate::selection_actions`], and
//! in its manner.

use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use hoard_core::grid::{GridModel, Selected, SelectionSize};
use hoard_core::shell::{Edited, ShellModel};
use hoard_core::upload_queue::TagToAdd;
use hoard_core::viewer::{EditError, SelectionEdit};

use crate::item_states::{ItemStates, Question};
use crate::pending;
use crate::selection_actions::{self, First, SelectionToast};
use crate::selection_details::Of;
use crate::strings;

/// An edit of the selected items' tags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagEdit {
    /// `suggested`: the tag was chosen from the suggestions, not typed as a name.
    Add {
        tag: TagToAdd,
        name: String,
        suggested: bool,
    },
    Remove {
        id: i64,
        name: String,
    },
}

impl TagEdit {
    pub fn name(&self) -> &str {
        match self {
            TagEdit::Add { name, .. } | TagEdit::Remove { name, .. } => name,
        }
    }

    fn request(&self) -> SelectionEdit {
        match self {
            TagEdit::Add { tag, .. } => SelectionEdit::AddTag { tag: tag.clone() },
            TagEdit::Remove { id, .. } => SelectionEdit::RemoveTag { tag: *id },
        }
    }
}

/// Where an edit stands, for its tag's chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Sent,
    /// Answered, with the tag's id as the library has it.
    Done {
        tag: Option<i64>,
    },
    Failed,
    Undone,
}

/// The tag whose chip `edit` takes off (`true`) or brings back at `step`.
pub fn chip_after(edit: &TagEdit, step: Step) -> Option<(i64, bool)> {
    match edit {
        TagEdit::Remove { id, .. } => match step {
            Step::Sent => Some((*id, true)),
            Step::Failed | Step::Undone => Some((*id, false)),
            Step::Done { .. } => None,
        },
        TagEdit::Add { tag, .. } => match (tag, step) {
            (TagToAdd::Existing { id }, Step::Sent) => Some((*id, false)),
            (TagToAdd::New { .. }, Step::Done { tag }) => tag.map(|id| (id, false)),
            _ => None,
        },
    }
}

/// What could not be done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What<'a> {
    Edit(&'a TagEdit),
    Undo,
}

/// The toast that says `edit` changed `count` items; `name` is the tag's as the library has
/// it.
pub fn done_toast(edit: &TagEdit, name: &str, count: u64, can_undo: bool) -> SelectionToast {
    if count == 0 {
        return selection_actions::nothing_changed();
    }
    let text = match edit {
        TagEdit::Add { .. } => strings::tag_added_to_items(name, count),
        TagEdit::Remove { .. } => strings::tag_removed_from_items(name, count),
    };
    SelectionToast {
        text,
        button: can_undo.then(strings::undo),
        stays: can_undo,
    }
}

/// The toast for `error` of `what`. One for an Undo that can be tried again stays, as the
/// toast it took the place of did. `may_make` is whether the role may make tags.
pub fn failure(error: &EditError, what: What<'_>, may_make: bool) -> SelectionToast {
    match error {
        EditError::TooMany => selection_actions::too_many(),
        EditError::ResultChanged => SelectionToast::plain(strings::collection_changed()),
        EditError::NotAllowed => SelectionToast::plain(match what {
            // The refusal of a new tag's name, which may be an alias of one there is.
            What::Edit(TagEdit::Add {
                suggested: false, ..
            }) if !may_make => strings::cannot_make_tags(),
            _ => strings::can_no_longer_edit(),
        }),
        _ => {
            let text = match what {
                What::Edit(edit @ TagEdit::Add { .. }) => {
                    strings::could_not_add_tag_to_selected(edit.name())
                }
                What::Edit(edit @ TagEdit::Remove { .. }) => {
                    strings::could_not_remove_tag_from_selected(edit.name())
                }
                What::Undo => strings::could_not_undo().to_owned(),
            };
            let retry = matches!(error, EditError::NoAnswer { .. } | EditError::Failed { .. });
            SelectionToast {
                text,
                button: retry.then(strings::try_again),
                stays: retry && what == What::Undo,
            }
        }
    }
}

/// What is asked before `edit` of more items than have an Undo.
pub fn question(edit: &TagEdit, count: u64) -> Question {
    let (heading, confirm) = match edit {
        TagEdit::Add { name, .. } => (
            strings::add_tag_to_items_question(name, count),
            strings::add(),
        ),
        TagEdit::Remove { name, .. } => (
            strings::remove_tag_from_items_question(name, count),
            strings::remove(),
        ),
    };
    Question {
        heading,
        body: strings::too_many_to_undo_body().into(),
        confirm,
    }
}

/// What comes before `edit` of `count` items in a selection of `size`.
fn first(edit: &TagEdit, size: SelectionSize, count: u64) -> First {
    match size {
        SelectionSize::TooMany => First::Refuse,
        SelectionSize::BeyondUndo => {
            First::Ask(question(edit, count), adw::ResponseAppearance::Default)
        }
        SelectionSize::Fits => First::Send,
    }
}

/// An edit and the selected items it was made for.
#[derive(Clone)]
struct Taken {
    edit: TagEdit,
    of: Arc<Selected>,
    /// The selection's version then, for the chip to go only from that selection.
    version: u64,
    grid: Arc<GridModel>,
}

/// Told that the chip of a tag is to go from this selection, or with `false` to come
/// back.
pub type OnChip = Box<dyn Fn(Of, i64, bool)>;

/// The window's edits of a selection.
pub struct SelectionEdits {
    shell: Arc<ShellModel>,
    /// Whose questions and toast these use.
    states: Rc<ItemStates>,
    may_make: Box<dyn Fn() -> bool>,
    on_chip: OnChip,
}

impl SelectionEdits {
    pub fn new(
        shell: Arc<ShellModel>,
        states: Rc<ItemStates>,
        may_make: impl Fn() -> bool + 'static,
        on_chip: OnChip,
    ) -> Rc<SelectionEdits> {
        Rc::new(SelectionEdits {
            shell,
            states,
            may_make: Box::new(may_make),
            on_chip,
        })
    }

    /// Makes `edit` of what is selected in `grid` now, asking first where that is due.
    /// Nothing with nothing selected. The mode and the selection stay.
    pub fn edit(self: &Rc<Self>, edit: TagEdit, grid: Arc<GridModel>) {
        let state = grid.state();
        let (Some(selection), Some(of)) = (state.selection, grid.selected()) else {
            return;
        };
        let first = first(&edit, selection.size, of.count());
        let taken = Taken {
            edit,
            of,
            version: selection.version,
            grid,
        };
        match first {
            First::Refuse => {
                self.say(selection_actions::too_many(), false, || {});
            }
            First::Ask(question, appearance) => {
                let this = Rc::downgrade(self);
                self.states.ask(
                    question,
                    appearance,
                    move |_| {
                        if let Some(this) = this.upgrade() {
                            this.send(taken);
                        }
                    },
                    || {},
                );
            }
            First::Send => self.send(taken),
        }
    }

    fn send(self: &Rc<Self>, taken: Taken) {
        let guard = pending::app().begin();
        self.chip(&taken, Step::Sent);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let result = this
                .shell
                .edit_selected(taken.of.clone(), taken.edit.request())
                .await;
            drop(guard);
            match result {
                Ok(edited) => this.done(&taken, edited),
                Err(error) => {
                    this.chip(&taken, Step::Failed);
                    if error == EditError::ResultChanged {
                        taken.grid.reload();
                    }
                    let toast = failure(&error, What::Edit(&taken.edit), (this.may_make)());
                    let again = Rc::downgrade(&this);
                    this.say(toast, false, move || {
                        if let Some(this) = again.upgrade() {
                            this.send(taken.clone());
                        }
                    });
                }
            }
        });
    }

    /// Says what was done, with Undo where there is one.
    fn done(self: &Rc<Self>, taken: &Taken, edited: Arc<Edited>) {
        let tag = edited.tag();
        self.chip(
            taken,
            Step::Done {
                tag: tag.as_ref().map(|tag| tag.id),
            },
        );
        let name = tag.as_ref().map_or(taken.edit.name(), |tag| &tag.name);
        let toast = done_toast(&taken.edit, name, edited.count(), edited.can_undo());
        let keys = toast.button.is_some();
        let this = Rc::downgrade(self);
        let taken = taken.clone();
        self.say(toast, keys, move || {
            if let Some(this) = this.upgrade() {
                this.chip(&taken, Step::Undone);
                this.undo(edited.clone());
            }
        });
    }

    /// Asks for the chip what `step` of the edit `taken` asks of it.
    fn chip(&self, taken: &Taken, step: Step) {
        if let Some((id, hidden)) = chip_after(&taken.edit, step) {
            (self.on_chip)(Of::new(&taken.grid, taken.version), id, hidden);
        }
    }

    /// Says that the tag called `name` could not be looked up, and so not removed.
    pub fn say_unknown(&self, name: &str) {
        let text = strings::could_not_remove_tag_from_selected(name);
        self.say(SelectionToast::plain(text), false, || {});
    }

    fn undo(self: &Rc<Self>, edited: Arc<Edited>) {
        let guard = pending::app().begin();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let result = this.shell.undo_edit(edited.clone()).await;
            drop(guard);
            match result {
                Ok(0) => this.say(selection_actions::nothing_changed(), false, || {}),
                Ok(_) => {}
                Err(error) => {
                    let toast = failure(&error, What::Undo, (this.may_make)());
                    let keys = toast.button.is_some();
                    let again = Rc::downgrade(&this);
                    this.say(toast, keys, move || {
                        if let Some(this) = again.upgrade() {
                            this.undo(edited.clone());
                        }
                    });
                }
            }
        });
    }

    fn say(&self, said: SelectionToast, keys: bool, pressed: impl Fn() + 'static) {
        selection_actions::say(&self.states, said, false, keys, pressed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(suggested: bool) -> TagEdit {
        TagEdit::Add {
            tag: TagToAdd::New {
                name: "sketch".into(),
            },
            name: "sketch".into(),
            suggested,
        }
    }

    fn remove() -> TagEdit {
        TagEdit::Remove {
            id: 1,
            name: "sketch".into(),
        }
    }

    fn toast(text: &str, button: Option<&'static str>, stays: bool) -> SelectionToast {
        SelectionToast {
            text: text.into(),
            button,
            stays,
        }
    }

    #[test]
    fn what_each_step_of_an_edit_asks_of_the_chip() {
        let removed = remove();
        assert_eq!(chip_after(&removed, Step::Sent), Some((1, true)));
        assert_eq!(chip_after(&removed, Step::Done { tag: Some(1) }), None);
        assert_eq!(chip_after(&removed, Step::Failed), Some((1, false)));
        assert_eq!(chip_after(&removed, Step::Undone), Some((1, false)));
        // An add ends the hiding of its tag: at once where its id is known, and else once
        // the library has answered with it.
        let known = TagEdit::Add {
            tag: TagToAdd::Existing { id: 1 },
            name: "sketch".into(),
            suggested: true,
        };
        assert_eq!(chip_after(&known, Step::Sent), Some((1, false)));
        assert_eq!(chip_after(&known, Step::Done { tag: Some(1) }), None);
        let typed = add(false);
        assert_eq!(chip_after(&typed, Step::Sent), None);
        assert_eq!(
            chip_after(&typed, Step::Done { tag: Some(7) }),
            Some((7, false))
        );
        for step in [Step::Failed, Step::Undone] {
            assert_eq!(chip_after(&known, step), None);
        }
    }

    #[test]
    fn each_edit_says_what_it_changed() {
        let undo = Some("Undo");
        for (edit, one, twelve) in [
            (
                add(true),
                "“sketch” added to 1 item",
                "“sketch” added to 12 items",
            ),
            (
                remove(),
                "“sketch” removed from 1 item",
                "“sketch” removed from 12 items",
            ),
        ] {
            for (count, text) in [(1, one), (12, twelve)] {
                assert_eq!(
                    done_toast(&edit, "sketch", count, true),
                    toast(text, undo, true)
                );
                assert_eq!(
                    done_toast(&edit, "sketch", count, false),
                    toast(text, None, false)
                );
            }
            for can_undo in [true, false] {
                assert_eq!(
                    done_toast(&edit, "sketch", 0, can_undo),
                    toast("No items were changed", None, false)
                );
            }
        }
    }

    #[test]
    fn each_failure_has_its_sentence_and_button() {
        let again = Some("Try Again");
        let detail = || "x".to_owned();
        let passing = [
            EditError::NoAnswer { detail: detail() },
            EditError::Failed { detail: detail() },
        ];
        let lasting = [
            EditError::NoLibrary,
            EditError::Gone,
            EditError::Refused { detail: detail() },
            EditError::NotValid {
                problem: hoard_core::viewer::ValueProblem::ControlCharacter,
            },
        ];
        let adding = add(false);
        let removing = remove();
        for (what, text) in [
            (
                What::Edit(&adding),
                "Couldn't add “sketch” to the selected items",
            ),
            (
                What::Edit(&removing),
                "Couldn't remove “sketch” from the selected items",
            ),
            (What::Undo, "Couldn't undo that"),
        ] {
            let stays = what == What::Undo;
            for error in &passing {
                assert_eq!(failure(error, what, true), toast(text, again, stays));
            }
            for error in &lasting {
                assert_eq!(failure(error, what, true), toast(text, None, false));
            }
            let role = "You can no longer edit items in this library";
            assert_eq!(
                failure(&EditError::NotAllowed, what, true),
                toast(role, None, false)
            );
            assert_eq!(
                failure(&EditError::ResultChanged, what, true),
                toast(
                    "This collection has changed. Select the items again.",
                    None,
                    false
                )
            );
            assert_eq!(
                failure(&EditError::TooMany, what, true),
                selection_actions::too_many()
            );
        }
        // A name typed by a role that may not make tags, and that is no tag.
        assert_eq!(
            failure(&EditError::NotAllowed, What::Edit(&adding), false),
            toast(strings::cannot_make_tags(), None, false)
        );
        for edit in [add(true), remove()] {
            assert_eq!(
                failure(&EditError::NotAllowed, What::Edit(&edit), false),
                toast("You can no longer edit items in this library", None, false)
            );
        }
    }

    #[test]
    fn what_comes_before_each_edit_by_the_size_of_the_selection() {
        use SelectionSize::{BeyondUndo, Fits, TooMany};
        let body =
            "This is too many items to undo at once. Each can still be changed back by hand.";
        for (edit, count, heading, confirm) in [
            (add(true), 250_000, "Add “sketch” to 250000 Items?", "Add"),
            (
                remove(),
                250_000,
                "Remove “sketch” From 250000 Items?",
                "Remove",
            ),
            (add(true), 1, "Add “sketch” to 1 Item?", "Add"),
        ] {
            assert_eq!(first(&edit, Fits, count), First::Send);
            assert_eq!(first(&edit, TooMany, count), First::Refuse);
            let question = Question {
                heading: heading.into(),
                body: body.into(),
                confirm,
            };
            assert_eq!(
                first(&edit, BeyondUndo, count),
                First::Ask(question, adw::ResponseAppearance::Default)
            );
        }
    }
}
