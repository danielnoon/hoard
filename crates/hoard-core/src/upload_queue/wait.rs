//! Waiting for the items rows committed to be ready (docs/design/core.md, `uploads()`;
//! decision 0057).
//!
//! One task per library with rows waiting. It holds a subscription to that library's
//! shared event stream, opened before it reads anything, and reads a row's item when the
//! row is handed to it, when an `items_changed` or an `item_refused` names the item, at a
//! `reset`, when the stream connects and at each of the stream's attempts to reconnect.
//! The read decides how the row ends: ready, purged, or refused with the 410's reason.
//! A read that fails is owed, and made again at the next update of any kind. A
//! `converting` event sets the progress of the rows waiting on its item, with no read,
//! and a row handed over while its item converts takes the progress shown. It keeps no
//! timer of its own. It ends when no row of its library waits.

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use hoard_api::{ErrorCode, ItemId, ServerEvent};
use tokio::sync::mpsc;

use super::{Conversion, Inner, UploadFailure, UploadRowState};
use crate::api::{ApiClient, ClientError};
use crate::events::shared::Key;
use crate::events::{Connection, EventStream, Subscription, Update};
use crate::runtime::Task;

/// A committed row waiting for its item.
pub(super) struct Waiting {
    pub row: u64,
    pub item: ItemId,
    /// The row's own client, which reads the item.
    pub client: ApiClient,
    /// Its last read failed: it is read again at the next update of any kind.
    pub owed: bool,
}

/// The task waiting on one library's rows, and the way to hand it more.
pub(super) struct Waiter {
    rows: mpsc::UnboundedSender<Waiting>,
    _task: Task,
}

/// The waiter of each library with rows waiting, until the model is dropped.
#[derive(Default)]
pub(super) struct Waiters {
    by_library: HashMap<Key, Waiter>,
    /// The model was dropped: no waiter starts.
    closed: bool,
}

impl Waiters {
    /// Stops every waiter and starts no more; answers them, to drop outside the lock.
    pub(super) fn close(&mut self) -> HashMap<Key, Waiter> {
        self.closed = true;
        std::mem::take(&mut self.by_library)
    }
}

impl Inner {
    /// Hands a committed row to the waiter of the library `key`, starting one, and its
    /// subscription, if none runs.
    pub(super) fn wait_for(self: &Arc<Self>, key: Key, waiting: Waiting) {
        let mut waiters = self.waiters.lock().expect("waiters lock");
        if waiters.closed {
            return;
        }
        // A waiter leaves the map, under this lock, before it stops taking rows.
        if let Some(waiter) = waiters.by_library.get(&key) {
            let _ = waiter.rows.send(waiting);
            return;
        }
        let (stream, updates) =
            self.shared
                .streams
                .subscribe(&self.core, key.clone(), waiting.client.clone());
        let (rows, added) = mpsc::unbounded_channel();
        let _ = rows.send(waiting);
        let task = self
            .core
            .spawn(wait(self.clone(), key.clone(), stream, updates, added));
        waiters.by_library.insert(key, Waiter { rows, _task: task });
    }

    /// Settles a waiting row as its read said: as its commit said once its item is
    /// ready, `Added { item: None }` when the item was purged, or failed when it was
    /// refused.
    fn settle_waiting(&self, id: u64, settled: Settled) {
        self.change(|data| {
            let Some(row) = data.row_mut(id) else {
                return;
            };
            let Some((_, then)) = row.waiting_for.take() else {
                return;
            };
            let state = match settled {
                Settled::Ready => then,
                Settled::Purged => UploadRowState::Added { item: None },
                Settled::Refused(reason) => UploadRowState::Failed {
                    reason,
                    can_retry: false,
                },
            };
            data.settle(id, state);
        });
    }

    /// Sets how far the conversion of the item of the rows `ids` has come, on those still
    /// processing.
    fn converting(&self, ids: &[u64], conversion: Conversion) {
        self.change(|data| {
            for &id in ids {
                if let Some(row) = data.row_mut(id)
                    && matches!(row.state, UploadRowState::Processing { .. })
                {
                    row.state = UploadRowState::Processing {
                        conversion: Some(conversion),
                    };
                }
            }
        });
    }

    /// Gives the row `id`, just handed over, the conversion one of the rows `others`,
    /// waiting on the same item, already shows.
    fn join_conversion(&self, id: u64, others: &[u64]) {
        self.change(|data| {
            let shown = data.rows.iter().find_map(|row| match row.state {
                UploadRowState::Processing {
                    conversion: Some(conversion),
                } if others.contains(&row.id) => Some(conversion),
                _ => None,
            });
            if let Some(conversion) = shown
                && let Some(row) = data.row_mut(id)
                && matches!(row.state, UploadRowState::Processing { conversion: None })
            {
                row.state = UploadRowState::Processing {
                    conversion: Some(conversion),
                };
            }
        });
    }

