//! The commands that change items, not yet answered (docs/design/core.md, "An item's state"
//! and "A selection"): shared by every view-model and sent in the order they were taken,
//! whatever becomes of the futures that wait for them. One on an item's state waits for
//! those before it on that item's or over a selection, and one over a selection for all
//! before it. A viewer sends the edits of its items itself: each has a place here, which
//! waits for those over a selection alone, and which those over one wait for.

use std::any::Any;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};

use hoard_api::{ErrorCode, ItemId, ItemStateChange, ItemsChanged, Selection, SelectionChange};
use tokio::sync::oneshot;

use crate::api::{ApiClient, ClientError};
use crate::http::HttpError;
use crate::runtime::Core;

/// Why a command on an item's state, or on the Trash, was not done.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum StateError {
    /// The core has no library to ask, or keeps no token for the one it has.
    NoLibrary,
    /// A 403: the role may not triage, or may not delete for good.
    NotAllowed,
    /// A 404: the item is no more, or is not seen.
    Gone,
    /// `not_trashed`: `delete_for_good` of an item that is not in the Trash.
    NotInTrash,
    /// A selection of more IDs than a request can name. Nothing was sent.
    TooMany,
    /// `result_changed`: "everything" in a smart collection whose query is another now.
    ResultChanged,
    /// May pass: no connection, a time limit, a lost connection, a 5xx.
    NoAnswer { detail: String },
    /// Anything else.
    Failed { detail: String },
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StateError::NoLibrary => write!(f, "there is no library"),
            StateError::NotAllowed => write!(f, "not allowed"),
            StateError::Gone => write!(f, "the item is gone"),
            StateError::NotInTrash => write!(f, "the item is not in the Trash"),
            StateError::TooMany => write!(f, "too many items are selected one by one"),
            StateError::ResultChanged => write!(f, "the collection's query is another now"),
            StateError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            StateError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for StateError {}

impl From<ClientError> for StateError {
    fn from(error: ClientError) -> Self {
        let detail = error.to_string();
        match error {
            ClientError::Refused {
                code: ErrorCode::NotTrashed,
                ..
            } => StateError::NotInTrash,
            ClientError::Refused {
                code: ErrorCode::ResultChanged,
                ..
            } => StateError::ResultChanged,
            ClientError::Refused { status: 403, .. } => StateError::NotAllowed,
            ClientError::Refused { status: 404, .. } => StateError::Gone,
            ClientError::Refused { status, .. } if status >= 500 => StateError::NoAnswer { detail },
            ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            ) => StateError::NoAnswer { detail },
            _ => StateError::Failed { detail },
        }
    }
}

/// A change of one item's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    MoveToTrash,
    Restore,
    MarkTriaged,
    ReturnToInbox,
    MarkSensitive,
    MarkNotSensitive,
    DeleteForGood,
}

impl Change {
    /// Sends the change's one request.
    async fn send(self, client: &ApiClient, item: ItemId) -> Result<(), ClientError> {
        let mut change = ItemStateChange::default();
        match self {
            Change::MoveToTrash => change.trashed = Some(true),
            Change::Restore => change.trashed = Some(false),
            Change::MarkTriaged => change.inbox = Some(false),
            Change::ReturnToInbox => change.inbox = Some(true),
            Change::MarkSensitive => change.sensitive = Some(true),
            Change::MarkNotSensitive => change.sensitive = Some(false),
            Change::DeleteForGood => return client.delete_item(item).await,
        }
        client.change_item(item, change).await.map(|_| ())
    }
}

/// A change of the state of every item of a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StateChange {
    MoveToTrash,
    Restore,
    MarkTriaged,
    ReturnToInbox,
    MarkSensitive,
    MarkNotSensitive,
}

impl StateChange {
    pub(crate) fn opposite(self) -> StateChange {
        match self {
            StateChange::MoveToTrash => StateChange::Restore,
            StateChange::Restore => StateChange::MoveToTrash,
            StateChange::MarkTriaged => StateChange::ReturnToInbox,
            StateChange::ReturnToInbox => StateChange::MarkTriaged,
            StateChange::MarkSensitive => StateChange::MarkNotSensitive,
            StateChange::MarkNotSensitive => StateChange::MarkSensitive,
        }
    }

