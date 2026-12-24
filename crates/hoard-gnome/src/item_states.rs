//! Moving an item to the Trash and marking one triaged, from a tile and from the viewer:
//! the commands, their toasts and Undo (docs/design/gnome-screens.md, An item's state).
//!
//! What decides is in functions without GTK; [`ItemStates`] sends the commands.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use futures_channel::oneshot;
use gtk::{gdk, glib};
use hoard_core::grid::GridState;
use hoard_core::shell::{Abilities, Place, ShellModel, StateError};

use crate::pending;
use crate::strings;
use crate::tag_entry::Held;
use crate::viewer::editing::ToastText;

/// What is done to an item's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Trash,
    Restore,
    Triage,
    ReturnToInbox,
}

impl Change {
    /// What Undo sends; none for a change that is itself an undo.
    pub fn undo(self) -> Option<Change> {
        match self {
            Change::Trash => Some(Change::Restore),
            Change::Triage => Some(Change::ReturnToInbox),
            Change::Restore | Change::ReturnToInbox => None,
        }
    }
}

/// The item acted on, as its toasts name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub id: String,
    /// Its title, else its file name; none for an item with neither.
    pub name: Option<String>,
}

impl Subject {
    pub fn new(id: String, name: Option<String>) -> Subject {
        Subject {
            id,
            name: name.filter(|name| !name.trim().is_empty()),
        }
    }
}

/// The toast that says what was done; none for an undo and a Restore, which say nothing.
pub fn done_toast(change: Change, name: Option<&str>) -> Option<String> {
    match (change, name) {
        (Change::Trash, Some(name)) => Some(strings::moved_to_trash(name)),
        (Change::Trash, None) => Some(strings::item_moved_to_trash().to_owned()),
        (Change::Triage, Some(name)) => Some(strings::marked_triaged(name)),
        (Change::Triage, None) => Some(strings::item_marked_triaged().to_owned()),
        (Change::Restore | Change::ReturnToInbox, _) => None,
    }
}

/// The toast for `error` of `change`; none for an item that is gone.
pub fn failure_toast(error: &StateError, change: Change, name: Option<&str>) -> Option<ToastText> {
    let said = |text: String, retry| Some(ToastText { text, retry });
    match error {
        StateError::Gone => None,
        StateError::NotAllowed => said(strings::can_no_longer_triage().to_owned(), false),
        _ => {
            let text = match (change, name) {
                (Change::Trash, Some(name)) => strings::could_not_trash(name),
                (Change::Trash, None) => strings::could_not_trash_item().to_owned(),
                (Change::Triage, Some(name)) => strings::could_not_triage(name),
                (Change::Triage, None) => strings::could_not_triage_item().to_owned(),
                (Change::Restore, Some(name)) => strings::could_not_restore(name),
                (Change::Restore, None) => strings::could_not_restore_item().to_owned(),
                (Change::ReturnToInbox, Some(name)) => strings::could_not_return_to_inbox(name),
                (Change::ReturnToInbox, None) => {
                    strings::could_not_return_to_inbox_item().to_owned()
                }
            };
            let retry = matches!(
                error,
                StateError::NoAnswer { .. } | StateError::Failed { .. }
            );
            said(text, retry)
        }
    }
}

/// What a failed action says: nothing once its Undo was pressed, the item being where
/// the person wants it.
pub fn action_failure(
    error: &StateError,
    change: Change,
    name: Option<&str>,
    undo_pressed: bool,
) -> Option<ToastText> {
    (!undo_pressed)
        .then(|| failure_toast(error, change, name))
        .flatten()
}

/// What a failed Undo says: nothing unless the action it undoes was carried out.
pub fn undo_failure(
    error: &StateError,
    change: Change,
    name: Option<&str>,
    carried_out: bool,
) -> Option<ToastText> {
    carried_out
        .then(|| failure_toast(error, change, name))
        .flatten()
}

/// What is being gone through, for which items leave it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Run {
    Inbox,
    Trash,
    #[default]
    Elsewhere,
}

/// The run of the grid of `state`.
pub fn run_of(state: &GridState) -> Run {
    let everywhere = state
        .search
        .as_ref()
        .is_some_and(|search| search.everywhere);
    run_at(state.place, everywhere)
}

/// The run of `place`: a search is its place's only while it is not widened to
/// `everywhere`.
fn run_at(place: Place, everywhere: bool) -> Run {
    match place {
        Place::Inbox if !everywhere => Run::Inbox,
        Place::Trash if !everywhere => Run::Trash,
        _ => Run::Elsewhere,
    }
}

