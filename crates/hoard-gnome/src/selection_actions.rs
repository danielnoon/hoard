//! Acting on a selection (docs/design/gnome-screens.md, What follows a selection's action,
//! When a selection's action fails and More items than have an Undo): the toasts, the
//! questions and the failures in functions without GTK, and [`SelectionActions`], which
//! sends the commands.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use hoard_api::SELECTION_IDS;
use hoard_core::grid::{GridModel, Selected, SelectionSize};
use hoard_core::shell::{Changed, ShellModel, StateChange, StateError};

use crate::item_states::{
    self, Change, ItemStates, Question, SentSelection, Shows, Stage, StateActions,
};
use crate::pending;
use crate::strings;

/// What the action bar, a selected tile's menu and the keys ask of a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateChangeAsked {
    Triage,
    Trash,
    Restore,
    DeleteForGood,
    MarkSensitive,
    MarkNotSensitive,
}

impl StateChangeAsked {
    /// What the tiles are dimmed by.
    pub fn dims_as(self) -> Change {
        match self {
            StateChangeAsked::Triage => Change::Triage,
            StateChangeAsked::Trash => Change::Trash,
            StateChangeAsked::Restore => Change::Restore,
            StateChangeAsked::DeleteForGood => Change::DeleteForGood,
            StateChangeAsked::MarkSensitive => Change::MarkSensitive,
            StateChangeAsked::MarkNotSensitive => Change::MarkNotSensitive,
        }
    }

    /// What is sent to the library; none for a delete for good, which is its own request.
    pub fn sent(self) -> Option<StateChange> {
        match self {
            StateChangeAsked::Triage => Some(StateChange::MarkTriaged),
            StateChangeAsked::Trash => Some(StateChange::MoveToTrash),
            StateChangeAsked::Restore => Some(StateChange::Restore),
            StateChangeAsked::DeleteForGood => None,
            StateChangeAsked::MarkSensitive => Some(StateChange::MarkSensitive),
            StateChangeAsked::MarkNotSensitive => Some(StateChange::MarkNotSensitive),
        }
    }

    /// Whether it is among the actions `offered`.
    pub fn offered(self, offered: StateActions) -> bool {
        match self {
            StateChangeAsked::Triage => offered.triage,
            StateChangeAsked::Trash => offered.trash,
            StateChangeAsked::Restore => offered.restore,
            StateChangeAsked::DeleteForGood => offered.delete,
            StateChangeAsked::MarkSensitive => offered.mark_sensitive,
            StateChangeAsked::MarkNotSensitive => offered.mark_not_sensitive,
        }
    }
}

/// A toast about a selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionToast {
    pub text: String,
    pub button: Option<&'static str>,
    /// Whether it has no timeout.
    pub stays: bool,
}

impl SelectionToast {
    /// A toast of `text` with no button, for its usual time.
    pub(crate) fn plain(text: impl Into<String>) -> SelectionToast {
        SelectionToast {
            text: text.into(),
            button: None,
            stays: false,
        }
    }
}

/// What could not be done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Change(StateChangeAsked),
    Undo,
}

/// The toast that says the library changed `count` items as `asked`; none for a change
/// that says nothing: a delete for good.
pub fn done_toast(asked: StateChangeAsked, count: u64, can_undo: bool) -> Option<SelectionToast> {
    if asked == StateChangeAsked::DeleteForGood {
        return None;
    }
    if count == 0 {
        return Some(nothing_changed());
    }
    let text = match asked {
        StateChangeAsked::Trash => strings::items_moved_to_trash(count),
        StateChangeAsked::Triage => strings::items_marked_triaged(count),
        StateChangeAsked::Restore => strings::items_restored(count),
        StateChangeAsked::MarkSensitive => strings::items_marked_sensitive(count),
        StateChangeAsked::MarkNotSensitive => strings::items_marked_not_sensitive(count),
        StateChangeAsked::DeleteForGood => return None,
    };
    Some(SelectionToast {
        text,
        button: can_undo.then(strings::undo),
        stays: can_undo,
    })
}

