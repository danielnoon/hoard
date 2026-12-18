//! Waiting for the items rows committed to be ready (docs/design/core.md, `uploads()`;
//! decision 0057).
//!
//! One task per library with rows waiting. It holds a subscription to that library's
//! shared event stream, opened before it reads anything, and reads a row's item when the
//! row is handed to it, when an `items_changed` names the item, at a `reset`, when the
//! stream connects and at each of the stream's attempts to reconnect. It keeps no timer
//! of its own. It ends when no row of its library waits.

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use hoard_api::{ItemId, ServerEvent};
use tokio::sync::mpsc;

use super::{Inner, UploadFailure, UploadRowState};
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

    /// Settles a waiting row as its commit said, or `Added { item: None }` when its item
    /// was purged.
    fn ready(&self, id: u64, purged: bool) {
        self.change(|data| {
            let Some(row) = data.row_mut(id) else {
                return;
            };
            let Some((_, then)) = row.waiting_for.take() else {
                return;
            };
            let state = if purged {
                UploadRowState::Added { item: None }
            } else {
                then
            };
            data.settle(id, state);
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
        match input {
            Input::Row(Some(waiting)) => {
                let item = waiting.item;
                rows.push(waiting);
                read(&inner, &mut rows, |id| id == item).await;
            }
            // The model is gone.
            Input::Row(None) => return,
            Input::Update(Some(Update::Event(ServerEvent::ItemsChanged { items, .. }))) => {
                read(&inner, &mut rows, |id| items.contains(&id)).await;
            }
            Input::Update(Some(
                Update::Event(ServerEvent::Reset)
                | Update::Connection(Connection::Connected | Connection::Retrying { .. }),
            )) => read(&inner, &mut rows, |_| true).await,
            Input::Update(Some(Update::Connection(Connection::Ended { .. })) | None) => {
                // The server refused the stream, as it does a revoked device.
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
            Input::Update(Some(_)) => {}
        }
        while rows.is_empty() {
            match inner.leave(&key, &mut added) {
                Some(waiting) => {
                    let item = waiting.item;
                    rows.push(waiting);
                    read(&inner, &mut rows, |id| id == item).await;
                }
                None => return,
            }
        }
    }
}

/// Reads the item of each row `pick` names, one after another, and settles the rows
/// whose item is ready, purged or refused. A read that fails leaves its row waiting.
async fn read(inner: &Inner, rows: &mut Vec<Waiting>, pick: impl Fn(ItemId) -> bool) {
    let mut index = 0;
    while index < rows.len() {
        let waiting = &rows[index];
        if !pick(waiting.item) {
            index += 1;
            continue;
        }
        let settled = match waiting.client.item(waiting.item).await {
            Ok(item) if !item.processing => Some(false),
            // Purged (404) or refused (410): added, with nothing to show.
            Err(ClientError::Refused {
                status: 404 | 410, ..
            }) => Some(true),
            _ => None,
        };
        match settled {
            Some(purged) => inner.ready(rows.swap_remove(index).row, purged),
            None => index += 1,
        }
    }
}