/// Whether `change` takes an item out of `run` (docs/design/core.md, An item's state).
pub fn leaves(run: Run, change: Change) -> bool {
    match change {
        Change::Trash => run != Run::Trash,
        Change::Restore => run == Run::Trash,
        Change::Triage => run == Run::Inbox,
        Change::ReturnToInbox => false,
    }
}

/// Which of the two actions are offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StateActions {
    pub triage: bool,
    pub trash: bool,
}

/// What a tile offers in a grid of `run`: it does not say whether its item is in the
/// Inbox, so only the Inbox offers Mark as Triaged.
pub fn offered(run: Run, abilities: Abilities) -> StateActions {
    StateActions {
        triage: abilities.triage && run == Run::Inbox,
        trash: abilities.triage && run != Run::Trash,
    }
}

/// How far a command has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Begun,
    /// Answered well, or with the item gone.
    Done,
    Failed,
}

/// The ids of the items on their way out of a run: what a grid shows dimmed, and what a
/// viewer steps over. Each says whether its command was answered.
#[derive(Debug, Default)]
pub struct Leaving(HashMap<String, bool>);

impl Leaving {
    /// Takes `stage` of `change` on the item `id`, in a grid or viewer of `run`.
    pub fn stage(&mut self, run: Run, id: &str, change: Change, stage: Stage) {
        if leaves(run, change) {
            match stage {
                Stage::Begun => self.begin(id),
                Stage::Done => self.answered(id),
                Stage::Failed => self.returned(id),
            }
        } else if stage == Stage::Begun && matches!(change, Change::Restore | Change::ReturnToInbox)
        {
            self.returned(id);
        }
    }

    pub fn begin(&mut self, id: &str) {
        self.0.insert(id.to_owned(), false);
    }

    pub fn answered(&mut self, id: &str) {
        if let Some(answered) = self.0.get_mut(id) {
            *answered = true;
        }
    }

    /// The item stays after all: its command failed, or it was undone.
    pub fn returned(&mut self, id: &str) {
        self.0.remove(id);
    }

    pub fn contains(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Forgets the answered ids that no tile shows any more: until the reload has taken
    /// its tile, an answered item stays dimmed.
    pub fn prune(&mut self, still_shown: impl Fn(&str) -> bool) {
        self.0.retain(|id, answered| !*answered || still_shown(id));
    }

    /// Forgets the answered ids: the person reads the place again.
    pub fn forget_answered(&mut self) {
        self.prune(|_| false);
    }
}

/// The position of a run of `count` to show after acting on the one at `position`: the
/// nearest after it that has not `left`, else the nearest before.
pub fn next_position(position: u64, count: u64, left: impl Fn(u64) -> bool) -> Option<u64> {
    (position.saturating_add(1)..count)
        .find(|&at| !left(at))
        .or_else(|| (0..position.min(count)).rev().find(|&at| !left(at)))
}

/// Whether the key last pressed on the window repeats because it is held. One for the
/// window, since the focus moves between a press and its release.
#[derive(Default)]
pub struct Repeats {
    held: Held<gdk::Key>,
    repeating: Cell<bool>,
}

impl Repeats {
    // The same key is pressed as `m` and may be let go as `M`.
    pub fn press(&self, key: gdk::Key) {
        self.repeating.set(self.held.press(key.to_lower()));
    }

    pub fn release(&self, key: gdk::Key) {
        self.held.release(key.to_lower());
    }

    /// The window lost the keyboard: no key is known to be down.
    pub fn clear(&self) {
        self.held.clear();
        self.repeating.set(false);
    }

    pub fn is_repeat(&self) -> bool {
        self.repeating.get()
    }
}

/// Told to show the item again, when its action is undone.
pub type Undone = Option<Rc<dyn Fn()>>;

/// Told of every command, for the grid and the viewer.
pub type OnStage = Box<dyn Fn(&str, Change, Stage)>;

/// The window's actions on an item's state.
pub struct ItemStates {
    shell: Arc<ShellModel>,
    toasts: adw::ToastOverlay,
    /// The toast of the last action or failure.
    toast: RefCell<Option<adw::Toast>>,
    on_stage: OnStage,
}

impl ItemStates {
    pub fn new(
        shell: Arc<ShellModel>,
        toasts: adw::ToastOverlay,
        on_stage: OnStage,
    ) -> Rc<ItemStates> {
        Rc::new(ItemStates {
            shell,
            toasts,
            toast: RefCell::new(None),
            on_stage,
        })
    }

