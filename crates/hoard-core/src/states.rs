//! The commands that change one item's state, not yet answered (docs/design/core.md, "An
//! item's state"): shared by every view-model, sent one at a time for each item in the
//! order they were taken, whatever becomes of the futures that wait for them.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

use hoard_api::{ErrorCode, ItemId, ItemStateChange};
use tokio::sync::oneshot;

use crate::api::{ApiClient, ClientError};
use crate::http::HttpError;
use crate::runtime::Core;

/// Why a command on an item's state, or on the Trash, was not done.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum StateError {
    /// The core has no library to ask.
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
            ClientError::Http(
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

/// A view-model that is told what became of each command.
pub(crate) trait Observer: Send + Sync {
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
    /// Tells `observer` of every answer from now on, for as long as it lives.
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
            core.spawn_detached(self.clone().send(key));
        }
        wait
    }

    /// Sends the commands of one item one at a time until none is left.
    async fn send(self: Arc<Self>, key: (Library, ItemId)) {
        let (library, item) = &key;
        loop {
            let (client, change) = {
                let mut queues = self.queues.lock().expect("states lock");
                match queues.get(&key).and_then(VecDeque::front) {
                    Some(next) => (next.client.clone(), next.change),
                    None => {
                        queues.remove(&key);
                        return;
                    }
                }
            };
            let result = change.send(&client, *item).await.map_err(StateError::from);
            for observer in self.observers() {
                observer.answered(library, *item, change, &result);
            }
            let done = self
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

/// The answer to a command; the wait ends unanswered only when the core stopped.
pub(crate) async fn answer_of(wait: Answer) -> Result<(), StateError> {
    wait.await.unwrap_or_else(|_| {
        Err(StateError::Failed {
            detail: "the core stopped".into(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