/// The toast that says the library changed nothing.
pub fn nothing_changed() -> SelectionToast {
    SelectionToast::plain(strings::no_items_changed())
}

/// The toast for `error` of `what`. One for an Undo that can be tried again stays, as the
/// toast it took the place of did.
pub fn failure(error: &StateError, what: What) -> SelectionToast {
    match error {
        StateError::TooMany => too_many(),
        StateError::ResultChanged => SelectionToast::plain(strings::collection_changed()),
        StateError::NotAllowed => {
            SelectionToast::plain(if what == What::Change(StateChangeAsked::DeleteForGood) {
                strings::can_no_longer_delete()
            } else {
                strings::can_no_longer_triage()
            })
        }
        _ => {
            let text = match what {
                What::Change(StateChangeAsked::Trash) => strings::could_not_trash_selected(),
                What::Change(StateChangeAsked::Triage) => strings::could_not_triage_selected(),
                What::Change(StateChangeAsked::Restore) => strings::could_not_restore_selected(),
                What::Change(StateChangeAsked::DeleteForGood) => {
                    strings::could_not_delete_selected()
                }
                What::Change(StateChangeAsked::MarkSensitive) => {
                    strings::could_not_mark_selected_sensitive()
                }
                What::Change(StateChangeAsked::MarkNotSensitive) => {
                    strings::could_not_mark_selected_not_sensitive()
                }
                What::Undo => strings::could_not_undo(),
            };
            let retry = matches!(
                error,
                StateError::NoAnswer { .. } | StateError::Failed { .. }
            );
            SelectionToast {
                text: text.to_owned(),
                button: retry.then(strings::try_again),
                stays: retry && what == What::Undo,
            }
        }
    }
}

/// The toast for more items picked by hand than a request can name.
pub fn too_many() -> SelectionToast {
    SelectionToast::plain(strings::too_many_selected(SELECTION_IDS as u64))
}

/// Whether a selection of `size` asks before it is acted on.
pub fn asks_first(size: SelectionSize) -> bool {
    size == SelectionSize::BeyondUndo
}

/// What is asked before `change` to more items than have an Undo; none for a delete for
/// good, which has its own question.
pub fn question(change: StateChangeAsked, count: u64) -> Option<Question> {
    let (heading, confirm) = match change {
        StateChangeAsked::Trash => (
            strings::move_items_question(count),
            strings::move_to_trash(),
        ),
        StateChangeAsked::Triage => (
            strings::triage_items_question(count),
            strings::mark_as_triaged(),
        ),
        StateChangeAsked::Restore => (strings::restore_items_question(count), strings::restore()),
        StateChangeAsked::MarkSensitive => (
            strings::mark_items_sensitive_question(count),
            strings::mark_as_sensitive(),
        ),
        StateChangeAsked::MarkNotSensitive => (
            strings::mark_items_not_sensitive_question(count),
            strings::mark_as_not_sensitive(),
        ),
        StateChangeAsked::DeleteForGood => return None,
    };
    Some(Question {
        heading,
        body: strings::too_many_to_undo_body().into(),
        confirm,
    })
}

/// What is asked before `count` items are deleted for good.
pub fn delete_question(count: u64) -> Question {
    Question {
        heading: strings::permanently_delete_items(count),
        body: strings::permanently_delete_items_body().into(),
        confirm: strings::delete(),
    }
}

/// `toast` as it is said where sensitive items show or not: one of a mark (`of_mark`)
/// has no button where they do not, and with it does not stay.
fn for_shown(toast: SelectionToast, of_mark: bool, shows: bool) -> SelectionToast {
    if item_states::keeps_button(of_mark, shows) {
        toast
    } else {
        SelectionToast::plain(toast.text)
    }
}