    /// Does `change` to `subject`, saying so at once, with Undo. `undone` is called when
    /// Undo is pressed.
    pub fn act(self: &Rc<Self>, change: Change, subject: Subject, undone: Undone) {
        let undo_pressed = Rc::new(Cell::new(false));
        let (carried, was_carried) = oneshot::channel();
        if let Some(text) = done_toast(change, subject.name.as_deref()) {
            let toast = toast(&text);
            if let Some(inverse) = change.undo() {
                toast.set_button_label(Some(strings::undo()));
                let this = Rc::downgrade(self);
                let undo_pressed = undo_pressed.clone();
                let was_carried = Cell::new(Some(was_carried));
                let (subject, undone) = (subject.clone(), undone.clone());
                toast.connect_button_clicked(move |_| {
                    let (Some(this), Some(was_carried)) = (this.upgrade(), was_carried.take())
                    else {
                        return;
                    };
                    undo_pressed.set(true);
                    this.undo(inverse, subject.clone(), Some(was_carried));
                    if let Some(undone) = &undone {
                        undone();
                    }
                });
            }
            self.show(toast);
        }
        let this = self.clone();
        self.send(change, subject.clone(), async move |result| {
            let _ = carried.send(result.is_ok());
            if let Err(error) = result
                && let Some(text) =
                    action_failure(&error, change, subject.name.as_deref(), undo_pressed.get())
            {
                let again = Rc::downgrade(&this);
                this.failed(text, move || {
                    if let Some(this) = again.upgrade() {
                        this.act(change, subject.clone(), undone.clone());
                    }
                });
            }
        });
    }

    /// Sends the undo `change`. `was_carried` says whether the action it undoes was;
    /// none when it is known to have been.
    fn undo(
        self: &Rc<Self>,
        change: Change,
        subject: Subject,
        was_carried: Option<oneshot::Receiver<bool>>,
    ) {
        let this = self.clone();
        self.send(change, subject.clone(), async move |result| {
            let Err(error) = result else { return };
            let carried_out = match was_carried {
                Some(answer) => answer.await.unwrap_or(false),
                None => true,
            };
            let name = subject.name.as_deref();
            if let Some(text) = undo_failure(&error, change, name, carried_out) {
                let again = Rc::downgrade(&this);
                this.failed(text, move || {
                    if let Some(this) = again.upgrade() {
                        this.undo(change, subject.clone(), None);
                    }
                });
            }
        });
    }

    /// Sends the command, counted for quitting, and tells of its stages.
    fn send(
        self: &Rc<Self>,
        change: Change,
        subject: Subject,
        answered: impl AsyncFnOnce(Result<(), StateError>) + 'static,
    ) {
        let guard = pending::app().begin();
        (self.on_stage)(&subject.id, change, Stage::Begun);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let id = subject.id;
            let result = match change {
                Change::Trash => this.shell.move_to_trash(id.clone()).await,
                Change::Restore => this.shell.restore(id.clone()).await,
                Change::Triage => this.shell.mark_triaged(id.clone()).await,
                Change::ReturnToInbox => this.shell.return_to_inbox(id.clone()).await,
            };
            drop(guard);
            let stage = match &result {
                Ok(()) | Err(StateError::Gone) => Stage::Done,
                Err(_) => Stage::Failed,
            };
            (this.on_stage)(&id, change, stage);
            answered(result).await;
        });
    }

    fn failed(self: &Rc<Self>, text: ToastText, again: impl Fn() + 'static) {
        let toast = toast(&text.text);
        if text.retry {
            toast.set_button_label(Some(strings::try_again()));
            toast.connect_button_clicked(move |_| again());
        }
        self.show(toast);
    }

    /// Shows `toast` at once, in place of the one before.
    fn show(&self, toast: adw::Toast) {
        let before = self.toast.borrow_mut().replace(toast.clone());
        if let Some(before) = before {
            before.dismiss();
        }
        self.toasts.add_toast(toast);
    }
}

