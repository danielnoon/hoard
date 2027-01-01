//! Moving an item to the Trash, marking one triaged, restoring one and deleting one for
//! good, from a tile and from the viewer, and emptying the Trash: the questions, the
//! commands, their toasts and Undo (docs/design/gnome-screens.md, An item's state and
//! The Trash).
//!
//! What decides is in functions without GTK; [`ItemStates`] sends the commands.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use futures_channel::oneshot;
use gtk::{gdk, glib};
use hoard_core::grid::{GridState, SearchAnswer, SearchView, Selected, SelectedSensitive};
use hoard_core::shell::{Abilities, Place, ShellModel, ShellState, StateError, TrashEmptying};

use crate::pending;
use crate::strings;
use crate::toasts::Toasts;
use crate::viewer::editing::ToastText;

/// What is done to an item's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Trash,
    Restore,
    Triage,
    ReturnToInbox,
    /// Sent only after [`ItemStates::ask_delete`]'s question, or as its Try Again.
    DeleteForGood,
    /// By someone who sees sensitive items: the item stays.
    MarkSensitive,
    /// The same request by someone who does not: the item leaves every run but the
    /// Trash's. Sent only after [`ItemStates::ask_hide`]'s question, or as its Try Again.
    HideAsSensitive,
    MarkNotSensitive,
}

impl Change {
    /// What Undo sends; none for a change that is itself an undo.
    pub fn undo(self) -> Option<Change> {
        match self {
            Change::Trash => Some(Change::Restore),
            Change::Triage => Some(Change::ReturnToInbox),
            Change::MarkSensitive => Some(Change::MarkNotSensitive),
            Change::MarkNotSensitive => Some(Change::MarkSensitive),
            Change::Restore
            | Change::ReturnToInbox
            | Change::DeleteForGood
            | Change::HideAsSensitive => None,
        }
    }

    /// Whether it marks sensitive, or not.
    pub fn of_sensitive(self) -> bool {
        matches!(
            self,
            Change::MarkSensitive | Change::HideAsSensitive | Change::MarkNotSensitive
        )
    }

    /// Whether it is a mark after which the item is where it was, in every run.
    fn stays(self) -> bool {
        matches!(self, Change::MarkSensitive | Change::MarkNotSensitive)
    }

    /// Whether it asks the library to mark the item sensitive; none for another change.
    fn asks_sensitive(self) -> Option<bool> {
        match self {
            Change::MarkSensitive | Change::HideAsSensitive => Some(true),
            Change::MarkNotSensitive => Some(false),
            _ => None,
        }
    }
}

/// Whether the person sees sensitive items on this computer, and if not, why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sight {
    Sees,
    /// Granted, and turned off here.
    TurnedOff,
    #[default]
    NotGranted,
}

impl Sight {
    pub fn of(state: &ShellState) -> Sight {
        Sight::from_account(state.sensitive_granted, state.shows_sensitive)
    }

    /// Of someone who is `granted` sensitive items, and `shows` them here.
    fn from_account(granted: bool, shows: bool) -> Sight {
        match (granted, shows) {
            (false, _) => Sight::NotGranted,
            (true, false) => Sight::TurnedOff,
            (true, true) => Sight::Sees,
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

/// The toast that says what was done; none for an undo, a Restore, a delete for good
/// and a mark that was asked about, which say nothing.
pub fn done_toast(change: Change, name: Option<&str>) -> Option<String> {
    match (change, name) {
        (Change::Trash, Some(name)) => Some(strings::moved_to_trash(name)),
        (Change::Trash, None) => Some(strings::item_moved_to_trash().to_owned()),
        (Change::Triage, Some(name)) => Some(strings::marked_triaged(name)),
        (Change::Triage, None) => Some(strings::item_marked_triaged().to_owned()),
        (Change::MarkSensitive, Some(name)) => Some(strings::marked_sensitive(name)),
        (Change::MarkSensitive, None) => Some(strings::item_marked_sensitive().to_owned()),
        (Change::MarkNotSensitive, Some(name)) => Some(strings::marked_not_sensitive(name)),
        (Change::MarkNotSensitive, None) => Some(strings::item_marked_not_sensitive().to_owned()),
        (
            Change::Restore
            | Change::ReturnToInbox
            | Change::DeleteForGood
            | Change::HideAsSensitive,
            _,
        ) => None,
    }
}

/// The toast for `error` of `change`; none for an item that is gone.
pub fn failure_toast(error: &StateError, change: Change, name: Option<&str>) -> Option<ToastText> {
    let said = |text: String, retry| Some(ToastText { text, retry });
    match error {
        StateError::Gone => None,
        StateError::NotAllowed => {
            let text = if change == Change::DeleteForGood {
                strings::can_no_longer_delete()
            } else {
                strings::can_no_longer_triage()
            };
            said(text.to_owned(), false)
        }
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
                (Change::DeleteForGood, Some(name)) => strings::could_not_delete(name),
                (Change::DeleteForGood, None) => strings::could_not_delete_item().to_owned(),
                (Change::MarkSensitive | Change::HideAsSensitive, Some(name)) => {
                    strings::could_not_mark_sensitive(name)
                }
                (Change::MarkSensitive | Change::HideAsSensitive, None) => {
                    strings::could_not_mark_item_sensitive().to_owned()
                }
                (Change::MarkNotSensitive, Some(name)) => {
                    strings::could_not_mark_not_sensitive(name)
                }
                (Change::MarkNotSensitive, None) => {
                    strings::could_not_mark_item_not_sensitive().to_owned()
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

/// What is asked before something is done.
#[derive(Debug, PartialEq, Eq)]
pub struct Question {
    pub heading: String,
    pub body: Cow<'static, str>,
    /// The label of the response that does it.
    pub confirm: &'static str,
}

pub fn delete_question(name: Option<&str>) -> Question {
    Question {
        heading: name.map_or_else(
            || strings::permanently_delete_item().to_owned(),
            strings::permanently_delete,
        ),
        body: strings::permanently_delete_body().into(),
        confirm: strings::delete(),
    }
}

/// `unseen` is whether the Trash holds items hidden from the person.
pub fn empty_trash_question(unseen: bool) -> Question {
    let body = strings::empty_the_trash_body();
    Question {
        heading: strings::empty_the_trash_question().to_owned(),
        body: if unseen {
            format!("{body} {}", strings::empty_the_trash_hidden()).into()
        } else {
            body.into()
        },
        confirm: strings::empty_trash(),
    }
}

/// The body of the question before a mark that hides, by why the person will not see
/// what is marked.
pub fn sensitive_body(sight: Sight) -> &'static str {
    match sight {
        Sight::TurnedOff => strings::sensitive_turned_off_body(),
        Sight::Sees | Sight::NotGranted => strings::sensitive_not_granted_body(),
    }
}

/// What is asked before an item is marked sensitive by someone who will not see it.
pub fn sensitive_question(name: Option<&str>, sight: Sight) -> Question {
    Question {
        heading: name.map_or_else(
            || strings::mark_item_sensitive_question().to_owned(),
            strings::mark_sensitive_question,
        ),
        body: sensitive_body(sight).into(),
        confirm: strings::mark_as_sensitive(),
    }
}

/// The toast for a request to empty the Trash that the library did not take.
pub fn empty_refused(error: &StateError) -> ToastText {
    let not_allowed = *error == StateError::NotAllowed;
    ToastText {
        text: if not_allowed {
            strings::can_no_longer_delete().to_owned()
        } else {
            strings::could_not_empty_trash().to_owned()
        },
        retry: matches!(
            error,
            StateError::NoAnswer { .. } | StateError::Failed { .. }
        ),
    }
}

/// The responses of a question, the same for both.
#[derive(Debug)]
pub struct Responses {
    pub cancel: &'static str,
    /// The one that does what was asked about.
    pub confirm: &'static str,
    /// What Enter activates.
    pub default: &'static str,
    /// What Escape and closing the dialog give.
    pub close: &'static str,
}

pub const RESPONSES: Responses = Responses {
    cancel: "cancel",
    confirm: "confirm",
    default: "cancel",
    close: "cancel",
};

impl Responses {
    /// Whether `response` does what was asked about.
    pub fn acts(&self, response: &str) -> bool {
        response == self.confirm
    }
}

/// The keys of an open question. Until the person has moved the focus in it, Enter and
/// Space answer Cancel whatever has the focus: in a narrow window `AdwAlertDialog` gives
/// the focus to the destructive button by itself (libadwaita 1.10.0).
#[derive(Debug, Default)]
pub struct QuestionKeys {
    moved: bool,
}

impl QuestionKeys {
    /// Takes a press of `key`; whether it answers Cancel.
    pub fn cancels(&mut self, key: gdk::Key) -> bool {
        use gdk::Key;
        match key {
            Key::Tab
            | Key::ISO_Left_Tab
            | Key::KP_Tab
            | Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::KP_Left
            | Key::KP_Right
            | Key::KP_Up
            | Key::KP_Down => {
                self.moved = true;
                false
            }
            Key::Return | Key::KP_Enter | Key::ISO_Enter | Key::space | Key::KP_Space => {
                !self.moved
            }
            _ => false,
        }
    }

    /// Whether the person has moved the focus.
    pub fn moved(&self) -> bool {
        self.moved
    }
}

/// Keeps a question's Enter and Space from the button that acts until the person has
/// moved the focus, and the focus ring on Cancel: `dialog`'s default response. Gives the
/// handler on `window`, the one the dialog is presented on, to be let go when the question
/// closes.
pub fn guard_focus(dialog: &adw::AlertDialog, window: &gtk::Window) -> glib::SignalHandlerId {
    let keys = Rc::new(RefCell::new(QuestionKeys::default()));
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.connect_key_pressed({
        let (keys, dialog) = (keys.clone(), dialog.downgrade());
        move |_, key, _, _| {
            let cancels = keys.borrow_mut().cancels(key);
            if !cancels {
                return glib::Propagation::Proceed;
            }
            if let Some(dialog) = dialog.upgrade() {
                // Closing gives the close response.
                dialog.close();
            }
            glib::Propagation::Stop
        }
    });
    dialog.add_controller(controller);
    let dialog = dialog.downgrade();
    window.connect_focus_widget_notify(move |window| {
        let Some(dialog) = dialog.upgrade() else {
            return;
        };
        let other_button = gtk::prelude::GtkWindowExt::focus(window).is_some_and(|focus| {
            focus.is::<gtk::Button>()
                && focus.is_ancestor(&dialog)
                && dialog
                    .default_widget()
                    .is_some_and(|cancel| cancel != focus)
        });
        if other_button && !keys.borrow().moved() {
            // Not from inside the change of focus.
            let dialog = dialog.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(cancel) = dialog.upgrade().and_then(|d| d.default_widget()) {
                    cancel.grab_focus();
                }
            });
        }
    })
}

/// What a failure's toast said could not be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// To delete the item with this id for good.
    Delete(String),
    /// To ask for the Trash to be emptied.
    Empty,
}

/// What happens after a failure's toast is shown.
#[derive(Clone, Copy, Debug)]
pub enum Newer<'a> {
    /// A command naming the item with this id.
    Command(&'a str),
    /// What the shell says of emptying the Trash.
    Emptying(TrashEmptying),
}

/// Whether `failure`'s toast, and with it its Try Again, is out of date.
pub fn superseded(failure: &Failure, newer: &Newer) -> bool {
    match (failure, newer) {
        (Failure::Delete(failed), Newer::Command(id)) => failed == id,
        (Failure::Empty, Newer::Emptying(now)) => matches!(now, TrashEmptying::Running { .. }),
        _ => false,
    }
}

/// Whether the person is told that an emptying gave up: on the change to it, someone
/// who may empty the Trash.
pub fn gave_up(before: TrashEmptying, now: TrashEmptying, abilities: Abilities) -> bool {
    now == TrashEmptying::Failed && before != TrashEmptying::Failed && abilities.delete_for_good
}

/// What is being gone through, for which items leave it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Run {
    Inbox,
    Trash,
    #[default]
    Elsewhere,
}

/// The run of the tiles a grid shows with `state`, which is not yet that of the search
/// asked for while an earlier result stays; `before` is what it was.
pub fn run_of(state: &GridState, before: Run) -> Run {
    let everywhere = match &state.search {
        Some(search) if search.results_shown => {
            if search.answer != SearchAnswer::Results {
                return before;
            }
            search.everywhere
        }
        // No search, or none answered yet: the tiles are the place's.
        _ => false,
    };
    match state.place {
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
        Change::ReturnToInbox | Change::MarkSensitive | Change::MarkNotSensitive => false,
        Change::DeleteForGood => true,
        Change::HideAsSensitive => run != Run::Trash,
    }
}

/// Which of the actions on an item's state are offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StateActions {
    pub triage: bool,
    pub trash: bool,
    pub restore: bool,
    /// Delete Permanently.
    pub delete: bool,
    pub mark_sensitive: bool,
    /// Mark as Sensitive…, which asks first: the item goes from view.
    pub hide_as_sensitive: bool,
    pub mark_not_sensitive: bool,
}