    /// The request that makes the change to every item of `of`.
    fn request(self, of: Selection) -> SelectionChange {
        let mut change = SelectionChange {
            of: Some(of),
            ..SelectionChange::default()
        };
        match self {
            StateChange::MoveToTrash => change.trashed = Some(true),
            StateChange::Restore => change.trashed = Some(false),
            StateChange::MarkTriaged => change.inbox = Some(false),
            StateChange::ReturnToInbox => change.inbox = Some(true),
            StateChange::MarkSensitive => change.sensitive = Some(true),
            StateChange::MarkNotSensitive => change.sensitive = Some(false),
        }
        change
    }
}

impl From<StateChange> for Change {
    fn from(change: StateChange) -> Change {
        match change {
            StateChange::MoveToTrash => Change::MoveToTrash,
            StateChange::Restore => Change::Restore,
            StateChange::MarkTriaged => Change::MarkTriaged,
            StateChange::ReturnToInbox => Change::ReturnToInbox,
            StateChange::MarkSensitive => Change::MarkSensitive,
            StateChange::MarkNotSensitive => Change::MarkNotSensitive,
        }
    }
}

/// What a change over a selection, or an edit or a filing of it, changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SelectionChanged {
    pub count: u64,
    /// `None` when they are more than a request can name; none where only the order of a
    /// collection changed.
    pub items: Option<HashSet<ItemId>>,
    /// The collections a filing, or the undo of one, named: their grids may hold none of
    /// the items yet.
    pub collections: Vec<i64>,
}

impl SelectionChanged {
    pub(crate) fn of(done: &ItemsChanged) -> SelectionChanged {
        SelectionChanged {
            count: done.count,
            items: (done.changed.as_ref()).map(|items| items.iter().copied().collect()),
            collections: Vec::new(),
        }
    }

    /// Whether only the order of a collection's items changed, and no item's data.
    pub(crate) fn is_of_order(&self) -> bool {
        self.count > 0 && self.items.as_ref().is_some_and(HashSet::is_empty)
    }

    /// Whether the library named the item among those it changed.
    pub(crate) fn names(&self, item: &ItemId) -> bool {
        self.items
            .as_ref()
            .is_some_and(|items| items.contains(item))
    }
}

/// A library and the device it is used as.
pub(crate) type Library = (String, i64);

/// A view-model that is told of each command and what became of it.
pub(crate) trait Observer: Send + Sync {
    /// The command `change` of `item` was taken. Called before it can be sent, on the
    /// thread that took it, with no lock of [`ItemStates`] held.
    fn taken(self: Arc<Self>, _library: &Library, _item: ItemId, _change: Change) {}

    /// The command `change` of `item` was answered. Called on a core thread with no lock
    /// of [`ItemStates`] held, before the command's own future is answered.
    fn answered(
        self: Arc<Self>,
        library: &Library,
        item: ItemId,
        change: Change,
        result: &Result<(), StateError>,
    );

    /// A change over a selection was answered. Called as `answered` is. The observers are
    /// told nothing of one that was not sent.
    fn selection_answered(
        self: Arc<Self>,
        library: &Library,
        change: Change,
        result: &Result<SelectionChanged, StateError>,
    );

    /// An edit over a selection, or the undo of one, was answered: `done` is what it
    /// changed, and `None` of one that failed, which the library may have made all the same.
    /// Called as `selection_answered` is, and with `None` of any command over a selection
    /// whose sending panicked.
    fn selection_edited(self: Arc<Self>, library: &Library, done: Option<&SelectionChanged>);

    /// An edit of one item, which a viewer sent, was answered. Called as `answered` is.
    fn item_edited(self: Arc<Self>, _library: &Library) {}
}

/// What answers a command's future.
pub(crate) type Answer<T = (), E = StateError> = oneshot::Receiver<Result<T, E>>;

/// What a command is of, which says what it waits for.
#[derive(Debug, Clone, Copy)]
enum Of {
    State(ItemId, Change),
    /// The edits of an item, which keep their own order among themselves.
    Edit,
    Selection,
}