/// What comes before a selection's action, or an edit of it, is sent.
#[derive(Debug, PartialEq)]
pub(crate) enum First {
    /// Too many items picked by hand: nothing is sent.
    Refuse,
    Ask(Question, adw::ResponseAppearance),
    Send,
}

/// What comes before `asked` of `count` items in a selection of `size`.
fn first(asked: StateChangeAsked, size: SelectionSize, count: u64) -> First {
    if size == SelectionSize::TooMany {
        First::Refuse
    } else if asked == StateChangeAsked::DeleteForGood {
        First::Ask(delete_question(count), adw::ResponseAppearance::Destructive)
    } else if asks_first(size)
        && let Some(question) = question(asked, count)
    {
        First::Ask(question, adw::ResponseAppearance::Default)
    } else {
        First::Send
    }
}

/// A selection as it was when its action was taken.
#[derive(Clone)]
struct Taken {
    asked: StateChangeAsked,
    of: Arc<Selected>,
    everything: bool,
    from: Shows,
    grid: Arc<GridModel>,
}

/// Told of every selection sent, for the grids.
pub type OnSelectionStage = Box<dyn Fn(&SentSelection, Stage)>;

/// Ends the mode in the grid given, if it is shown, and puts the focus in it.
pub type EndMode = Box<dyn Fn(&Arc<GridModel>)>;

/// The window's actions on a selection.
pub struct SelectionActions {
    shell: Arc<ShellModel>,
    /// Whose questions and toast these use.
    states: Rc<ItemStates>,
    /// The serial of the last selection sent.
    serial: Cell<u64>,
    on_stage: OnSelectionStage,
    end_mode: EndMode,
}

impl SelectionActions {
    pub fn new(
        shell: Arc<ShellModel>,
        states: Rc<ItemStates>,
        on_stage: OnSelectionStage,
        end_mode: EndMode,
    ) -> Rc<SelectionActions> {
        Rc::new(SelectionActions {
            shell,
            states,
            serial: Cell::new(0),
            on_stage,
            end_mode,
        })
    }

    /// Does what is asked to what is selected in `grid` now, asking first where that is
    /// due. Nothing with nothing selected.
    pub fn act(self: &Rc<Self>, asked: StateChangeAsked, grid: Arc<GridModel>) {
        let state = grid.state();
        let (Some(selection), Some(of)) = (state.selection, grid.selected()) else {
            return;
        };
        let question = match first(asked, selection.size, of.count()) {
            First::Refuse => {
                self.say(too_many(), false, false, || {});
                return;
            }
            First::Ask(question, appearance) => Some((question, appearance)),
            First::Send => None,
        };
        let taken = Taken {
            asked,
            of,
            everything: selection.everything,
            from: Shows::of(state.place, state.search.as_ref()),
            grid,
        };
        let Some((question, appearance)) = question else {
            self.go(taken);
            return;
        };
        let confirmed = Rc::new(Cell::new(false));
        let this = Rc::downgrade(self);
        let (said_yes, grid) = (confirmed.clone(), taken.grid.clone());
        self.states.ask(
            question,
            appearance,
            move |_| {
                if let Some(this) = this.upgrade() {
                    said_yes.set(true);
                    this.go(taken);
                }
            },
            {
                let this = Rc::downgrade(self);
                move || {
                    if !confirmed.get() {
                        return;
                    }
                    // The dialog gives the focus back to the button it came from, which
                    // has gone with the mode: once it has, the grid takes it.
                    let (this, grid) = (this.clone(), grid.clone());
                    glib::idle_add_local_once(move || {
                        if let Some(this) = this.upgrade() {
                            (this.end_mode)(&grid);
                        }
                    });
                }
            },
        );
    }

    /// Ends the mode, dims the tiles and sends.
    fn go(self: &Rc<Self>, taken: Taken) {
        if taken.asked == StateChangeAsked::DeleteForGood {
            self.states.drop_move_toast();
        }
        (self.end_mode)(&taken.grid);
        self.send(taken);
    }