impl StateActions {
    /// Whether any of the marks of sensitivity is offered.
    pub fn marks(self) -> bool {
        self.mark_sensitive || self.hide_as_sensitive || self.mark_not_sensitive
    }

    /// The marks of sensitivity alone.
    pub fn marks_alone(self) -> StateActions {
        StateActions {
            mark_sensitive: self.mark_sensitive,
            hide_as_sensitive: self.hide_as_sensitive,
            mark_not_sensitive: self.mark_not_sensitive,
            ..StateActions::default()
        }
    }

    /// With the marks that `sight` and what is `known` of the items give; none unless
    /// `may`.
    pub fn with_marks(self, may: bool, sight: Sight, known: SelectedSensitive) -> StateActions {
        let sees = sight == Sight::Sees;
        StateActions {
            mark_sensitive: may && sees && known != SelectedSensitive::All,
            hide_as_sensitive: may && !sees,
            mark_not_sensitive: may && sees && known != SelectedSensitive::None,
            ..self
        }
    }
}

/// What a tile offers in a grid of `run`: it does not say whether its item is in the
/// Inbox, so only the Inbox offers Mark as Triaged.
/// `known` is what is known of whether the items are sensitive.
pub fn offered(
    run: Run,
    abilities: Abilities,
    sight: Sight,
    known: SelectedSensitive,
) -> StateActions {
    StateActions {
        triage: abilities.triage && run == Run::Inbox,
        trash: abilities.triage && run != Run::Trash,
        restore: abilities.triage && run == Run::Trash,
        delete: abilities.delete_for_good && run == Run::Trash,
        ..StateActions::default()
    }
    .with_marks(abilities.triage && run != Run::Trash, sight, known)
}

