//! The commands that change one item's state, not yet answered (docs/design/core.md, "An
//! item's state"): shared by every view-model, sent one at a time for each item in the
//! order they were taken, whatever becomes of the futures that wait for them.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, Weak};

use hoard_api::{ErrorCode, ItemId, ItemStateChange};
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
    DeleteForGood,
}

impl Change {
    /// Sends the change's one request.
    async fn send(self, client: &ApiClient, item: ItemId) -> Result<(), ClientError> {
        let (inbox, trashed) = match self {
            Change::MoveToTrash => (None, Some(true)),
            Change::Restore => (None, Some(false)),
            Change::MarkTriaged => (Some(false), None),
            Change::ReturnToInbox => (Some(true), None),
            Change::DeleteForGood => return client.delete_item(item).await,
        };
        let change = ItemStateChange {
            inbox,
            trashed,
            ..ItemStateChange::default()
        };
        client.change_item(item, change).await.map(|_| ())
    }
}

/// A library and the device it is used as.
type Library = (String, i64);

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
}

/// What answers a command's future.
pub(crate) type Answer = oneshot::Receiver<Result<(), StateError>>;

/// A command taken and not yet answered.
struct Command {
    client: ApiClient,
    change: Change,
    answer: oneshot::Sender<Result<(), StateError>>,
}

/// The commands not yet answered, and who is told of the answers.
#[derive(Default)]
pub(crate) struct ItemStates {
    /// Each item's commands in the order taken. An item is here while its sender runs.
    queues: Mutex<HashMap<(Library, ItemId), VecDeque<Command>>>,
    observers: Mutex<Vec<Weak<dyn Observer>>>,
}

impl ItemStates {
    /// Tells `observer` of every command and answer from now on, for as long as it lives.
    pub(crate) fn observe(&self, observer: Weak<dyn Observer>) {
        let mut observers = self.observers.lock().expect("observers lock");
        observers.retain(|observer| observer.strong_count() > 0);
        observers.push(observer);
    }

    /// Takes a command: it has its place among the item's from now, and is sent whether
    /// or not the answer is waited for.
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
        let (answer, wait) = oneshot::channel();
        let key = (library, item);
        let mut start = false;
        self.queues
            .lock()
            .expect("states lock")
            .entry(key.clone())
            .or_insert_with(|| {
                start = true;
                VecDeque::new()
            })
            .push_back(Command {
                client,
                change,
                answer,
            });
        if start {
            core.spawn_detached(send(Sending {
                states: self.clone(),
                key,
                ended: false,
            }));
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

/// The queue of one item while its sender runs. When the sender ends by a panic, or with
/// the core, the queue goes with it: the observers are told and its futures answered
/// `Failed`, and a later command starts a new sender.
struct Sending {
    states: Arc<ItemStates>,
    key: (Library, ItemId),
    /// The sender took its queue out itself; one there now is another sender's.
    ended: bool,
}

impl Drop for Sending {
    fn drop(&mut self) {
        if self.ended {
            return;
        }
        // Not `expect`: a second panic while unwinding would end the app.
        let left = match self.states.queues.lock() {
            Ok(mut queues) => queues.remove(&self.key),
            Err(_) => None,
        };
        let (library, item) = &self.key;
        // An observer that panicked before may again, which must not leave this drop.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            for command in left.iter().flatten() {
                for observer in self.states.observers() {
                    observer.answered(library, *item, command.change, &Err(not_sent()));
                }
            }
        }));
        // With the lock released: this wakes the futures that wait.
        drop(left);
    }
}

/// Sends the commands of one item one at a time until none is left.
async fn send(mut sending: Sending) {
    let states = sending.states.clone();
    let key = sending.key.clone();
    let (library, item) = &key;
    loop {
        let (client, change) = {
            let mut queues = states.queues.lock().expect("states lock");
            match queues.get(&key).and_then(VecDeque::front) {
                Some(next) => (next.client.clone(), next.change),
                None => {
                    queues.remove(&key);
                    sending.ended = true;
                    return;
                }
            }
        };
        let result = change.send(&client, *item).await.map_err(StateError::from);
        for observer in states.observers() {
            observer.answered(library, *item, change, &result);
        }
        let done = states
            .queues
            .lock()
            .expect("states lock")
            .get_mut(&key)
            .and_then(VecDeque::pop_front);
        if let Some(done) = done {
            // Nobody may be waiting any more.
            let _ = done.answer.send(result);
        }
    }
}

/// The answer to a command; the wait ends unanswered only when the task that sends it
/// panicked or the core stopped.
pub(crate) async fn answer_of(wait: Answer) -> Result<(), StateError> {
    wait.await.unwrap_or_else(|_| Err(not_sent()))
}

fn not_sent() -> StateError {
    StateError::Failed {
        detail: "the task that sent it panicked, or the core stopped".into(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::sync::Semaphore;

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
        }
        .into()
    }

    #[test]
    fn a_failure_of_the_client_becomes_the_commands_error() {
        assert_eq!(refused(403, ErrorCode::Forbidden), StateError::NotAllowed);
        assert_eq!(refused(404, ErrorCode::NotFound), StateError::Gone);
        assert_eq!(refused(409, ErrorCode::NotTrashed), StateError::NotInTrash);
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

    /// Counts the commands taken and those answered.
    #[derive(Default)]
    struct Told {
        taken: AtomicUsize,
        answered: AtomicUsize,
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