/// The place of an item's edit among the library's commands, until it is dropped. The edit
/// is sent once its turn has come.
pub(crate) struct Place {
    turn: Option<oneshot::Receiver<()>>,
    _held: oneshot::Sender<()>,
}

impl Place {
    /// What waits for the turn. It answers false when the edit is not to be sent: a command
    /// it waited for panicked.
    pub(crate) fn turn(&mut self) -> impl Future<Output = bool> + Send + 'static {
        let turn = self.turn.take();
        async move {
            match turn {
                Some(turn) => turn.await.is_ok(),
                None => false,
            }
        }
    }
}

/// What sends a command, and tells the observers of its answer. It ends with the call that
/// answers the command's future.
type Work = Pin<Box<dyn Future<Output = Box<dyn FnOnce() + Send>> + Send>>;

/// A command taken and not yet answered.
struct Command {
    number: u64,
    of: Of,
    /// `None` once it is being sent.
    work: Option<Work>,
    /// Holds what answers the future, so that a command whose sending panicked is answered
    /// only once it is dropped.
    _answer: Arc<dyn Any + Send + Sync>,
}

#[derive(Default)]
struct Queues {
    /// Each library's commands, in the order taken.
    commands: HashMap<Library, VecDeque<Command>>,
    /// The number of the last command taken.
    last: u64,
}

impl Queues {
    /// The commands of `library` that wait for none before them and are not being sent yet,
    /// which are to be sent now.
    fn ready(&mut self, library: &Library) -> Vec<(u64, Work)> {
        let mut ready = Vec::new();
        let mut before = HashSet::new();
        let commands = self.commands.get_mut(library).into_iter().flatten();
        for (place, command) in commands.enumerate() {
            let waits = match command.of {
                Of::State(item, _) => !before.insert(item),
                Of::Edit => false,
                Of::Selection => place > 0,
            };
            if !waits && let Some(work) = command.work.take() {
                ready.push((command.number, work));
            }
            if matches!(command.of, Of::Selection) {
                break;
            }
        }
        ready
    }

    /// Takes out the command `number`, which was answered.
    fn leave(&mut self, library: &Library, number: u64) {
        if let Some(commands) = self.commands.get_mut(library) {
            commands.retain(|command| command.number != number);
            if commands.is_empty() {
                self.commands.remove(library);
            }
        }
    }

    /// Takes out the command `number` and those that waited for it, in their order.
    fn fail(&mut self, library: &Library, number: u64) -> Vec<Command> {
        let commands = self.commands.remove(library).unwrap_or_default();
        let (mut failed, mut left) = (Vec::new(), VecDeque::new());
        let (mut items, mut everything) = (HashSet::new(), false);
        for command in commands {
            let fails = command.number == number
                || everything
                || match command.of {
                    Of::State(item, _) => items.contains(&item),
                    Of::Edit => false,
                    Of::Selection => !failed.is_empty(),
                };
            if !fails {
                left.push_back(command);
                continue;
            }
            match command.of {
                Of::State(item, _) => drop(items.insert(item)),
                Of::Edit => {}
                Of::Selection => everything = true,
            }
            failed.push(command);
        }
        if !left.is_empty() {
            self.commands.insert(library.clone(), left);
        }
        failed
    }
}

/// The commands not yet answered, and who is told of the answers.
#[derive(Default)]
pub(crate) struct ItemStates {
    queues: Mutex<Queues>,
    observers: Mutex<Vec<Weak<dyn Observer>>>,
}

impl ItemStates {
    /// Tells `observer` of every command and answer from now on, for as long as it lives.
    pub(crate) fn observe(&self, observer: Weak<dyn Observer>) {
        let mut observers = self.observers.lock().expect("observers lock");
        observers.retain(|observer| observer.strong_count() > 0);
        observers.push(observer);
    }

    /// Takes a command on one item: it has its place among the library's from now, and is
    /// sent whether or not the answer is waited for.
    pub(crate) fn take(
        self: &Arc<Self>,
        core: &Core,
        client: ApiClient,
        library: Library,
        item: ItemId,
        change: Change,
    ) -> Answer {
        for observer in self.observers() {
            observer.taken(&library, item, change);
        }
        let (states, told) = (self.clone(), library.clone());
        self.queue(core, library, Of::State(item, change), async move {
            let result = change.send(&client, item).await.map_err(StateError::from);
            for observer in states.observers() {
                observer.answered(&told, item, change, &result);
            }
            result
        })
    }