    fn send(self: &Rc<Self>, taken: Taken) {
        let guard = pending::app().begin();
        self.serial.set(self.serial.get() + 1);
        let sent = SentSelection {
            serial: self.serial.get(),
            of: taken.of.clone(),
            change: taken.asked.dims_as(),
            from: taken.from.clone(),
            everything: taken.everything,
        };
        (self.on_stage)(&sent, Stage::Begun);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let of = taken.of.clone();
            let result = match taken.asked.sent() {
                Some(change) => this.shell.change_selected(of, change).await.map(Some),
                None => this.shell.delete_selected_for_good(of).await.map(|()| None),
            };
            drop(guard);
            match result {
                Ok(Some(changed)) => {
                    let stage = if changed.count() == 0 {
                        Stage::Failed
                    } else {
                        Stage::Done
                    };
                    (this.on_stage)(&sent, stage);
                    this.done(taken.asked, changed, sent);
                }
                // A delete for good is taken: the tiles are the Trash's until they go.
                Ok(None) => (this.on_stage)(&sent, Stage::Failed),
                Err(error) => {
                    (this.on_stage)(&sent, Stage::Failed);
                    let toast = failure(&error, What::Change(taken.asked));
                    if error == StateError::ResultChanged {
                        taken.grid.reload();
                    }
                    let again = Rc::downgrade(&this);
                    let of_mark = taken.asked.dims_as().of_sensitive();
                    this.say(toast, of_mark, false, move || {
                        if let Some(this) = again.upgrade() {
                            this.send(taken.clone());
                        }
                    });
                }
            }
        });
    }

    /// Says what was done, with Undo where there is one.
    fn done(self: &Rc<Self>, asked: StateChangeAsked, changed: Arc<Changed>, sent: SentSelection) {
        let of_mark = asked.dims_as().of_sensitive();
        // A mark answered once sensitive items no longer show says it with no button.
        let can_undo =
            changed.can_undo() && item_states::keeps_button(of_mark, self.states.shows_sensitive());
        let Some(toast) = done_toast(asked, changed.count(), can_undo) else {
            return;
        };
        let this = Rc::downgrade(self);
        let moved = changed.change() == StateChange::MoveToTrash && toast.button.is_some();
        let undo = toast.button.is_some();
        let shown = self.say(toast, of_mark, undo, move || {
            if let Some(this) = this.upgrade() {
                (this.on_stage)(&sent, Stage::Failed);
                this.undo(changed.clone());
            }
        });
        if moved {
            self.states.note_moved(&shown);
        }
    }

    fn undo(self: &Rc<Self>, changed: Arc<Changed>) {
        let guard = pending::app().begin();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let result = this.shell.undo(changed.clone()).await;
            drop(guard);
            match result {
                Ok(0) => {
                    this.say(nothing_changed(), false, false, || {});
                }
                Ok(_) => {}
                Err(error) => {
                    let again = Rc::downgrade(&this);
                    let toast = failure(&error, What::Undo);
                    let keys = toast.button.is_some();
                    let moved = changed.change() == StateChange::MoveToTrash;
                    let of_mark = matches!(
                        changed.change(),
                        StateChange::MarkSensitive | StateChange::MarkNotSensitive
                    );
                    let shown = this.say(toast, of_mark, keys, move || {
                        if let Some(this) = again.upgrade() {
                            this.undo(changed.clone());
                        }
                    });
                    if moved {
                        this.states.note_moved(&shown);
                    }
                }
            }
        });
    }

    /// [`say`] of one of this window's selection toasts.
    fn say(
        &self,
        said: SelectionToast,
        of_mark: bool,
        keys: bool,
        pressed: impl Fn() + 'static,
    ) -> adw::Toast {
        say(&self.states, said, of_mark, keys, pressed)
    }
}