/// What is known of whether one item is sensitive, where it has been read.
pub fn known(sensitive: Option<bool>) -> SelectedSensitive {
    match sensitive {
        Some(true) => SelectedSensitive::All,
        Some(false) => SelectedSensitive::None,
        None => SelectedSensitive::SomeOrUnknown,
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

/// One command sent: what it does, to which item, and its place among those sent.
#[derive(Clone, Debug)]
pub struct Command {
    pub id: String,
    pub change: Change,
    /// Higher for a later command.
    pub serial: u64,
}

#[derive(Clone, Copy, Debug)]
struct Taken {
    serial: u64,
    change: Change,
    answered: bool,
}

/// What was done to each item, which says whether it is on its way out of a run: what a
/// grid shows dimmed, and what a viewer steps over. For each item, the commands that
/// have not failed, in the order they were sent.
#[derive(Clone, Debug, Default)]
pub struct Leaving(HashMap<String, Vec<Taken>>);

impl Leaving {
    pub fn stage(&mut self, command: &Command, stage: Stage) {
        // Nothing leaves by it.
        if command.change.stays() {
            return;
        }
        match stage {
            Stage::Begun => self.0.entry(command.id.clone()).or_default().push(Taken {
                serial: command.serial,
                change: command.change,
                answered: false,
            }),
            Stage::Done => {
                let taken = self.0.get_mut(&command.id).into_iter().flatten();
                for taken in taken.filter(|taken| taken.serial == command.serial) {
                    taken.answered = true;
                }
            }
            Stage::Failed => {
                if let Some(taken) = self.0.get_mut(&command.id) {
                    taken.retain(|taken| taken.serial != command.serial);
                    if taken.is_empty() {
                        self.0.remove(&command.id);
                    }
                }
            }
        }
    }

    /// Keeps the commands on their way alone: one answered, well or not, is taken out.
    /// For the pages made meanwhile to start from.
    pub fn on_the_way(&mut self, command: &Command, stage: Stage) {
        match stage {
            Stage::Begun => self.stage(command, stage),
            // Taken out as a failed one is.
            Stage::Done | Stage::Failed => self.stage(command, Stage::Failed),
        }
    }

    /// Whether the item `id` has left `run`, or is on its way out.
    pub fn out(&self, run: Run, id: &str) -> bool {
        let Some(commands) = self.0.get(id) else {
            return false;
        };
        if commands
            .iter()
            .any(|taken| taken.change == Change::DeleteForGood)
        {
            return true;
        }
        if run != Run::Trash
            && commands
                .iter()
                .any(|taken| taken.change == Change::HideAsSensitive)
        {
            return true;
        }
        let (mut trashed, mut triaged) = (None, false);
        for taken in commands {
            match taken.change {
                Change::Trash => trashed = Some(true),
                Change::Restore => trashed = Some(false),
                Change::Triage => triaged = true,
                Change::ReturnToInbox => triaged = false,
                Change::DeleteForGood
                | Change::MarkSensitive
                | Change::HideAsSensitive
                | Change::MarkNotSensitive => {}
            }
        }
        match run {
            Run::Trash => trashed == Some(false),
            Run::Inbox => trashed == Some(true) || triaged,
            Run::Elsewhere => trashed == Some(true),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Forgets the answered ids that no tile shows any more: until the reload has taken
    /// its tile, an answered item stays dimmed.
    pub fn prune(&mut self, still_shown: impl Fn(&str) -> bool) {
        self.0
            .retain(|id, taken| taken.iter().any(|taken| !taken.answered) || still_shown(id));
    }

    /// Forgets the answered ids: the person reads the place again. Not those deleted
    /// for good, which the read does not bring back.
    pub fn forget_answered(&mut self) {
        self.0.retain(|_, taken| {
            taken
                .iter()
                .any(|taken| !taken.answered || taken.change == Change::DeleteForGood)
        });
    }
}

/// What says which items a selection names.
pub trait Holds {
    fn holds_item(&self, id: &str) -> bool;
}

impl Holds for Arc<Selected> {
    fn holds_item(&self, id: &str) -> bool {
        self.holds(id.to_owned())
    }
}

/// What a grid's tiles are of: its place, or the results of a search of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shows {
    pub place: Place,
    /// The search's text and whether it is of the whole library.
    pub search: Option<(String, bool)>,
}

impl Shows {
    /// What a grid of `place` with `search` set shows: until the results are shown, the
    /// tiles are the place's.
    pub fn of(place: Place, search: Option<&SearchView>) -> Shows {
        Shows {
            place,
            search: search
                .filter(|search| search.results_shown)
                .map(|search| (search.text.clone(), search.everywhere)),
        }
    }
}

/// A selection whose action is sent: what the tiles of its items are dimmed by.
#[derive(Clone)]
pub struct SentSelection<T = Arc<Selected>> {
    /// Higher for a later one.
    pub serial: u64,
    pub of: T,
    pub change: Change,
    /// What the grid it was taken from showed.
    pub from: Shows,
    /// Whether it is everything in that grid, less some: then it holds items the grid
    /// never had, those of other places among them.
    pub everything: bool,
}

/// The selections on their way, and those done whose items' tiles may not be gone yet.
#[derive(Clone)]
pub struct Selections<T = Arc<Selected>>(Vec<(SentSelection<T>, Option<u64>)>);

impl<T> Default for Selections<T> {
    fn default() -> Selections<T> {
        Selections(Vec::new())
    }
}

impl<T: Holds + Clone> Selections<T> {
    /// `Begun` adds it; `Done`, answered at the grid's `tiles_version`, keeps it until the
    /// grid has caught up; `Failed`, which is also an answer of nothing changed, an Undo
    /// and a delete for good the library has taken, forgets it.
    pub fn stage(&mut self, sent: &SentSelection<T>, stage: Stage, tiles_version: u64) {
        match stage {
            // Nothing leaves by a mark that stays.
            Stage::Begun if sent.change.stays() => {}
            Stage::Begun => self.0.push((sent.clone(), None)),
            Stage::Done => {
                for (held, answered) in &mut self.0 {
                    if held.serial == sent.serial {
                        *answered = Some(tiles_version);
                    }
                }
            }
            Stage::Failed => self.0.retain(|(held, _)| held.serial != sent.serial),
        }
    }

    /// Keeps those on their way alone, for the pages made meanwhile to start from.
    pub fn on_the_way(&mut self, sent: &SentSelection<T>, stage: Stage) {
        match stage {
            Stage::Begun => self.stage(sent, stage, 0),
            Stage::Done | Stage::Failed => self.stage(sent, Stage::Failed, 0),
        }
    }

    /// Whether the item `id` is on its way out of `run`, in a grid that shows `shows`.
    /// Everything less some holds every other item too, so it says so only where what it
    /// was taken from is shown.
    pub fn out(&self, run: Run, shows: &Shows, id: &str) -> bool {
        self.0.iter().any(|(sent, _)| {
            leaves(run, sent.change)
                && (!sent.everything || sent.from == *shows)
                && sent.of.holds_item(id)
        })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Forgets the answered ones the grid has caught up with: a selection picked by hand
    /// when no tile shown is held by it, and everything at a later `tiles_version` than
    /// that of its answer, since it holds items added later too.
    pub fn prune(&mut self, tiles_version: u64, shows_held: impl Fn(&T) -> bool) {
        self.0.retain(|(sent, answered)| match answered {
            None => true,
            Some(at) if sent.everything => tiles_version <= *at,
            Some(_) => shows_held(&sent.of),
        });
    }

    /// Forgets the answered ones: the person reads the place again.
    pub fn forget_answered(&mut self) {
        self.0.retain(|(_, answered)| answered.is_none());
    }
}

/// What a grid dims: the run of the tiles it shows, and what was done to their items.
/// The page and its tiles share it.
#[derive(Default)]
pub struct Dimming {
    pub run: Cell<Run>,
    /// What the grid shows, once it is known.
    pub shows: RefCell<Option<Shows>>,
    pub leaving: RefCell<Leaving>,
    pub selections: RefCell<Selections>,
    /// Whether the page has shown an item's tile.
    read: Cell<bool>,
}

impl Dimming {
    /// Forgets the answered ids that no tile shows any more (`Leaving::prune`), once the
    /// page has shown an item's tile: until then its first read, which may be from before
    /// the change, is still to come.
    pub fn prune(
        &self,
        shows_item: impl Fn() -> bool,
        still_shown: impl Fn(&str) -> bool,
        tiles_version: u64,
        shows_held: impl Fn(&Arc<Selected>) -> bool,
    ) {
        if !self.read.get() {
            self.read.set(shows_item());
        }
        // With none on its way, the tiles are not looked through.
        if self.read.get() {
            if !self.leaving.borrow().is_empty() {
                self.leaving.borrow_mut().prune(still_shown);
            }
            if !self.selections.borrow().is_empty() {
                self.selections
                    .borrow_mut()
                    .prune(tiles_version, shows_held);
            }
        }
    }

    pub fn dims(&self, id: &str) -> bool {
        self.leaving.borrow().out(self.run.get(), id)
            || (self.shows.borrow().as_ref())
                .is_some_and(|shows| self.selections.borrow().out(self.run.get(), shows, id))
    }
}

/// What was done to the item a viewer shows that its state may not yet say: it is not
/// acted on so again until another item is shown, or the action failed or was undone.
#[derive(Debug, Default)]
pub struct Acted {
    state: Option<Command>,
    /// The last mark of sensitivity, kept apart: a triage sent meanwhile stays masked.
    sensitive: Option<Command>,
}

impl Acted {
    /// Takes `stage` of `command`, while the viewer shows the item `shown`.
    pub fn stage(&mut self, shown: Option<&str>, command: &Command, stage: Stage) {
        if command.change.of_sensitive() {
            match stage {
                Stage::Begun => {
                    if shown == Some(command.id.as_str()) {
                        self.sensitive = Some(command.clone());
                    }
                }
                Stage::Failed => {
                    self.sensitive
                        .take_if(|acted| acted.serial == command.serial);
                }
                Stage::Done => {}
            }
            return;
        }
        // A delete for good has no Undo and is not one.
        let undo = command.change.undo().is_none() && command.change != Change::DeleteForGood;
        match stage {
            Stage::Begun if !undo => {
                if shown == Some(command.id.as_str()) {
                    self.state = Some(command.clone());
                }
            }
            Stage::Begun => {
                self.state.take_if(|acted| acted.id == command.id);
            }
            Stage::Failed => {
                self.state.take_if(|acted| acted.serial == command.serial);
            }
            Stage::Done => {}
        }
    }

    /// The item `id` is read to be `sensitive` or not: once it says what the last mark
    /// asked for, the mark is not needed.
    pub fn read(&mut self, id: &str, sensitive: Option<bool>) {
        self.sensitive.take_if(|acted| {
            acted.id == id && sensitive.is_some() && acted.change.asks_sensitive() == sensitive
        });
    }

    /// Another item is shown.
    pub fn clear(&mut self) {
        *self = Acted::default();
    }

    /// What is left of `offered` for the item `id`: after a mark of sensitivity the
    /// opposite one, after a move to the Trash no action, after a mark as triaged the
    /// other one, after a delete for good none.
    pub fn mask(&self, id: &str, mut offered: StateActions) -> StateActions {
        if let Some(acted) = self.sensitive.as_ref().filter(|acted| acted.id == id)
            && offered.marks()
        {
            offered.mark_sensitive = acted.change == Change::MarkNotSensitive;
            offered.mark_not_sensitive = acted.change == Change::MarkSensitive;
            offered.hide_as_sensitive = false;
        }
        if let Some(acted) = self.state.as_ref().filter(|acted| acted.id == id) {
            offered.triage = false;
            if acted.change == Change::Trash {
                offered = StateActions {
                    restore: offered.restore,
                    delete: offered.delete,
                    ..StateActions::default()
                };
            }
            if acted.change == Change::DeleteForGood {
                offered = StateActions::default();
            }
        }
        offered
    }
}

/// Whether `change` to the item `id` leaves nothing to undo for the toast `shown`, of a
/// change to an item: a Restore or a delete for good of what was moved to the Trash.
pub fn overtakes(change: Change, id: &str, shown: Option<&(String, Change)>) -> bool {
    matches!(change, Change::Restore | Change::DeleteForGood)
        && shown.is_some_and(|(moved, done)| moved == id && *done == Change::Trash)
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
    /// The keys down.
    down: RefCell<HashSet<gdk::Key>>,
    repeating: Cell<bool>,
}

impl Repeats {
    // The same key is pressed as `m` and may be let go as `M`.
    pub fn press(&self, key: gdk::Key) {
        let new = self.down.borrow_mut().insert(key.to_lower());
        self.repeating.set(!new);
    }

    pub fn release(&self, key: gdk::Key) {
        self.down.borrow_mut().remove(&key.to_lower());
    }

    /// The window lost the keyboard: no key is known to be down.
    pub fn clear(&self) {
        self.down.borrow_mut().clear();
        self.repeating.set(false);
    }

    pub fn is_repeat(&self) -> bool {
        self.repeating.get()
    }
}

/// Told to show the item again, when its action is undone.
pub type Undone = Option<Rc<dyn Fn()>>;

/// Told of every command, for the grid and the viewer.
pub type OnStage = Box<dyn Fn(&Command, Stage)>;

/// The window's actions on an item's state.
pub struct ItemStates {
    shell: Arc<ShellModel>,
    toasts: Rc<Toasts>,
    /// The toast of the last action or failure.
    toast: RefCell<Option<adw::Toast>>,
    /// The item and the change the toast says were done, while it is one that does.
    said: RefCell<Option<(String, Change)>>,
    /// The serial of the last command sent.
    serial: Cell<u64>,
    /// A question is open: no other is asked.
    asking: Cell<bool>,
    /// What the shell last said of emptying the Trash.
    emptying: Cell<TrashEmptying>,
    on_stage: OnStage,
    /// What the toast says failed, while a newer happening can put it out of date.
    failure: RefCell<Option<Failure>>,
    /// Called as each question closes.
    on_question_closed: Box<dyn Fn()>,
}

impl ItemStates {
    pub fn new(
        shell: Arc<ShellModel>,
        toasts: Rc<Toasts>,
        on_stage: OnStage,
        on_question_closed: Box<dyn Fn()>,
    ) -> Rc<ItemStates> {
        Rc::new(ItemStates {
            shell,
            toasts,
            toast: RefCell::new(None),
            said: RefCell::new(None),
            serial: Cell::new(0),
            asking: Cell::new(false),
            emptying: Cell::new(TrashEmptying::No),
            on_stage,
            failure: RefCell::new(None),
            on_question_closed,
        })
    }

    /// Does `change` to `subject`, saying so at once, with Undo. `undone` is called when
    /// Undo is pressed.
    pub fn act(self: &Rc<Self>, change: Change, subject: Subject, undone: Undone) {
        let undo_pressed = Rc::new(Cell::new(false));
        let (carried, was_carried) = oneshot::channel();
        if overtakes(change, &subject.id, self.said.borrow().as_ref())
            && let Some(toast) = self.toast.borrow().clone()
        {
            toast.dismiss();
        }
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
            if change == Change::Trash {
                self.note_moved(&toast);
            }
            let undo = change.undo().is_some();
            self.show(toast, Some((subject.id.clone(), change)), undo);
        }
        let this = self.clone();
        self.send(change, subject.clone(), async move |result| {
            let _ = carried.send(result.is_ok());
            if let Err(error) = result
                && let Some(text) =
                    action_failure(&error, change, subject.name.as_deref(), undo_pressed.get())
            {
                let again = Rc::downgrade(&this);
                let failure =
                    (change == Change::DeleteForGood).then(|| Failure::Delete(subject.id.clone()));
                this.failed(text, failure, move || {
                    if let Some(this) = again.upgrade() {
                        this.act(change, subject.clone(), undone.clone());
                    }
                });
            }
        });
    }

    /// Asks whether to delete `subject` for good, and on "Delete" alone calls `then`
    /// with that subject, whose id is taken now and not looked up again.
    pub fn ask_delete(self: &Rc<Self>, subject: Subject, then: impl FnOnce(Subject) + 'static) {
        let question = delete_question(subject.name.as_deref());
        let appearance = adw::ResponseAppearance::Destructive;
        self.ask(question, appearance, move |_| then(subject), || {});
    }

    /// Asks whether to mark `subject` sensitive, which takes it from view, and on "Mark
    /// as Sensitive" alone calls `then` with it.
    pub fn ask_hide(
        self: &Rc<Self>,
        subject: Subject,
        sight: Sight,
        then: impl FnOnce(Subject) + 'static,
    ) {
        let question = sensitive_question(subject.name.as_deref(), sight);
        let appearance = adw::ResponseAppearance::Default;
        self.ask(question, appearance, move |_| then(subject), || {});
    }

    /// Asks whether to empty the Trash, which holds items hidden from the person or not
    /// (`unseen`), and on "Empty Trash" alone does. `closed` is called once the question
    /// has closed, however it was answered.
    pub fn ask_empty_trash(self: &Rc<Self>, unseen: bool, closed: impl Fn() + 'static) {
        let appearance = adw::ResponseAppearance::Destructive;
        let confirmed = |this: &Rc<ItemStates>| this.empty_trash();
        self.ask(empty_trash_question(unseen), appearance, confirmed, closed);
    }

    /// Presents `question` over the window, unless one is open already, with its other
    /// response as `appearance`.
    pub(crate) fn ask(
        self: &Rc<Self>,
        question: Question,
        appearance: adw::ResponseAppearance,
        confirmed: impl FnOnce(&Rc<Self>) + 'static,
        closed: impl Fn() + 'static,
    ) {
        if self.asking.replace(true) {
            return;
        }
        let dialog = adw::AlertDialog::new(Some(&question.heading), Some(&question.body));
        dialog.add_responses(&[
            (RESPONSES.cancel, strings::cancel()),
            (RESPONSES.confirm, question.confirm),
        ]);
        dialog.set_response_appearance(RESPONSES.confirm, appearance);
        // Enter and Escape give nothing up.
        dialog.set_default_response(Some(RESPONSES.default));
        dialog.set_close_response(RESPONSES.close);
        let confirmed = Cell::new(Some(confirmed));
        dialog.connect_response(None, {
            let this = Rc::downgrade(self);
            move |_, response| {
                if RESPONSES.acts(response)
                    && let Some(this) = this.upgrade()
                    && let Some(confirmed) = confirmed.take()
                {
                    confirmed(&this);
                }
            }
        });
        let keys = self
            .toasts
            .overlay()
            .root()
            .and_downcast::<gtk::Window>()
            .map(|window| (guard_focus(&dialog, &window), window));
        // However it goes, the question is over.
        dialog.connect_closed({
            let this = Rc::downgrade(self);
            let watched = Cell::new(keys);
            move |_| {
                if let Some((handler, window)) = watched.take() {
                    window.disconnect(handler);
                }
                if let Some(this) = this.upgrade() {
                    this.asking.set(false);
                    (this.on_question_closed)();
                }
                closed();
            }
        });
        dialog.present(Some(self.toasts.overlay()));
    }

    /// Asks the library to empty the Trash, counted for quitting until it has taken the
    /// request: the emptying itself goes on by itself.
    fn empty_trash(self: &Rc<Self>) {
        let guard = pending::app().begin();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let result = this.shell.empty_trash().await;
            drop(guard);
            if let Err(error) = result {
                let again = Rc::downgrade(&this);
                this.failed(empty_refused(&error), Some(Failure::Empty), move || {
                    if let Some(this) = again.upgrade() {
                        this.empty_trash();
                    }
                });
            }
        });
    }

    /// The shell's state says `now` of emptying the Trash.
    pub fn emptying_changed(self: &Rc<Self>, now: TrashEmptying, abilities: Abilities) {
        let before = self.emptying.replace(now);
        if before != now {
            self.drop_superseded(&Newer::Emptying(now));
        }
        if gave_up(before, now, abilities) {
            let text = ToastText {
                text: strings::trash_not_emptied().to_owned(),
                retry: false,
            };
            self.failed(text, None, || {});
        }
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
                // The inverse of a move to the Trash alone restores.
                let moved = (change == Change::Restore).then(|| subject.id.clone());
                this.failed_undo(text, moved, move || {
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
        self.drop_superseded(&Newer::Command(&subject.id));
        self.serial.set(self.serial.get() + 1);
        let command = Command {
            id: subject.id,
            change,
            serial: self.serial.get(),
        };
        (self.on_stage)(&command, Stage::Begun);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let id = command.id.clone();
            let result = match change {
                Change::Trash => this.shell.move_to_trash(id.clone()).await,
                Change::Restore => this.shell.restore(id.clone()).await,
                Change::Triage => this.shell.mark_triaged(id.clone()).await,
                Change::ReturnToInbox => this.shell.return_to_inbox(id.clone()).await,
                Change::DeleteForGood => this.shell.delete_for_good(id.clone()).await,
                Change::MarkSensitive | Change::HideAsSensitive => {
                    this.shell.set_sensitive(id.clone(), true).await
                }
                Change::MarkNotSensitive => this.shell.set_sensitive(id.clone(), false).await,
            };
            drop(guard);
            let stage = match &result {
                Ok(()) | Err(StateError::Gone) => Stage::Done,
                Err(_) => Stage::Failed,
            };
            (this.on_stage)(&command, stage);
            answered(result).await;
        });
    }

    /// Takes down a failure's toast that `newer` puts out of date.
    fn drop_superseded(&self, newer: &Newer) {
        let out = self
            .failure
            .borrow()
            .as_ref()
            .is_some_and(|failure| superseded(failure, newer));
        if out {
            self.failure.take();
            if let Some(toast) = self.toast.borrow().clone() {
                toast.dismiss();
            }
        }
    }

    fn failed(
        self: &Rc<Self>,
        text: ToastText,
        failure: Option<Failure>,
        again: impl Fn() + 'static,
    ) {
        self.show(failure_with_retry(&text, again), None, false);
        *self.failure.borrow_mut() = failure;
    }

    /// An Undo's failure: Ctrl+Z presses its Try Again. That of a move to the Trash,
    /// whose item's id is `moved`, goes as the move's own toast does.
    fn failed_undo(
        self: &Rc<Self>,
        text: ToastText,
        moved: Option<String>,
        again: impl Fn() + 'static,
    ) {
        let toast = failure_with_retry(&text, again);
        if moved.is_some() {
            self.note_moved(&toast);
        }
        self.show(toast, moved.map(|id| (id, Change::Trash)), text.retry);
    }

    /// `toast`, about to be shown, is of a move to the Trash.
    pub(crate) fn note_moved(&self, toast: &adw::Toast) {
        self.toasts.of_a_move(toast);
    }

    /// Takes down the toast of the last move to the Trash, if it still shows.
    pub(crate) fn drop_move_toast(&self) {
        self.toasts.drop_move_toast();
    }

    /// Shows `toast` at once, in place of the one before; `said` is what it says was
    /// done, and Ctrl+Z presses its button when `undo`.
    pub(crate) fn show(&self, toast: adw::Toast, said: Option<(String, Change)>, undo: bool) {
        *self.said.borrow_mut() = said;
        self.failure.take();
        let before = self.toast.borrow_mut().replace(toast.clone());
        if let Some(before) = before {
            before.dismiss();
        }
        if undo {
            self.toasts.add_with_undo(toast);
        } else {
            self.toasts.add(toast);
        }
    }
}

/// A failure's toast, with Try Again where it can help.
fn failure_with_retry(text: &ToastText, again: impl Fn() + 'static) -> adw::Toast {
    let toast = toast(&text.text);
    if text.retry {
        toast.set_button_label(Some(strings::try_again()));
        toast.connect_button_clicked(move |_| again());
    }
    toast
}

/// A toast of `text`, which is not markup, shown ahead of any that wait.
pub(crate) fn toast(text: &str) -> adw::Toast {
    adw::Toast::builder()
        .use_markup(false)
        .title(text)
        .priority(adw::ToastPriority::High)
        .build()
}

#[cfg(test)]
mod tests {
    use hoard_core::grid::{GridStatus, SearchAnswer, SearchView};
    use hoard_core::query::{QueryCheck, QueryState};

    use super::*;

    const CHANGES: [Change; 8] = [
        Change::MarkSensitive,
        Change::HideAsSensitive,
        Change::MarkNotSensitive,
        Change::DeleteForGood,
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

    fn admin() -> Abilities {
        Abilities {
            delete_for_good: true,
            ..abilities(true)
        }
    }

    #[test]
    fn a_delete_for_good_has_no_undo_and_says_nothing_when_done() {
        assert_eq!(Change::DeleteForGood.undo(), None);
        assert_eq!(done_toast(Change::DeleteForGood, Some("a")), None);
        assert_eq!(done_toast(Change::DeleteForGood, None), None);
    }

    #[test]
    fn a_failed_delete_says_so_by_error() {
        let toast = |error| failure_toast(&error, Change::DeleteForGood, Some("a & <b>"));
        let said = |text: &str, retry| {
            Some(ToastText {
                text: text.into(),
                retry,
            })
        };
        let could_not = "Couldn't delete “a & <b>”";
        assert_eq!(toast(no_answer()), said(could_not, true));
        assert_eq!(toast(failed()), said(could_not, true));
        assert_eq!(toast(StateError::NotInTrash), said(could_not, false));
        assert_eq!(toast(StateError::NoLibrary), said(could_not, false));
        assert_eq!(
            toast(StateError::NotAllowed),
            said("You can no longer delete items permanently", false)
        );
        assert_eq!(toast(StateError::Gone), None);
        assert_eq!(
            failure_toast(&failed(), Change::DeleteForGood, None)
                .unwrap()
                .text,
            "Couldn't delete the item"
        );
    }

    #[test]
    fn the_questions_name_what_will_be_lost() {
        let named = delete_question(Some("a & <b>.png"));
        assert_eq!(named.heading, "Permanently Delete “a & <b>.png”?");
        assert_eq!(
            named.body,
            "It will be removed from the library with its files. This can't be undone."
        );
        assert_eq!(named.confirm, "Delete");
        assert_eq!(
            delete_question(None).heading,
            "Permanently Delete This Item?"
        );
        let empty = empty_trash_question(false);
        assert_eq!(empty.heading, "Empty the Trash?");
        assert_eq!(
            empty.body,
            "Every item in the Trash will be permanently deleted with its files. This can't be undone."
        );
        assert_eq!(empty.confirm, "Empty Trash");
        assert_eq!(
            empty_trash_question(true).body,
            "Every item in the Trash will be permanently deleted with its files. This can't be undone. This includes sensitive items, which are hidden."
        );
    }

    #[test]
    fn a_question_is_answered_with_cancel_until_the_person_moves_the_focus() {
        use gdk::Key;
        let presses = [
            Key::Return,
            Key::KP_Enter,
            Key::ISO_Enter,
            Key::space,
            Key::KP_Space,
        ];
        let mut keys = QuestionKeys::default();
        for key in presses {
            assert!(keys.cancels(key));
        }
        // Escape and other keys are the dialog's, and move nothing.
        for key in [Key::Escape, Key::a, Key::Delete, Key::Shift_L] {
            assert!(!keys.cancels(key));
        }
        assert!(!keys.moved());
        assert!(keys.cancels(Key::Return));
        for moving in [
            Key::Tab,
            Key::ISO_Left_Tab,
            Key::KP_Tab,
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::KP_Left,
            Key::KP_Right,
            Key::KP_Up,
            Key::KP_Down,
        ] {
            let mut keys = QuestionKeys::default();
            assert!(!keys.cancels(moving));
            assert!(keys.moved());
            for key in presses {
                assert!(!keys.cancels(key));
            }
        }
    }

    #[test]
    fn cancel_is_the_default_and_escapes_and_the_other_response_alone_acts() {
        assert_eq!(RESPONSES.default, RESPONSES.cancel);
        assert_eq!(RESPONSES.close, RESPONSES.cancel);
        assert_ne!(RESPONSES.confirm, RESPONSES.cancel);
        assert!(RESPONSES.acts(RESPONSES.confirm));
        assert!(!RESPONSES.acts(RESPONSES.cancel));
        assert!(!RESPONSES.acts("close"));
    }

    #[test]
    fn a_failure_is_taken_down_by_what_overtakes_it() {
        let running = TrashEmptying::Running {
            done: 0,
            total: None,
        };
        let delete = Failure::Delete("a".into());
        assert!(superseded(&delete, &Newer::Command("a")));
        assert!(!superseded(&delete, &Newer::Command("b")));
        assert!(!superseded(&delete, &Newer::Emptying(running)));
        assert!(superseded(&Failure::Empty, &Newer::Emptying(running)));
        for emptying in [TrashEmptying::No, TrashEmptying::Failed] {
            assert!(!superseded(&Failure::Empty, &Newer::Emptying(emptying)));
        }
        assert!(!superseded(&Failure::Empty, &Newer::Command("a")));
    }

    #[test]
    fn a_request_to_empty_that_was_not_taken_says_so() {
        for (error, retry) in [
            (no_answer(), true),
            (failed(), true),
            (StateError::NoLibrary, false),
        ] {
            assert_eq!(
                empty_refused(&error),
                ToastText {
                    text: "Couldn't empty the Trash".into(),
                    retry,
                }
            );
        }
        assert_eq!(
            empty_refused(&StateError::NotAllowed),
            ToastText {
                text: "You can no longer delete items permanently".into(),
                retry: false,
            }
        );
    }

    #[test]
    fn an_emptying_that_gave_up_is_said_once_to_an_admin() {
        use TrashEmptying::{Failed, No, Running};
        let running = Running {
            done: 1,
            total: None,
        };
        assert!(gave_up(running, Failed, admin()));
        assert!(gave_up(No, Failed, admin()));
        // The same state told again.
        assert!(!gave_up(Failed, Failed, admin()));
        assert!(!gave_up(running, No, admin()));
        assert!(!gave_up(running, Failed, abilities(true)));
    }

    #[test]
    fn delete_permanently_is_offered_to_an_admin_in_the_trash_alone() {
        let trash = run_offered(Run::Trash, admin());
        assert!(trash.delete && trash.restore);
        assert!(!run_offered(Run::Trash, abilities(true)).delete);
        for run in [Run::Inbox, Run::Elsewhere] {
            assert!(!run_offered(run, admin()).delete);
        }
    }

    #[test]
    fn a_deleted_item_has_left_every_run_and_never_comes_back() {
        let runs = [Run::Inbox, Run::Trash, Run::Elsewhere];
        assert!(runs.iter().all(|&run| leaves(run, Change::DeleteForGood)));
        let mut leaving = after(&[(1, Change::DeleteForGood, Begun)]);
        assert!(runs.iter().all(|&run| leaving.out(run, "a")));
        leaving.stage(&command(2, Restore), Begun);
        assert!(leaving.out(Run::Trash, "a"));
        // Carried out, and read again before the tile is gone.
        leaving.stage(&command(1, Change::DeleteForGood), Done);
        leaving.stage(&command(2, Restore), Done);
        leaving.forget_answered();
        assert!(leaving.out(Run::Trash, "a"));
        leaving.prune(|_| false);
        assert!(leaving.is_empty());
        // One that failed leaves the tile as it was.
        let leaving = after(&[
            (1, Change::DeleteForGood, Begun),
            (1, Change::DeleteForGood, Failed),
        ]);
        assert!(!leaving.out(Run::Trash, "a"));
    }

    #[test]
    fn an_item_being_deleted_is_not_acted_on_again() {
        let all = StateActions {
            triage: true,
            trash: true,
            restore: true,
            delete: true,
            ..StateActions::default()
        };
        let mut acted = Acted::default();
        acted.stage(Some("a"), &command(1, Change::DeleteForGood), Begun);
        assert_eq!(acted.mask("a", all), StateActions::default());
        acted.stage(Some("a"), &command(1, Change::DeleteForGood), Failed);
        assert_eq!(acted.mask("a", all), all);
    }

    fn no_answer() -> StateError {
        StateError::NoAnswer { detail: "x".into() }
    }

    fn failed() -> StateError {
        StateError::Failed { detail: "x".into() }
    }

    /// What is offered without the marks of sensitivity, which have tests of their own.
    fn run_offered(run: Run, abilities: Abilities) -> StateActions {
        let mut offered = offered(run, abilities, Sight::Sees, SelectedSensitive::None);
        offered.mark_sensitive = false;
        offered
    }

    #[test]
    fn the_marks_offered_are_by_run_role_sight_and_what_is_known() {
        use SelectedSensitive::{All, None as Not, SomeOrUnknown};
        let marks = |run, who, sight, known| {
            let o = offered(run, who, sight, known);
            (o.mark_sensitive, o.hide_as_sensitive, o.mark_not_sensitive)
        };
        for run in [Run::Inbox, Run::Elsewhere] {
            for who in [abilities(true), admin()] {
                assert_eq!(marks(run, who, Sight::Sees, Not), (true, false, false));
                assert_eq!(marks(run, who, Sight::Sees, All), (false, false, true));
                assert_eq!(
                    marks(run, who, Sight::Sees, SomeOrUnknown),
                    (true, false, true)
                );
                for sight in [Sight::TurnedOff, Sight::NotGranted] {
                    for known in [Not, All, SomeOrUnknown] {
                        assert_eq!(marks(run, who, sight, known), (false, true, false));
                    }
                }
            }
        }
        for sight in [Sight::Sees, Sight::TurnedOff, Sight::NotGranted] {
            for known in [Not, All, SomeOrUnknown] {
                assert_eq!(
                    marks(Run::Trash, admin(), sight, known),
                    (false, false, false)
                );
                for run in [Run::Inbox, Run::Elsewhere, Run::Trash] {
                    assert_eq!(
                        marks(run, abilities(false), sight, known),
                        (false, false, false)
                    );
                }
            }
        }
    }

    #[test]
    fn sight_needs_the_grant_and_the_switch() {
        assert_eq!(Sight::default(), Sight::NotGranted);
        assert_eq!(Sight::from_account(true, true), Sight::Sees);
        assert_eq!(Sight::from_account(true, false), Sight::TurnedOff);
        for shows in [false, true] {
            assert_eq!(Sight::from_account(false, shows), Sight::NotGranted);
        }
    }

    #[test]
    fn a_mark_that_hides_leaves_every_run_but_the_trashs_and_another_none() {
        let all = [Run::Inbox, Run::Trash, Run::Elsewhere];
        let left = |change| all.map(|run| leaves(run, change));
        assert_eq!(left(Change::HideAsSensitive), [true, false, true]);
        for change in [Change::MarkSensitive, Change::MarkNotSensitive] {
            assert_eq!(left(change), [false; 3]);
            // Nor is it kept as leaving, answered or not.
            let mut leaving = after(&[(1, change, Begun)]);
            assert!(leaving.is_empty());
            leaving.stage(&command(1, change), Done);
            assert!(leaving.is_empty());
            for of in selections() {
                let mut held = Selections::default();
                held.stage(&sent(1, of, change), Begun, 3);
                assert!(held.is_empty());
            }
        }
        let hidden = after(&[(1, Change::HideAsSensitive, Begun)]);
        assert_eq!(all.map(|run| hidden.out(run, "a")), [true, false, true]);
        let failed = after(&[
            (1, Change::HideAsSensitive, Begun),
            (1, Change::HideAsSensitive, Failed),
        ]);
        assert!(!failed.out(Run::Elsewhere, "a"));
        for of in selections() {
            let mut held = Selections::default();
            held.stage(&sent(1, of, Change::HideAsSensitive), Begun, 3);
            assert!(held.out(Run::Elsewhere, &all_shown(), "a"));
            assert!(held.out(Run::Inbox, &all_shown(), "a"));
            assert!(!held.out(Run::Trash, &all_shown(), "a"));
        }
    }

    #[test]
    fn a_mark_has_its_undo_and_a_hide_none_and_says_nothing() {
        assert_eq!(Change::MarkSensitive.undo(), Some(Change::MarkNotSensitive));
        assert_eq!(Change::MarkNotSensitive.undo(), Some(Change::MarkSensitive));
        assert_eq!(Change::HideAsSensitive.undo(), None);
        assert_eq!(
            done_toast(Change::MarkSensitive, Some("a.png")).as_deref(),
            Some("“a.png” marked as sensitive")
        );
        assert_eq!(
            done_toast(Change::MarkSensitive, None).as_deref(),
            Some("Item marked as sensitive")
        );
        assert_eq!(
            done_toast(Change::MarkNotSensitive, Some("a.png")).as_deref(),
            Some("“a.png” marked as not sensitive")
        );
        assert_eq!(
            done_toast(Change::MarkNotSensitive, None).as_deref(),
            Some("Item marked as not sensitive")
        );
        assert_eq!(done_toast(Change::HideAsSensitive, Some("a.png")), None);
        assert_eq!(done_toast(Change::HideAsSensitive, None), None);
    }

    #[test]
    fn a_failed_mark_says_so_and_tries_again() {
        for (change, named, unnamed) in [
            (
                Change::MarkSensitive,
                "Couldn't mark “a.png” as sensitive",
                "Couldn't mark the item as sensitive",
            ),
            (
                Change::HideAsSensitive,
                "Couldn't mark “a.png” as sensitive",
                "Couldn't mark the item as sensitive",
            ),
            (
                Change::MarkNotSensitive,
                "Couldn't mark “a.png” as not sensitive",
                "Couldn't mark the item as not sensitive",
            ),
        ] {
            for (name, text) in [(Some("a.png"), named), (None, unnamed)] {
                assert_eq!(
                    failure_toast(&no_answer(), change, name),
                    Some(ToastText {
                        text: text.into(),
                        retry: true,
                    })
                );
            }
        }
    }

    #[test]
    fn the_question_before_a_hide_says_why_it_will_not_be_seen() {
        let off = "Sensitive items are not shown on this computer, so these will disappear from view. To see them again, turn on Show Sensitive Items in Preferences.";
        let not_granted = "Sensitive items are not shown to you, so these will disappear from view. Someone who sees sensitive items can show them again.";
        for (sight, body) in [(Sight::TurnedOff, off), (Sight::NotGranted, not_granted)] {
            assert_eq!(
                sensitive_question(Some("a.png"), sight),
                Question {
                    heading: "Mark “a.png” as Sensitive?".into(),
                    body: body.into(),
                    confirm: "Mark as Sensitive",
                }
            );
            assert_eq!(
                sensitive_question(None, sight).heading,
                "Mark This Item as Sensitive?"
            );
        }
    }

    #[test]
    fn the_viewers_entry_is_the_opposite_once_a_mark_is_sent() {
        let sees = |known| offered(Run::Elsewhere, abilities(true), Sight::Sees, known);
        let (plain, sensitive) = (sees(SelectedSensitive::None), sees(SelectedSensitive::All));
        let shown = Some("a");
        let mut acted = Acted::default();
        acted.stage(shown, &command(1, Change::MarkSensitive), Begun);
        assert_eq!(acted.mask("a", plain), sensitive);
        assert_eq!(acted.mask("b", plain), plain);
        // Back after a failure.
        acted.stage(shown, &command(1, Change::MarkSensitive), Failed);
        assert_eq!(acted.mask("a", plain), plain);
        // What the item says, once it has been read so.
        acted.stage(shown, &command(2, Change::MarkSensitive), Begun);
        acted.stage(shown, &command(2, Change::MarkSensitive), Done);
        acted.read("a", Some(false));
        assert_eq!(acted.mask("a", plain), sensitive);
        acted.read("a", None);
        assert_eq!(acted.mask("a", plain), sensitive);
        acted.read("a", Some(true));
        assert_eq!(acted.mask("a", sensitive), sensitive);
        acted.stage(shown, &command(3, Change::MarkNotSensitive), Begun);
        assert_eq!(acted.mask("a", sensitive), plain);
        // A triage sent meanwhile stays masked, whichever came first.
        let inbox = offered(
            Run::Inbox,
            abilities(true),
            Sight::Sees,
            SelectedSensitive::None,
        );
        let mut acted = Acted::default();
        acted.stage(shown, &command(4, Triage), Begun);
        acted.stage(shown, &command(5, Change::MarkSensitive), Begun);
        assert!(!acted.mask("a", inbox).triage);
        assert!(acted.mask("a", inbox).mark_not_sensitive);
        acted.stage(shown, &command(5, Change::MarkSensitive), Failed);
        assert!(!acted.mask("a", inbox).triage);
        assert!(acted.mask("a", inbox).mark_sensitive);
        // A move to the Trash leaves no mark to make.
        acted.stage(shown, &command(6, Trash), Begun);
        assert!(!acted.mask("a", inbox).marks());
        // Another item.
        acted.clear();
        assert_eq!(acted.mask("a", inbox), inbox);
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
            let refused = if change == Change::DeleteForGood {
                "You can no longer delete items permanently"
            } else {
                "You can no longer change the Inbox and the Trash of this library"
            };
            assert_eq!(
                failure_toast(&StateError::NotAllowed, change, Some("a")),
                Some(ToastText {
                    text: refused.into(),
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
    fn the_run_is_that_of_the_tiles_shown() {
        let search = |everywhere, answer, results_shown| {
            Some(SearchView {
                text: "a".into(),
                everywhere,
                check: QueryCheck {
                    state: QueryState::Good,
                    mistakes: Vec::new(),
                },
                answer,
                results_shown,
            })
        };
        let mut state = GridState {
            place: Place::Inbox,
            name: None,
            path: Vec::new(),
            collection_kind: None,
            children_count: None,
            item_count: None,
            status: GridStatus::Ready,
            order: None,
            default_order: None,
            sortable: Vec::new(),
            own_order: false,
            trashed_order: false,
            may_have_changed: false,
            refreshing: false,
            tiles_version: 0,
            searchable: true,
            scoped_search: true,
            search: None,
            selection: None,
            unseen: false,
        };
        assert_eq!(run_of(&state, Run::Elsewhere), Run::Inbox);
        state.search = search(false, SearchAnswer::Results, true);
        assert_eq!(run_of(&state, Run::Elsewhere), Run::Inbox);
        // Widened, with the narrow results still shown: theirs until it answers.
        state.search = search(true, SearchAnswer::Reading, true);
        assert_eq!(run_of(&state, Run::Inbox), Run::Inbox);
        // A mistake keeps the last result for good.
        state.search = search(true, SearchAnswer::Unread, true);
        assert_eq!(run_of(&state, Run::Inbox), Run::Inbox);
        state.search = search(true, SearchAnswer::Results, true);
        assert_eq!(run_of(&state, Run::Inbox), Run::Elsewhere);
        state.search = search(false, SearchAnswer::Reading, true);
        assert_eq!(run_of(&state, Run::Elsewhere), Run::Elsewhere);
        // No results yet: the tiles are the place's.
        state.search = search(true, SearchAnswer::Reading, false);
        assert_eq!(run_of(&state, Run::Inbox), Run::Inbox);
        state.place = Place::Trash;
        state.search = None;
        assert_eq!(run_of(&state, Run::Inbox), Run::Trash);
        state.place = Place::All;
        assert_eq!(run_of(&state, Run::Inbox), Run::Elsewhere);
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
            restore: false,
            delete: false,
            ..StateActions::default()
        };
        let trash = StateActions {
            triage: false,
            trash: true,
            restore: false,
            delete: false,
            ..StateActions::default()
        };
        assert_eq!(run_offered(Run::Inbox, abilities(true)), both);
        assert_eq!(run_offered(Run::Elsewhere, abilities(true)), trash);
        // In the Trash, Restore alone.
        assert_eq!(
            run_offered(Run::Trash, abilities(true)),
            StateActions {
                restore: true,
                ..StateActions::default()
            }
        );
        for run in [Run::Inbox, Run::Trash, Run::Elsewhere] {
            assert_eq!(run_offered(run, abilities(false)), StateActions::default());
        }
    }

    fn command(serial: u64, change: Change) -> Command {
        Command {
            id: "a".into(),
            change,
            serial,
        }
    }

    fn after(steps: &[(u64, Change, Stage)]) -> Leaving {
        let mut leaving = Leaving::default();
        for &(serial, change, stage) in steps {
            leaving.stage(&command(serial, change), stage);
        }
        leaving
    }

    use Change::{Restore, ReturnToInbox, Trash, Triage};
    use Stage::{Begun, Done, Failed};

    #[test]
    fn a_tile_on_its_way_out_is_dimmed_until_its_tile_is_gone() {
        let mut leaving = after(&[(1, Triage, Begun)]);
        assert!(leaving.out(Run::Inbox, "a"));
        // Not answered: kept, shown or not.
        leaving.prune(|_| false);
        assert!(leaving.out(Run::Inbox, "a"));
        leaving.stage(&command(1, Triage), Done);
        leaving.prune(|id| id == "a");
        assert!(leaving.out(Run::Inbox, "a"));
        leaving.prune(|_| false);
        assert!(leaving.is_empty());
    }

    #[test]
    fn the_commands_on_their_way_are_those_not_answered() {
        for answer in [Done, Failed] {
            let mut leaving = Leaving::default();
            leaving.on_the_way(&command(1, Trash), Begun);
            leaving.on_the_way(&command(2, Triage), Begun);
            assert!(leaving.out(Run::Elsewhere, "a"));
            leaving.on_the_way(&command(1, Trash), answer);
            assert!(!leaving.out(Run::Elsewhere, "a"));
            assert!(leaving.out(Run::Inbox, "a"));
            leaving.on_the_way(&command(2, Triage), answer);
            assert!(leaving.is_empty());
        }
    }

    #[test]
    fn an_answer_before_the_first_read_is_kept_for_it() {
        let mut record = Leaving::default();
        record.on_the_way(&command(1, Trash), Begun);
        let page = Dimming::default();
        page.leaving.replace(record.clone());
        page.leaving.borrow_mut().stage(&command(1, Trash), Done);
        // Nothing read: the first read may be from before the change.
        page.prune(|| false, |_| false, 0, |_| false);
        assert!(page.dims("a"));
        page.prune(|| true, |id| id == "a", 0, |_| false);
        assert!(page.dims("a"));
        // Once it has shown an item, though it shows none now.
        page.prune(|| false, |_| false, 0, |_| false);
        assert!(!page.dims("a"));
    }

    #[test]
    fn a_failure_or_an_undo_brings_the_tile_back() {
        let out = |steps: &[_]| after(steps).out(Run::Elsewhere, "a");
        assert!(!out(&[(1, Trash, Begun), (1, Trash, Failed)]));
        // Undone before the answer, whose arrival then dims nothing.
        assert!(!out(&[
            (1, Trash, Begun),
            (2, Restore, Begun),
            (1, Trash, Done)
        ]));
        // A mark where the item stays dims nothing.
        assert!(!out(&[(1, Triage, Begun)]));
    }

    #[test]
    fn a_run_that_changes_before_the_answer_leaves_nothing_dimmed() {
        let mut leaving = after(&[(1, Triage, Begun)]);
        assert!(!leaving.out(Run::Elsewhere, "a"));
        leaving.stage(&command(1, Triage), Done);
        assert!(!leaving.out(Run::Elsewhere, "a"));
    }

    #[test]
    fn an_undo_that_failed_leaves_the_item_gone() {
        let steps = [(1, Trash, Begun), (1, Trash, Done), (2, Restore, Begun)];
        let mut leaving = after(&steps);
        assert!(!leaving.out(Run::Elsewhere, "a"));
        leaving.stage(&command(2, Restore), Failed);
        assert!(leaving.out(Run::Elsewhere, "a"));
        let mut leaving = after(&[(1, Triage, Begun), (2, ReturnToInbox, Begun)]);
        leaving.stage(&command(1, Triage), Done);
        leaving.stage(&command(2, ReturnToInbox), Failed);
        assert!(leaving.out(Run::Inbox, "a"));
        // Neither was carried out.
        let steps = [
            (1, Trash, Begun),
            (2, Restore, Begun),
            (1, Trash, Failed),
            (2, Restore, Failed),
        ];
        assert!(!after(&steps).out(Run::Elsewhere, "a"));
    }

    #[test]
    fn a_marked_item_trashed_and_restored_has_still_left_the_inbox() {
        let leaving = after(&[(1, Triage, Begun), (2, Trash, Begun), (3, Restore, Begun)]);
        assert!(leaving.out(Run::Inbox, "a"));
        assert!(!leaving.out(Run::Elsewhere, "a"));
    }

    #[test]
    fn a_late_answer_changes_nothing_for_a_newer_command() {
        let steps = [(1, Trash, Begun), (2, Restore, Begun), (3, Trash, Begun)];
        for answer in [Done, Failed] {
            let mut leaving = after(&steps);
            leaving.stage(&command(1, Trash), answer);
            assert!(leaving.out(Run::Elsewhere, "a"));
            // The newest is still unanswered.
            leaving.forget_answered();
            assert!(leaving.out(Run::Elsewhere, "a"));
        }
    }

    #[test]
    fn the_person_reading_again_forgets_the_answered_alone() {
        let mut leaving = after(&[(1, Trash, Begun), (1, Trash, Done)]);
        leaving.stage(
            &Command {
                id: "b".into(),
                change: Trash,
                serial: 2,
            },
            Begun,
        );
        leaving.forget_answered();
        assert!(!leaving.out(Run::Elsewhere, "a"));
        assert!(leaving.out(Run::Elsewhere, "b"));
    }

    #[test]
    fn a_restore_masks_nothing_and_lifts_what_a_move_to_the_trash_did() {
        let all = StateActions {
            triage: true,
            trash: true,
            restore: true,
            delete: false,
            ..StateActions::default()
        };
        let shown = Some("a");
        let mut acted = Acted::default();
        acted.stage(shown, &command(1, Restore), Begun);
        assert_eq!(acted.mask("a", all), all);
        acted.stage(shown, &command(2, Trash), Begun);
        assert_eq!(
            acted.mask("a", all),
            StateActions {
                restore: true,
                ..StateActions::default()
            }
        );
        acted.stage(shown, &command(3, Restore), Begun);
        assert_eq!(acted.mask("a", all), all);
    }

    #[test]
    fn an_item_acted_on_is_not_acted_on_again() {
        let both = StateActions {
            triage: true,
            trash: true,
            restore: false,
            delete: false,
            ..StateActions::default()
        };
        let only_trash = StateActions {
            triage: false,
            trash: true,
            restore: false,
            delete: false,
            ..StateActions::default()
        };
        let shown = Some("a");
        let mut acted = Acted::default();
        acted.stage(shown, &command(1, Trash), Begun);
        assert_eq!(acted.mask("a", both), StateActions::default());
        assert_eq!(acted.mask("b", both), both);
        acted.stage(shown, &command(1, Trash), Done);
        assert_eq!(acted.mask("a", both), StateActions::default());
        acted.stage(shown, &command(1, Trash), Failed);
        assert_eq!(acted.mask("a", both), both);
        // A mark that stays takes the check mark alone.
        acted.stage(shown, &command(2, Triage), Begun);
        assert_eq!(acted.mask("a", both), only_trash);
        acted.stage(shown, &command(3, ReturnToInbox), Begun);
        assert_eq!(acted.mask("a", both), both);
        // An earlier command's failure is not the newer one's.
        acted.stage(shown, &command(4, Trash), Begun);
        acted.stage(shown, &command(2, Triage), Failed);
        assert_eq!(acted.mask("a", both), StateActions::default());
        acted.clear();
        assert_eq!(acted.mask("a", both), both);
        // An item that is not shown.
        acted.stage(Some("b"), &command(5, Trash), Begun);
        assert_eq!(acted.mask("a", both), both);
    }

    #[test]
    fn a_restore_takes_down_the_toast_of_its_items_move() {
        let moved = ("a".to_owned(), Trash);
        assert!(overtakes(Restore, "a", Some(&moved)));
        assert!(!overtakes(Restore, "b", Some(&moved)));
        assert!(!overtakes(Trash, "a", Some(&moved)));
        assert!(!overtakes(Restore, "a", Some(&("a".to_owned(), Triage))));
        assert!(!overtakes(Restore, "a", None));
        // Nothing is left to undo of the move of an item deleted for good.
        assert!(overtakes(Change::DeleteForGood, "a", Some(&moved)));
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
    /// A selection naming the ids in `.0`, or everything but them.
    #[derive(Clone)]
    struct Names(Vec<&'static str>, bool);

    impl Holds for Names {
        fn holds_item(&self, id: &str) -> bool {
            self.0.contains(&id) != self.1
        }
    }

    fn sent(serial: u64, of: Names, change: Change) -> SentSelection<Names> {
        let everything = of.1;
        SentSelection {
            serial,
            of,
            change,
            from: Shows::of(Place::All, None),
            everything,
        }
    }

    /// The All grid, with no search.
    fn all() -> Shows {
        all_shown()
    }

    fn all_shown() -> Shows {
        Shows::of(Place::All, None)
    }

    #[test]
    fn everything_dims_only_where_the_same_place_and_search_are_shown() {
        let search = |text: &str, everywhere| Shows {
            place: Place::Inbox,
            search: Some((text.to_owned(), everywhere)),
        };
        let inbox = Shows::of(Place::Inbox, None);
        let [by_hand, everything] = selections();
        let taken = search("cat", false);
        let mut of_everything = sent(1, everything, Change::Trash);
        of_everything.from = taken.clone();
        let mut dimmed = Selections::default();
        dimmed.stage(&of_everything, Begun, 3);
        assert!(dimmed.out(Run::Inbox, &taken, "a"));
        for other in [inbox.clone(), search("dog", false), search("cat", true)] {
            assert!(!dimmed.out(Run::Inbox, &other, "a"), "{other:?}");
        }
        // Items picked by hand are dimmed wherever they show.
        let mut picked = sent(2, by_hand, Change::Trash);
        picked.from = taken;
        let mut dimmed = Selections::default();
        dimmed.stage(&picked, Begun, 3);
        assert!(dimmed.out(Run::Inbox, &inbox, "a"));
    }

    #[test]
    fn a_grid_shows_a_search_once_its_results_are_shown() {
        let view = |results_shown| SearchView {
            text: "cat".to_owned(),
            everywhere: true,
            check: QueryCheck {
                state: QueryState::Good,
                mistakes: Vec::new(),
            },
            answer: SearchAnswer::Results,
            results_shown,
        };
        assert_eq!(
            Shows::of(Place::Inbox, Some(&view(true))).search,
            Some(("cat".to_owned(), true))
        );
        // Until then the tiles are the place's.
        assert_eq!(Shows::of(Place::Inbox, Some(&view(false))).search, None);
    }

    /// By hand and everything less some: each dims `a` and not `b`.
    fn selections() -> [Names; 2] {
        [Names(vec!["a"], false), Names(vec!["b"], true)]
    }

    #[test]
    fn the_tiles_of_a_selection_dim_from_its_action_until_it_fails_or_is_undone() {
        for of in selections() {
            let move_out = sent(1, of, Change::Trash);
            let mut dimmed = Selections::default();
            assert!(!dimmed.out(Run::Elsewhere, &all(), "a"));
            dimmed.stage(&move_out, Begun, 3);
            assert!(dimmed.out(Run::Elsewhere, &all(), "a"));
            assert!(!dimmed.out(Run::Elsewhere, &all(), "b"));
            // A failure, an answer of nothing changed and an Undo are the same to it.
            dimmed.stage(&move_out, Failed, 3);
            assert!(dimmed.is_empty());
            // A change that keeps the item in the run dims nothing.
            let mut kept = Selections::default();
            kept.stage(&sent(2, move_out.of.clone(), Change::Triage), Begun, 3);
            assert!(!kept.out(Run::Elsewhere, &all(), "a"));
            assert!(kept.out(Run::Inbox, &all(), "a"));
            // A delete for good takes its items out of the Trash.
            let mut deleted = Selections::default();
            deleted.stage(&sent(3, move_out.of, Change::DeleteForGood), Begun, 3);
            assert!(deleted.out(Run::Trash, &all(), "a"));
        }
    }

    #[test]
    fn an_answered_selection_stays_dimmed_until_the_reload() {
        let [by_hand, everything] = selections();
        let mut dimmed = Selections::default();
        let action = sent(1, by_hand, Change::Trash);
        dimmed.stage(&action, Begun, 3);
        dimmed.prune(9, |_| false);
        assert!(!dimmed.is_empty(), "not answered");
        dimmed.stage(&action, Done, 3);
        dimmed.prune(3, |_| true);
        assert!(dimmed.out(Run::Elsewhere, &all(), "a"));
        // Picked by hand: once no tile shown is held by it.
        dimmed.prune(3, |_| false);
        assert!(dimmed.is_empty());

        // Everything holds items added later too: once the grid has read again.
        let action = sent(2, everything, Change::Trash);
        dimmed.stage(&action, Begun, 3);
        dimmed.stage(&action, Done, 3);
        dimmed.prune(3, |_| false);
        assert!(dimmed.out(Run::Elsewhere, &all(), "a"));
        // Nor in the grid of another place, which it does not name.
        assert!(!dimmed.out(Run::Elsewhere, &Shows::of(Place::Inbox, None), "a"));
        dimmed.prune(4, |_| true);
        assert!(dimmed.is_empty());
    }

    #[test]
    fn a_page_made_meanwhile_starts_with_the_selections_not_answered() {
        let [by_hand, everything] = selections();
        let (first, second) = (
            sent(1, by_hand, Change::Trash),
            sent(2, everything, Change::Trash),
        );
        let mut held = Selections::default();
        held.on_the_way(&first, Begun);
        held.on_the_way(&second, Begun);
        held.on_the_way(&first, Done);
        held.on_the_way(&second, Failed);
        assert!(held.is_empty());
        // And the person's own reload forgets the answered.
        held.stage(&first, Begun, 0);
        held.stage(&first, Done, 0);
        held.forget_answered();
        assert!(held.is_empty());
    }
}