    /// Takes a change over the selection that `of` gives once it is the command's turn, as
    /// [`ItemStates::take`] takes one of an item. Where `of` fails, nothing is sent.
    pub(crate) fn take_change(
        self: &Arc<Self>,
        core: &Core,
        client: ApiClient,
        library: Library,
        change: StateChange,
        of: impl Future<Output = Result<Selection, StateError>> + Send + 'static,
    ) -> Answer<SelectionChanged> {
        let (states, told) = (self.clone(), library.clone());
        self.take_over(core, library, async move {
            let request = change.request(of.await?);
            let answer = client.change_items(request).await;
            let result = (answer.map_err(StateError::from)).map(|done| SelectionChanged::of(&done));
            for observer in states.observers() {
                observer.selection_answered(&told, change.into(), &result);
            }
            result
        })
    }

    /// Takes a command over a selection, which `work` sends in its turn.
    pub(crate) fn take_over<T: Send + 'static, E: Send + 'static>(
        self: &Arc<Self>,
        core: &Core,
        library: Library,
        work: impl Future<Output = Result<T, E>> + Send + 'static,
    ) -> Answer<T, E> {
        self.queue(core, library, Of::Selection, work)
    }

    /// Takes the place of an edit of one item, which whoever takes it sends in its turn.
    pub(crate) fn take_place(self: &Arc<Self>, core: &Core, library: Library) -> Place {
        let (come, turn) = oneshot::channel();
        let (held, let_go) = oneshot::channel::<()>();
        // Nobody waits for its answer: it is over when the place is dropped.
        drop(self.queue(core, library, Of::Edit, async move {
            let _ = come.send(());
            let _ = let_go.await;
            Ok::<(), StateError>(())
        }));
        Place {
            turn: Some(turn),
            _held: held,
        }
    }

    /// Tells the observers that an edit over a selection was answered.
    pub(crate) fn selection_edited(&self, library: &Library, done: Option<&SelectionChanged>) {
        for observer in self.observers() {
            observer.selection_edited(library, done);
        }
    }

    /// Tells the observers that an edit of one item was answered.
    pub(crate) fn item_edited(&self, library: &Library) {
        for observer in self.observers() {
            observer.item_edited(library);
        }
    }

    fn queue<T: Send + 'static, E: Send + 'static>(
        self: &Arc<Self>,
        core: &Core,
        library: Library,
        of: Of,
        work: impl Future<Output = Result<T, E>> + Send + 'static,
    ) -> Answer<T, E> {
        let (answer, wait) = oneshot::channel();
        let answer = Arc::new(Mutex::new(Some(answer)));
        let held = answer.clone();
        let work = async move {
            let result = work.await;
            Box::new(move || {
                // Nobody may be waiting any more.
                if let Some(answer) = answer.lock().expect("answer lock").take() {
                    let _ = answer.send(result);
                }
            }) as Box<dyn FnOnce() + Send>
        };
        let ready = {
            let mut queues = self.queues.lock().expect("states lock");
            queues.last += 1;
            let command = Command {
                number: queues.last,
                of,
                work: Some(Box::pin(work)),
                _answer: held,
            };
            let commands = queues.commands.entry(library.clone()).or_default();
            commands.push_back(command);
            queues.ready(&library)
        };
        for (number, work) in ready {
            core.spawn_detached(send(self.clone(), library.clone(), number, work));
        }
        wait
    }

    /// The observers that still live.
    fn observers(&self) -> Vec<Arc<dyn Observer>> {
        let mut living = Vec::new();
        self.observers
            .lock()
            .expect("observers lock")
            .retain(|observer| match observer.upgrade() {
                Some(observer) => {
                    living.push(observer);
                    true
                }
                None => false,
            });
        living
    }
}

/// A command being sent. When its sending ends by a panic, or with the core, it leaves the
/// queue with those that waited for it: the observers are told and the futures answered
/// `Failed`, and a later command is sent as usual.
struct Sending {
    states: Arc<ItemStates>,
    library: Library,
    number: u64,
    answered: bool,
}