/// Shows `said` in place of the toast before; `pressed` is what its button does, and
/// Ctrl+Z too when `keys`. `of_mark` is whether it is of a mark or an unmark.
pub(crate) fn say(
    states: &ItemStates,
    said: SelectionToast,
    of_mark: bool,
    keys: bool,
    pressed: impl Fn() + 'static,
) -> adw::Toast {
    let said = for_shown(said, of_mark, states.shows_sensitive());
    let keys = keys && said.button.is_some();
    let mark_button = of_mark && said.button.is_some();
    let toast = item_states::toast(&said.text);
    if said.stays {
        toast.set_timeout(0);
    }
    if let Some(label) = said.button {
        toast.set_button_label(Some(label));
        toast.connect_button_clicked(move |_| pressed());
    }
    states.show(toast.clone(), None, keys);
    if mark_button {
        states.note_mark_button();
    }
    toast
}

#[cfg(test)]
mod tests {
    use super::*;
    use StateChangeAsked::{
        DeleteForGood, MarkNotSensitive, MarkSensitive, Restore, Trash, Triage,
    };

    fn toast(text: &str, button: Option<&'static str>, stays: bool) -> SelectionToast {
        SelectionToast {
            text: text.into(),
            button,
            stays,
        }
    }

    fn no_answer() -> StateError {
        StateError::NoAnswer { detail: "x".into() }
    }

    fn failed() -> StateError {
        StateError::Failed { detail: "x".into() }
    }

    #[test]
    fn each_change_is_done_with_a_toast_that_stays_with_undo() {
        let undo = Some("Undo");
        for (change, one, twelve) in [
            (Trash, "1 item moved to Trash", "12 items moved to Trash"),
            (
                Triage,
                "1 item marked as triaged",
                "12 items marked as triaged",
            ),
            (Restore, "1 item restored", "12 items restored"),
            (
                MarkSensitive,
                "1 item marked as sensitive",
                "12 items marked as sensitive",
            ),
            (
                MarkNotSensitive,
                "1 item marked as not sensitive",
                "12 items marked as not sensitive",
            ),
        ] {
            for (count, text) in [(1, one), (12, twelve)] {
                assert_eq!(
                    done_toast(change, count, true),
                    Some(toast(text, undo, true))
                );
                // More than have an Undo: its five seconds, and no button.
                assert_eq!(
                    done_toast(change, count, false),
                    Some(toast(text, None, false))
                );
            }
            for can_undo in [true, false] {
                let nothing = toast("No items were changed", None, false);
                assert_eq!(done_toast(change, 0, can_undo), Some(nothing));
            }
        }
    }

    #[test]
    fn each_failure_has_its_sentence_and_button() {
        let again = Some("Try Again");
        for (what, text) in [
            (
                What::Change(Trash),
                "Couldn't move the selected items to the Trash",
            ),
            (
                What::Change(Triage),
                "Couldn't mark the selected items as triaged",
            ),
            (What::Change(Restore), "Couldn't restore the selected items"),
            (
                What::Change(MarkSensitive),
                "Couldn't mark the selected items as sensitive",
            ),
            (
                What::Change(MarkNotSensitive),
                "Couldn't mark the selected items as not sensitive",
            ),
            (
                What::Change(DeleteForGood),
                "Couldn't delete the selected items",
            ),
            (What::Undo, "Couldn't undo that"),
        ] {
            // An Undo's stays, so that it is not lost.
            let stays = what == What::Undo;
            for error in [no_answer(), failed()] {
                assert_eq!(failure(&error, what), toast(text, again, stays));
            }
            assert_eq!(
                failure(&StateError::NoLibrary, what),
                toast(text, None, false)
            );
            assert_eq!(failure(&StateError::Gone, what), toast(text, None, false));
        }
        let role = "You can no longer change the Inbox and the Trash of this library";
        for what in [What::Change(Trash), What::Change(Triage), What::Undo] {
            assert_eq!(
                failure(&StateError::NotAllowed, what),
                toast(role, None, false)
            );
        }
        assert_eq!(
            failure(&StateError::NotAllowed, What::Change(DeleteForGood)),
            toast("You can no longer delete items permanently", None, false)
        );
        assert_eq!(
            failure(&StateError::ResultChanged, What::Change(Trash)),
            toast(
                "This collection has changed. Select the items again.",
                None,
                false
            )
        );
        assert_eq!(
            too_many(),
            toast(
                "Too many items are selected. Use Select All, or select fewer than 100000.",
                None,
                false
            )
        );
        assert_eq!(
            failure(&StateError::TooMany, What::Change(Trash)),
            too_many()
        );
    }