    /// Takes the waiter of `key` out of the map, unless a row was handed to it meanwhile,
    /// which it answers.
    fn leave(&self, key: &Key, added: &mut mpsc::UnboundedReceiver<Waiting>) -> Option<Waiting> {
        let mut waiters = self.waiters.lock().expect("waiters lock");
        if let Ok(waiting) = added.try_recv() {
            return Some(waiting);
        }
        // Dropping the waiter's handle aborts this task, which is about to end anyway.
        let _gone = waiters.by_library.remove(key);
        drop(waiters);
        None
    }
}

/// What woke the waiter.
enum Input {
    Row(Option<Waiting>),
    Update(Option<Update>),
}

/// The rows an input asks to read, besides those owed a read.
enum Pick {
    Nothing,
    Item(ItemId),
    Items(Vec<ItemId>),
    All,
}

impl Pick {
    fn names(&self, item: ItemId) -> bool {
        match self {
            Pick::Nothing => false,
            Pick::Item(one) => *one == item,
            Pick::Items(items) => items.contains(&item),
            Pick::All => true,
        }
    }
}

/// Waits on the rows of one library until none is left.
async fn wait(
    inner: Arc<Inner>,
    key: Key,
    stream: Arc<EventStream>,
    mut updates: Subscription,
    mut added: mpsc::UnboundedReceiver<Waiting>,
) {
    // Held for as long as any row waits.
    let _stream = stream;
    let mut rows: Vec<Waiting> = Vec::new();
    loop {
        // Without tokio's select, which the Android build does not have. Both reads are
        // safe to drop part-way.
        let input = {
            let mut next = pin!(updates.next());
            std::future::poll_fn(|cx| {
                if let Poll::Ready(row) = added.poll_recv(cx) {
                    return Poll::Ready(Input::Row(row));
                }
                next.as_mut().poll(cx).map(Input::Update)
            })
            .await
        };
        let pick = match input {
            Input::Row(Some(waiting)) => {
                let item = waiting.item;
                let others: Vec<u64> = rows
                    .iter()
                    .filter(|other| other.item == item)
                    .map(|other| other.row)
                    .collect();
                if !others.is_empty() {
                    inner.join_conversion(waiting.row, &others);
                }
                rows.push(waiting);
                Pick::Item(item)
            }
            // The model is gone.
            Input::Row(None) => return,
            Input::Update(Some(Update::Event(ServerEvent::ItemsChanged { items, .. }))) => {
                Pick::Items(items)
            }
            // The read, not the event's reason, decides: a notice missed while the stream
            // was down is learned the same way, from the 410.
            Input::Update(Some(Update::Event(ServerEvent::ItemRefused { item, .. }))) => {
                Pick::Item(item)
            }
            Input::Update(Some(Update::Event(ServerEvent::Converting {
                item,
                done,
                total,
                ..
            }))) => {
                let ids: Vec<u64> = rows
                    .iter()
                    .filter(|waiting| waiting.item == item)
                    .map(|waiting| waiting.row)
                    .collect();
                if !ids.is_empty() {
                    inner.converting(
                        &ids,
                        Conversion {
                            done_ms: done,
                            total_ms: total,
                        },
                    );
                }
                Pick::Nothing
            }
            Input::Update(Some(
                Update::Event(ServerEvent::Reset)
                | Update::Connection(Connection::Connected | Connection::Retrying { .. }),
            )) => Pick::All,
            Input::Update(Some(Update::Connection(Connection::Ended { .. })) | None) => {
                // The server no longer knows this device. Through any other refusal the rows
                // wait on: it is `Retrying`.
                let mut ended: Vec<Waiting> = std::mem::take(&mut rows);
                while let Some(waiting) = inner.leave(&key, &mut added) {
                    ended.push(waiting);
                }
                for waiting in ended {
                    inner.change(|data| {
                        if let Some(row) = data.row_mut(waiting.row) {
                            row.waiting_for = None;
                        }
                        data.settle(
                            waiting.row,
                            UploadRowState::Failed {
                                reason: UploadFailure::DeviceRevoked,
                                can_retry: false,
                            },
                        )
                    });
                }
                return;
            }
            // Any other update still makes the reads owed. Through `Unpaired` the rows wait
            // on: the stream is tried again when the network changes.
            Input::Update(Some(_)) => Pick::Nothing,
        };
        read(&inner, &mut rows, &pick).await;
        while rows.is_empty() {
            match inner.leave(&key, &mut added) {
                Some(waiting) => {
                    let item = waiting.item;
                    rows.push(waiting);
                    read(&inner, &mut rows, &Pick::Item(item)).await;
                }
                None => return,
            }
        }
    }
}