impl Drop for Sending {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        // Not `expect`: a second panic while unwinding would end the app.
        let failed = match self.states.queues.lock() {
            Ok(mut queues) => queues.fail(&self.library, self.number),
            Err(_) => Vec::new(),
        };
        // An observer that panicked before may again, which must not leave this drop.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            for command in &failed {
                for observer in self.states.observers() {
                    match command.of {
                        Of::State(item, change) => {
                            observer.answered(&self.library, item, change, &Err(not_sent()));
                        }
                        // It may have been made; those that waited for it were not sent.
                        Of::Selection if command.number == self.number => {
                            observer.selection_edited(&self.library, None);
                        }
                        Of::Selection | Of::Edit => {}
                    }
                }
            }
        }));
        // With the lock released: this wakes the futures that wait.
        drop(failed);
    }
}

/// Sends one command, then starts those that waited for it alone. Boxed, since it starts
/// itself.
fn send(
    states: Arc<ItemStates>,
    library: Library,
    number: u64,
    work: Work,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    let sending = Sending {
        states,
        library,
        number,
        answered: false,
    };
    Box::pin(run(sending, work))
}

async fn run(mut sending: Sending, work: Work) {
    let answer = work.await;
    let (states, library) = (&sending.states, &sending.library);
    let ready = {
        let mut queues = states.queues.lock().expect("states lock");
        queues.leave(library, sending.number);
        queues.ready(library)
    };
    for (number, work) in ready {
        tokio::spawn(send(states.clone(), library.clone(), number, work));
    }
    sending.answered = true;
    answer();
}

/// The answer to a command; the wait ends unanswered only when the task that sends it
/// panicked or the core stopped.
pub(crate) async fn answer_of<T, E: From<StateError>>(wait: Answer<T, E>) -> Result<T, E> {
    wait.await.unwrap_or_else(|_| Err(not_sent().into()))
}