    #[test]
    fn only_more_than_can_be_undone_asks_first() {
        assert!(asks_first(SelectionSize::BeyondUndo));
        assert!(!asks_first(SelectionSize::Fits));
        assert!(!asks_first(SelectionSize::TooMany));
    }

    #[test]
    fn the_question_before_more_than_can_be_undone() {
        let body =
            "This is too many items to undo at once. Each can still be changed back by hand.";
        for (change, count, heading, confirm) in [
            (Trash, 1, "Move 1 Item to Trash?", "Move to Trash"),
            (Trash, 12, "Move 12 Items to Trash?", "Move to Trash"),
            (Triage, 1, "Mark 1 Item as Triaged?", "Mark as Triaged"),
            (Triage, 12, "Mark 12 Items as Triaged?", "Mark as Triaged"),
            (Restore, 1, "Restore 1 Item?", "Restore"),
            (Restore, 12, "Restore 12 Items?", "Restore"),
            (
                MarkSensitive,
                12,
                "Mark 12 Items as Sensitive?",
                "Mark as Sensitive",
            ),
            (
                MarkNotSensitive,
                12,
                "Mark 12 Items as Not Sensitive?",
                "Mark as Not Sensitive",
            ),
        ] {
            let expected = Question {
                heading: heading.into(),
                body: body.into(),
                confirm,
            };
            assert_eq!(question(change, count), Some(expected));
        }
        assert_eq!(question(DeleteForGood, 12), None);
    }

    #[test]
    fn what_comes_before_each_action_by_the_size_of_the_selection() {
        use SelectionSize::{BeyondUndo, Fits, TooMany};
        let delete = First::Ask(delete_question(12), adw::ResponseAppearance::Destructive);
        for asked in [Trash, Triage, Restore, MarkSensitive, MarkNotSensitive] {
            assert_eq!(first(asked, Fits, 12), First::Send);
            let beyond = First::Ask(
                question(asked, 12).unwrap(),
                adw::ResponseAppearance::Default,
            );
            assert_eq!(first(asked, BeyondUndo, 12), beyond);
            assert_eq!(first(asked, TooMany, 12), First::Refuse);
        }
        assert_eq!(first(DeleteForGood, Fits, 12), delete);
        assert_eq!(first(DeleteForGood, BeyondUndo, 12), delete);
        assert_eq!(first(DeleteForGood, TooMany, 12), First::Refuse);
    }

    #[test]
    fn a_toast_of_a_mark_has_no_button_where_sensitive_items_do_not_show() {
        let failed_undo = toast("Couldn't undo that", Some("Try Again"), true);
        assert_eq!(for_shown(failed_undo.clone(), true, true), failed_undo);
        assert_eq!(for_shown(failed_undo.clone(), false, false), failed_undo);
        assert_eq!(
            for_shown(failed_undo, true, false),
            toast("Couldn't undo that", None, false)
        );
    }

    #[test]
    fn the_question_before_a_selection_is_deleted() {
        for (count, heading) in [
            (1, "Permanently Delete 1 Item?"),
            (12, "Permanently Delete 12 Items?"),
        ] {
            assert_eq!(
                delete_question(count),
                Question {
                    heading: heading.into(),
                    body: "They will be removed from the library with their files. This can't be undone.".into(),
                    confirm: "Delete",
                }
            );
        }
    }
}