/// A toast of `text`, which is not markup.
fn toast(text: &str) -> adw::Toast {
    adw::Toast::builder()
        .use_markup(false)
        .title(text)
        .priority(adw::ToastPriority::High)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGES: [Change; 4] = [
        Change::Trash,
        Change::Restore,
        Change::Triage,
        Change::ReturnToInbox,
    ];

    fn abilities(triage: bool) -> Abilities {
        Abilities {
            add: false,
            make_collection: false,
            see_trash: triage,
            administer: false,
            edit: false,
            make_tags: false,
            triage,
            delete_for_good: false,
        }
    }

    fn no_answer() -> StateError {
        StateError::NoAnswer { detail: "x".into() }
    }

    fn failed() -> StateError {
        StateError::Failed { detail: "x".into() }
    }

    #[test]
    fn an_undo_is_the_inverse_and_has_none() {
        assert_eq!(Change::Trash.undo(), Some(Change::Restore));
        assert_eq!(Change::Triage.undo(), Some(Change::ReturnToInbox));
        assert_eq!(Change::Restore.undo(), None);
        assert_eq!(Change::ReturnToInbox.undo(), None);
    }

    #[test]
    fn a_blank_name_is_none() {
        let subject = |name: &str| Subject::new("1".into(), Some(name.into())).name;
        assert_eq!(subject(""), None);
        assert_eq!(subject("  "), None);
        assert_eq!(subject("a & <b>"), Some("a & <b>".into()));
        assert_eq!(Subject::new("1".into(), None).name, None);
    }

    #[test]
    fn the_toast_names_the_item_as_it_is() {
        assert_eq!(
            done_toast(Change::Trash, Some("a & <b>.png")).as_deref(),
            Some("“a & <b>.png” moved to Trash")
        );
        assert_eq!(
            done_toast(Change::Trash, None).as_deref(),
            Some("Item moved to Trash")
        );
        assert_eq!(
            done_toast(Change::Triage, Some("Otter")).as_deref(),
            Some("“Otter” marked as triaged")
        );
        assert_eq!(
            done_toast(Change::Triage, None).as_deref(),
            Some("Item marked as triaged")
        );
        assert_eq!(done_toast(Change::Restore, Some("Otter")), None);
        assert_eq!(done_toast(Change::ReturnToInbox, None), None);
    }

    #[test]
    fn a_failure_says_what_did_not_happen_and_tries_again_when_it_may_pass() {
        let text = |change, name| failure_toast(&no_answer(), change, name).unwrap().text;
        assert_eq!(
            text(Change::Trash, Some("a.png")),
            "Couldn't move “a.png” to the Trash"
        );
        assert_eq!(
            text(Change::Trash, None),
            "Couldn't move the item to the Trash"
        );
        assert_eq!(
            text(Change::Triage, Some("a.png")),
            "Couldn't mark “a.png” as triaged"
        );
        assert_eq!(
            text(Change::Triage, None),
            "Couldn't mark the item as triaged"
        );
        assert_eq!(
            text(Change::Restore, Some("a.png")),
            "Couldn't restore “a.png”"
        );
        assert_eq!(text(Change::Restore, None), "Couldn't restore the item");
        assert_eq!(
            text(Change::ReturnToInbox, Some("a.png")),
            "Couldn't put “a.png” back in the Inbox"
        );
        assert_eq!(
            text(Change::ReturnToInbox, None),
            "Couldn't put the item back in the Inbox"
        );
        for change in CHANGES {
            assert!(failure_toast(&no_answer(), change, None).unwrap().retry);
            assert!(failure_toast(&failed(), change, None).unwrap().retry);
            for other in [StateError::NoLibrary, StateError::NotInTrash] {
                assert!(!failure_toast(&other, change, None).unwrap().retry);
            }
            assert_eq!(
                failure_toast(&StateError::NotAllowed, change, Some("a")),
                Some(ToastText {
                    text: "You can no longer change the Inbox and the Trash of this library".into(),
                    retry: false,
                })
            );
            assert_eq!(failure_toast(&StateError::Gone, change, Some("a")), None);
        }
    }

    #[test]
    fn an_answer_says_nothing_once_undone_nor_an_undo_of_what_did_not_happen() {
        assert!(action_failure(&failed(), Change::Trash, None, false).is_some());
        assert_eq!(action_failure(&failed(), Change::Trash, None, true), None);
        assert!(undo_failure(&failed(), Change::Restore, None, true).is_some());
        assert_eq!(undo_failure(&failed(), Change::Restore, None, false), None);
    }

    #[test]
    fn a_search_is_its_places_run_only_in_its_own_scope() {
        assert_eq!(run_at(Place::Inbox, false), Run::Inbox);
        assert_eq!(run_at(Place::Inbox, true), Run::Elsewhere);
        assert_eq!(run_at(Place::Trash, false), Run::Trash);
        assert_eq!(run_at(Place::Trash, true), Run::Elsewhere);
        assert_eq!(run_at(Place::All, false), Run::Elsewhere);
        assert_eq!(run_at(Place::Collection { id: 1 }, false), Run::Elsewhere);
    }

    #[test]
    fn an_item_leaves_the_runs_the_core_says() {
        let all = [Run::Inbox, Run::Trash, Run::Elsewhere];
        let left = |change| all.map(|run| leaves(run, change));
        assert_eq!(left(Change::Trash), [true, false, true]);
        assert_eq!(left(Change::Restore), [false, true, false]);
        assert_eq!(left(Change::Triage), [true, false, false]);
        assert_eq!(left(Change::ReturnToInbox), [false, false, false]);
    }

    #[test]
    fn a_tile_offers_by_place_and_role() {
        let both = StateActions {
            triage: true,
            trash: true,
        };
        let trash = StateActions {
            triage: false,
            trash: true,
        };
        assert_eq!(offered(Run::Inbox, abilities(true)), both);
        assert_eq!(offered(Run::Elsewhere, abilities(true)), trash);
        assert_eq!(
            offered(Run::Trash, abilities(true)),
            StateActions::default()
        );
        for run in [Run::Inbox, Run::Trash, Run::Elsewhere] {
            assert_eq!(offered(run, abilities(false)), StateActions::default());
        }
    }

    #[test]
    fn a_tile_on_its_way_out_is_dimmed_until_its_tile_is_gone() {
        let mut leaving = Leaving::default();
        leaving.stage(Run::Inbox, "a", Change::Triage, Stage::Begun);
        assert!(leaving.contains("a"));
        // Not answered: kept, shown or not.
        leaving.prune(|_| false);
        assert!(leaving.contains("a"));
        leaving.stage(Run::Inbox, "a", Change::Triage, Stage::Done);
        leaving.prune(|id| id == "a");
        assert!(leaving.contains("a"));
        leaving.prune(|_| false);
        assert!(leaving.is_empty());
    }

    #[test]
    fn a_failure_or_an_undo_brings_the_tile_back() {
        let mut leaving = Leaving::default();
        leaving.stage(Run::Elsewhere, "a", Change::Trash, Stage::Begun);
        leaving.stage(Run::Elsewhere, "a", Change::Trash, Stage::Failed);
        assert!(!leaving.contains("a"));
        // Undone before the answer, whose arrival then dims nothing.
        leaving.stage(Run::Elsewhere, "a", Change::Trash, Stage::Begun);
        leaving.stage(Run::Elsewhere, "a", Change::Restore, Stage::Begun);
        leaving.stage(Run::Elsewhere, "a", Change::Trash, Stage::Done);
        assert!(!leaving.contains("a"));
        // A mark where the item stays dims nothing.
        leaving.stage(Run::Elsewhere, "b", Change::Triage, Stage::Begun);
        assert!(leaving.is_empty());
    }

    #[test]
    fn the_person_reading_again_forgets_the_answered_alone() {
        let mut leaving = Leaving::default();
        leaving.begin("a");
        leaving.begin("b");
        leaving.answered("a");
        leaving.forget_answered();
        assert!(!leaving.contains("a"));
        assert!(leaving.contains("b"));
    }

    #[test]
    fn a_held_key_repeats_until_it_is_let_go() {
        let repeats = Repeats::default();
        repeats.press(gdk::Key::Delete);
        assert!(!repeats.is_repeat());
        repeats.press(gdk::Key::Delete);
        assert!(repeats.is_repeat());
        repeats.release(gdk::Key::Delete);
        repeats.press(gdk::Key::Delete);
        assert!(!repeats.is_repeat());
        repeats.press(gdk::Key::m);
        repeats.press(gdk::Key::M);
        assert!(repeats.is_repeat());
        repeats.clear();
        repeats.press(gdk::Key::m);
        assert!(!repeats.is_repeat());
    }

    #[test]
    fn the_next_shown_is_the_nearest_after_that_has_not_left_else_before() {
        let left = |gone: &'static [u64]| move |at: u64| gone.contains(&at);
        assert_eq!(next_position(2, 5, left(&[2])), Some(3));
        assert_eq!(next_position(2, 5, left(&[2, 3])), Some(4));
        assert_eq!(next_position(4, 5, left(&[4])), Some(3));
        assert_eq!(next_position(3, 5, left(&[3, 4, 2])), Some(1));
        assert_eq!(next_position(0, 1, left(&[0])), None);
        assert_eq!(next_position(1, 3, left(&[0, 1, 2])), None);
        assert_eq!(next_position(0, 0, left(&[])), None);
    }
}