pub(crate) fn not_sent() -> StateError {
    StateError::Failed {
        detail: "the task that sent it panicked, or the core stopped".into(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::sync::{Semaphore, mpsc};

    use super::*;
    use crate::http::testing::HANG;
    use crate::http::{
        HttpClient, HttpRequest, HttpResponse, HttpResponseHead, OpenResponse, StreamTimeouts,
    };

    fn refused(status: u16, code: ErrorCode) -> StateError {
        ClientError::Refused {
            status,
            code,
            message: "no".into(),
            mistakes: Vec::new(),
            collection: None,
            tag: None,
        }
        .into()
    }

    #[test]
    fn a_failure_of_the_client_becomes_the_commands_error() {
        assert_eq!(refused(403, ErrorCode::Forbidden), StateError::NotAllowed);
        assert_eq!(refused(404, ErrorCode::NotFound), StateError::Gone);
        assert_eq!(refused(409, ErrorCode::NotTrashed), StateError::NotInTrash);
        assert_eq!(
            refused(409, ErrorCode::ResultChanged),
            StateError::ResultChanged
        );
        for passing in [
            refused(500, ErrorCode::Internal),
            refused(502, ErrorCode::Unknown),
            ClientError::Http(HttpError::Connect { detail: "x".into() }).into(),
            ClientError::Http(HttpError::Timeout { detail: "x".into() }).into(),
            ClientError::Http(HttpError::ConnectionLost { detail: "x".into() }).into(),
        ] {
            assert!(
                matches!(passing, StateError::NoAnswer { .. }),
                "{passing:?}"
            );
        }
        for failed in [
            refused(400, ErrorCode::InvalidRequest),
            refused(401, ErrorCode::Unauthenticated),
            refused(409, ErrorCode::Unknown),
            ClientError::Protocol { detail: "x".into() }.into(),
            ClientError::NotPaired.into(),
        ] {
            assert!(matches!(failed, StateError::Failed { .. }), "{failed:?}");
        }
    }

    /// A library whose requests the test sees as they come, and answers one by one.
    struct Asked(mpsc::UnboundedSender<Request>);

    struct Request {
        /// The item it is on, or `None` for a change over a selection.
        item: Option<ItemId>,
        answer: oneshot::Sender<HttpResponse>,
    }

    #[async_trait::async_trait]
    impl HttpClient for Asked {
        async fn send(&self, request: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
            let (answer, wait) = oneshot::channel();
            let item = request.url.rsplit('/').next().unwrap().parse().ok();
            let _ = self.0.send(Request { item, answer });
            // A test that drops the request makes this panic.
            Ok(wait.await.expect("the test answers"))
        }

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            std::future::pending().await
        }
    }

    /// The commands of a library, taken over [`Asked`].
    struct Queue {
        core: Core,
        states: Arc<ItemStates>,
        http: Arc<Asked>,
        asked: mpsc::UnboundedReceiver<Request>,
    }

    fn id(n: u8) -> ItemId {
        ItemId::new_v7(1, [n; 10])
    }

    impl Queue {
        fn new() -> Queue {
            let (http, asked) = mpsc::unbounded_channel();
            Queue {
                core: Core::new().unwrap(),
                states: Arc::default(),
                http: Arc::new(Asked(http)),
                asked,
            }
        }

        fn item(&self, n: u8) -> Answer {
            let client = ApiClient::local(self.http.clone());
            let library = ("lib".to_owned(), 1);
            (self.states).take(&self.core, client, library, id(n), Change::MarkTriaged)
        }

        fn selection(&self, library: &str) -> Answer<SelectionChanged> {
            self.states.take_change(
                &self.core,
                ApiClient::local(self.http.clone()),
                (library.to_owned(), 1),
                StateChange::MarkTriaged,
                std::future::ready(Ok(Selection::Items(vec![id(1)]))),
            )
        }

        /// The place of an edit of an item.
        fn edit(&self) -> Place {
            (self.states).take_place(&self.core, ("lib".to_owned(), 1))
        }

        /// The next request, which must be on `item`.
        async fn next(&mut self, item: Option<u8>) -> Request {
            let next = tokio::time::timeout(HANG, self.asked.recv()).await;
            let request = next.expect("a request comes").expect("the library lives");
            assert_eq!(request.item, item.map(id));
            request
        }

        /// How many of the commands not answered are being sent, in their order.
        fn being_sent(&self) -> Vec<bool> {
            let queues = self.states.queues.lock().unwrap();
            let commands = queues.commands.get(&("lib".to_owned(), 1));
            let commands = commands.into_iter().flatten();
            commands.map(|command| command.work.is_none()).collect()
        }
    }

    impl Request {
        fn answered(self) {
            let (status, body) = match self.item {
                Some(_) => (204, Vec::new()),
                None => (200, br#"{"count":2,"changed":null}"#.to_vec()),
            };
            let headers = Vec::new();
            let head = HttpResponseHead { status, headers };
            let _ = self.answer.send(HttpResponse { head, body });
        }
    }

    async fn done<T>(answer: Answer<T>) -> Result<T, StateError> {
        let answer = tokio::time::timeout(HANG, answer_of(answer)).await;
        answer.expect("the command is answered")
    }

    #[tokio::test]
    async fn a_command_over_a_selection_waits_for_those_before_it_and_those_after_for_it() {
        let mut queue = Queue::new();
        let first = queue.item(1);
        // On another item, which waits for nothing; and again on the first.
        let (other, again) = (queue.item(2), queue.item(1));
        // Nobody waits for this one, which is sent all the same.
        drop(queue.selection("lib"));
        let after = queue.item(3);
        assert_eq!(queue.being_sent(), [true, true, false, false, false]);
        // Another library's are its own.
        let elsewhere = queue.selection("other");

        let mut requests = HashMap::new();
        for _ in 0..3 {
            let next = tokio::time::timeout(HANG, queue.asked.recv()).await;
            let request = next.expect("a request comes").unwrap();
            requests.insert(request.item, request);
        }
        requests.remove(&None).expect("elsewhere's").answered();
        assert_eq!(done(elsewhere).await.unwrap().count, 2);

        requests.remove(&Some(id(1))).expect("the first").answered();
        assert_eq!(done(first).await, Ok(()));
        let request = queue.next(Some(1)).await;
        assert_eq!(queue.being_sent(), [true, true, false, false]);
        requests.remove(&Some(id(2))).expect("the other").answered();
        assert_eq!(done(other).await, Ok(()));
        assert_eq!(queue.being_sent(), [true, false, false]);
        request.answered();
        assert_eq!(done(again).await, Ok(()));

        let request = queue.next(None).await;
        assert_eq!(queue.being_sent(), [true, false]);
        request.answered();
        queue.next(Some(3)).await.answered();
        assert_eq!(done(after).await, Ok(()));
        assert!(queue.states.queues.lock().unwrap().commands.is_empty());
    }

    #[tokio::test]
    async fn a_panic_fails_what_waited_for_it_and_nothing_else() {
        let mut queue = Queue::new();
        let (first, other) = (queue.item(1), queue.item(2));
        let (again, over, last) = (queue.item(1), queue.selection("lib"), queue.item(3));
        let mut requests = HashMap::new();
        for _ in 0..2 {
            let next = tokio::time::timeout(HANG, queue.asked.recv()).await;
            let request = next.expect("a request comes").unwrap();
            requests.insert(request.item, request);
        }
        // The first's send panics. The one on the other item goes on.
        drop(requests.remove(&Some(id(1))));
        for answer in [done(first).await, done(again).await, done(last).await] {
            assert_eq!(answer, Err(not_sent()));
        }
        assert_eq!(done(over).await, Err(not_sent()));
        assert_eq!(queue.being_sent(), [true]);
        // A later one over a selection waits for the other still.
        let (later, item) = (queue.selection("lib"), queue.item(1));
        assert_eq!(queue.being_sent(), [true, false, false]);
        requests.remove(&Some(id(2))).expect("the other").answered();
        assert_eq!(done(other).await, Ok(()));
        // One over a selection fails those after it as well.
        drop(queue.next(None).await);
        assert_eq!(done(later).await, Err(not_sent()));
        assert_eq!(done(item).await, Err(not_sent()));
        let item = queue.item(1);
        queue.next(Some(1)).await.answered();
        assert_eq!(done(item).await, Ok(()));
    }

    /// Whether the edit's turn has come, once it is known.
    async fn turn(place: &mut Place) -> bool {
        let turn = tokio::time::timeout(HANG, place.turn()).await;
        turn.expect("its turn comes, or never will")
    }

    #[tokio::test]
    async fn an_edit_waits_for_those_over_a_selection_alone_and_they_for_it() {
        let mut queue = Queue::new();
        let state = queue.item(1);
        let (mut first, mut second) = (queue.edit(), queue.edit());
        // Neither waits for the other, nor for a change of an item's state, nor that for them.
        let other = queue.item(2);
        assert!(turn(&mut first).await && turn(&mut second).await);
        let over = queue.selection("lib");
        let (mut after, later) = (queue.edit(), queue.item(3));
        for _ in 0..2 {
            let next = tokio::time::timeout(HANG, queue.asked.recv()).await;
            next.expect("a request comes").unwrap().answered();
        }
        assert_eq!((done(state).await, done(other).await), (Ok(()), Ok(())));
        assert_eq!(queue.being_sent(), [true, true, false, false, false]);
        drop(second);
        drop(first);
        let request = queue.next(None).await;
        assert_eq!(queue.being_sent(), [true, false, false]);
        request.answered();
        assert_eq!(done(over).await.unwrap().count, 2);
        assert!(turn(&mut after).await);
        queue.next(Some(3)).await.answered();
        assert_eq!(done(later).await, Ok(()));
    }

    #[tokio::test]
    async fn an_edit_that_waited_for_a_panic_is_not_sent_and_leaves_no_place() {
        let mut queue = Queue::new();
        let over = queue.selection("lib");
        let mut after = queue.edit();
        drop(queue.next(None).await);
        assert_eq!(done(over).await, Err(not_sent()));
        assert!(!turn(&mut after).await);
        assert!(queue.being_sent().is_empty());
        drop(after);
        let next = queue.selection("lib");
        queue.next(None).await.answered();
        assert_eq!(done(next).await.unwrap().count, 2);
    }

    #[tokio::test]
    async fn an_edit_over_a_selection_that_panics_is_told_of_and_one_that_waited_is_not() {
        let queue = Queue::new();
        let told = Arc::new(Told::default());
        let observer: Weak<Told> = Arc::downgrade(&told);
        queue.states.observe(observer);
        let edit = |work: oneshot::Receiver<()>| -> Answer {
            (queue.states).take_over(&queue.core, ("lib".to_owned(), 1), async move {
                work.await.expect("it is let go");
                Ok(())
            })
        };
        let (go, wait) = oneshot::channel();
        let (_later, held) = oneshot::channel();
        let (first, second) = (edit(wait), edit(held));
        drop(go);
        assert_eq!(done(first).await, Err(not_sent()));
        assert_eq!(done(second).await, Err(not_sent()));
        assert_eq!(told.edited.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_selection_that_cannot_be_named_sends_nothing_and_lets_the_next_go() {
        let mut queue = Queue::new();
        let unnamed = queue.states.take_change(
            &queue.core,
            ApiClient::local(queue.http.clone()),
            ("lib".to_owned(), 1),
            StateChange::Restore,
            std::future::ready(Err(StateError::TooMany)),
        );
        let next = queue.item(1);
        assert_eq!(done(unnamed).await, Err(StateError::TooMany));
        queue.next(Some(1)).await.answered();
        assert_eq!(done(next).await, Ok(()));
    }

    /// A library that answers each request with a 204 once `go` lets it through, but for
    /// the first, at which it panics.
    struct PanicsOnce {
        go: Semaphore,
        sent: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl HttpClient for PanicsOnce {
        async fn send(&self, _: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
            self.go.acquire().await.unwrap().forget();
            assert!(self.sent.fetch_add(1, Ordering::SeqCst) > 0, "the first");
            Ok(HttpResponse {
                head: HttpResponseHead {
                    status: 204,
                    headers: Vec::new(),
                },
                body: Vec::new(),
            })
        }

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            std::future::pending().await
        }
    }

    /// Counts the commands taken, those answered and the edits over a selection.
    #[derive(Default)]
    struct Told {
        taken: AtomicUsize,
        answered: AtomicUsize,
        edited: AtomicUsize,
    }

    impl Observer for Told {
        fn taken(self: Arc<Self>, _: &Library, _: ItemId, _: Change) {
            self.taken.fetch_add(1, Ordering::SeqCst);
        }

        fn answered(
            self: Arc<Self>,
            _: &Library,
            _: ItemId,
            _: Change,
            _: &Result<(), StateError>,
        ) {
            self.answered.fetch_add(1, Ordering::SeqCst);
        }

        fn selection_answered(
            self: Arc<Self>,
            _: &Library,
            _: Change,
            _: &Result<SelectionChanged, StateError>,
        ) {
        }

        fn selection_edited(self: Arc<Self>, _: &Library, done: Option<&SelectionChanged>) {
            assert_eq!(done, None, "nothing is known of it");
            self.edited.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn a_panic_in_a_send_fails_the_items_commands_and_a_later_one_is_sent() {
        let http = Arc::new(PanicsOnce {
            go: Semaphore::new(0),
            sent: AtomicUsize::new(0),
        });
        let core = Core::new().unwrap();
        let states = Arc::new(ItemStates::default());
        let item = ItemId::new_v7(1, [7; 10]);
        let told = Arc::new(Told::default());
        let observer: Weak<Told> = Arc::downgrade(&told);
        states.observe(observer);
        let take = || {
            let client = ApiClient::local(http.clone());
            let library = ("lib".to_owned(), 1);
            let answer = states.take(&core, client, library, item, Change::DeleteForGood);
            tokio::time::timeout(HANG, answer_of(answer))
        };
        // The second waits for its turn when the first panics.
        let (first, second) = (take(), take());
        assert_eq!(told.taken.load(Ordering::SeqCst), 2);
        http.go.add_permits(1);
        for answer in [first.await, second.await] {
            let answer = answer.expect("the command is answered");
            assert!(
                matches!(answer, Err(StateError::Failed { .. })),
                "{answer:?}"
            );
        }
        // Whoever counts the commands out is told of each.
        assert_eq!(told.answered.load(Ordering::SeqCst), 2);
        let later = take();
        http.go.add_permits(1);
        assert_eq!(later.await.expect("the command is answered"), Ok(()));
    }
}