/// Reads the item of each row `pick` names, and of each row owed a read, one after
/// another, and settles the rows whose item is ready, purged or refused. A read that
/// fails leaves its row waiting, owed a read.
async fn read(inner: &Inner, rows: &mut Vec<Waiting>, pick: &Pick) {
    let mut index = 0;
    while index < rows.len() {
        let waiting = &mut rows[index];
        if !pick.names(waiting.item) && !waiting.owed {
            index += 1;
            continue;
        }
        let answer = waiting.client.item(waiting.item).await;
        let failed = answer.is_err();
        match settled(answer.map(|item| item.processing)) {
            Some(settled) => inner.settle_waiting(rows.swap_remove(index).row, settled),
            None => {
                rows[index].owed = failed;
                index += 1;
            }
        }
    }
}

/// How a read ended a waiting row.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Settled {
    /// The item is ready.
    Ready,
    /// The item was purged while processing (404): added, with nothing to show.
    Purged,
    /// The item was refused (410), for this reason; it cannot be retried.
    Refused(UploadFailure),
}

/// How a read of a waiting row's item, answering whether the item is processing, ends the
/// row; `None` leaves it waiting.
fn settled(read: Result<bool, ClientError>) -> Option<Settled> {
    match read {
        Ok(false) => Some(Settled::Ready),
        Ok(true) => None,
        Err(ClientError::Refused { status: 404, .. }) => Some(Settled::Purged),
        Err(error @ ClientError::Refused { status: 410, .. }) => {
            Some(Settled::Refused(match &error {
                ClientError::Refused {
                    code: ErrorCode::NotMedia,
                    ..
                } => UploadFailure::NotMedia,
                ClientError::Refused {
                    code: ErrorCode::NotConvertible,
                    ..
                } => UploadFailure::NotConvertible,
                ClientError::Refused { message, .. } if !message.is_empty() => {
                    UploadFailure::Refused {
                        status: 410,
                        detail: message.clone(),
                    }
                }
                _ => UploadFailure::Refused {
                    status: 410,
                    detail: error.to_string(),
                },
            }))
        }
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpError;

    fn refused(status: u16, code: ErrorCode) -> Result<bool, ClientError> {
        Err(ClientError::Refused {
            status,
            code,
            message: "gone for good".into(),
            mistakes: Vec::new(),
            collection: None,
            tag: None,
        })
    }

    #[test]
    fn a_read_settles_a_row_ready_purged_or_refused_with_its_reason() {
        assert_eq!(settled(Ok(false)), Some(Settled::Ready));
        assert_eq!(settled(Ok(true)), None);
        assert_eq!(
            settled(refused(404, ErrorCode::NotFound)),
            Some(Settled::Purged)
        );
        assert_eq!(
            settled(refused(410, ErrorCode::NotMedia)),
            Some(Settled::Refused(UploadFailure::NotMedia))
        );
        assert_eq!(
            settled(refused(410, ErrorCode::NotConvertible)),
            Some(Settled::Refused(UploadFailure::NotConvertible))
        );
        // A code this build does not know is a refusal with the server's words.
        assert_eq!(
            settled(refused(410, ErrorCode::Unknown)),
            Some(Settled::Refused(UploadFailure::Refused {
                status: 410,
                detail: "gone for good".into()
            }))
        );
        // A body that is not the server's error: the refusal in words.
        let bare = ClientError::Refused {
            status: 410,
            code: ErrorCode::Unknown,
            message: String::new(),
            mistakes: Vec::new(),
            collection: None,
            tag: None,
        };
        assert_eq!(
            settled(Err(bare.clone())),
            Some(Settled::Refused(UploadFailure::Refused {
                status: 410,
                detail: bare.to_string()
            }))
        );
    }

    #[test]
    fn a_read_that_fails_otherwise_leaves_the_row_waiting() {
        assert_eq!(settled(refused(500, ErrorCode::Unknown)), None);
        assert_eq!(settled(refused(401, ErrorCode::Unknown)), None);
        assert_eq!(
            settled(Err(ClientError::Http(HttpError::Timeout {
                detail: "slow".into()
            }))),
            None
        );
    }
}
