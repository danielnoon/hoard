//! The shell view-model: what the app's frame shows of the active library, and the
//! place last shown in each (docs/design/interaction.md, "The shell"; docs/design/core.md,
//! "Bindings").
//!
//! One model for the core's life follows the active library. While at least one listener
//! watches, one task on the core's runtime holds a share of the active library's event
//! stream, the one its grids share, and reads what the shell shows at each
//! (re)connection and `reset`, and the Inbox's count at each notice that may change it.
//! When the active library changes the share is dropped, the state starts over for the
//! new library and the new one's stream is subscribed to.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::Poll;

use hoard_api::{
    CollectionsQuery, DeviceChange, GridQuery, ItemId, ItemsDeletion, NewCollection,
    Place as ApiPlace, Refile, Selection, SelectionChange, ServerEvent,
};
use tokio::sync::{Notify, oneshot, watch};
use tokio::time::Sleep;

use crate::api::{ApiClient, ClientError, GridPlace};
use crate::events::{Connection, EventSettings, RetryHandle, Subscription, Update};
use crate::grid::Selected;
use crate::kept::Kept;
use crate::libraries::{Active, LibraryRole, Shared};
use crate::listener::{ListenerError, Listeners};
use crate::runtime::{Core, Task};
use crate::states::{Change, answer_of};
use crate::viewer::{EditError, SelectionEdit};

mod collections;
mod emptying;
mod filing;
mod records;
mod selection;
mod tag_lists;
mod tags;

pub use crate::states::{StateChange, StateError};
pub(crate) use collections::move_many;
pub use collections::{CollectionError, CollectionInfo, Moved};
use emptying::Emptying;
pub(crate) use emptying::PURGE;
pub use filing::{Filed, Filing, FilingError};
pub(crate) use filing::{MoveItems, file_before, reorder};
pub use records::{
    Abilities, ConnectionEnd, LastShown, MakeCollectionError, NameProblem, Place, ShellCollection,
    ShellCollectionKind, ShellConnection, ShellError, ShellState, TrashEmptying,
};
use records::{MAX_NAME_CHARS, checked_name};
pub use selection::{Changed, Edited};
pub use tag_lists::{TagList, TagListListener, TagListState, TagRow};
pub use tags::{MovedTags, TagError, TagHolder, TagInfo};

/// The most collections or tags one request asks for.
const PAGE: u32 = 500;

/// Told the state when it is first watched and after each change. Called on a core
/// thread, one call at a time, never with a lock of the view-model held. A state may be
/// skipped when changes come quickly, but an older one never follows a newer.
#[uniffi::export(foreign)]
pub trait ShellListener: Send + Sync {
    fn on_change(&self, state: ShellState) -> Result<(), ListenerError>;
}

struct Data {
    view: ShellState,
    /// Counts the changes of `view`, from 1.
    version: u64,
    /// The library the state is for: its id and the device it is used as. An answer
    /// made for another is dropped.
    key: Option<Key>,
    /// Counts the changes `make_collection` made to the collections, so that a read of
    /// them that began before one is dropped.
    collection_changes: u64,
    /// What makes the view's `emptying`.
    emptying: Emptying,
}

/// A library and the device it is used as.
type Key = (String, i64);

struct Inner {
    core: Arc<Core>,
    shared: Arc<Shared>,
    data: Mutex<Data>,
    listeners: Listeners<dyn ShellListener>,
    /// Wakes the notifier.
    wake: Notify,
    /// The stream the running session holds, for `retry_now`.
    retry: Mutex<Option<RetryHandle>>,
    /// The backoff of a stream a session starts, clamped as the stream clamps it, since the
    /// session's own waits are these too; a test sets a long one. A stream already live
    /// keeps its own.
    events: EventSettings,
    /// Counts the times the follower has done what it woke to do.
    #[cfg(test)]
    handled: watch::Sender<usize>,
}

/// Holds the session's retry handle in `Inner` for as long as the session lives, and
/// takes out only its own at the end.
struct Registered<'a> {
    inner: &'a Inner,
    handle: RetryHandle,
}

impl<'a> Registered<'a> {
    fn new(inner: &'a Inner, handle: RetryHandle) -> Self {
        *inner.retry.lock().expect("retry lock") = Some(handle.clone());
        Registered { inner, handle }
    }
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        let mut slot = self.inner.retry.lock().expect("retry lock");
        if slot.as_ref().is_some_and(|held| held.is(&self.handle)) {
            *slot = None;
        }
    }
}

impl Inner {
    /// Changes the view; a change is announced.
    fn update(&self, change: impl FnOnce(&mut ShellState)) {
        let mut data = self.data.lock().expect("shell lock");
        let before = data.view.clone();
        change(&mut data.view);
        if data.view != before {
            data.version += 1;
            drop(data);
            self.wake.notify_one();
        }
    }

    fn state(&self) -> ShellState {
        self.data.lock().expect("shell lock").view.clone()
    }

    /// Changes what is known of the Trash being emptied; a change of what it shows is
    /// announced. Does nothing if the state is for another library than `key`.
    fn update_emptying(&self, key: &Key, change: impl FnOnce(&mut Emptying)) {
        let mut data = self.data.lock().expect("shell lock");
        if data.key.as_ref() != Some(key) {
            return;
        }
        change(&mut data.emptying);
        let shown = data.emptying.shown();
        if data.view.emptying != shown {
            data.view.emptying = shown;
            data.version += 1;
            drop(data);
            self.wake.notify_one();
        }
    }

    /// The collections' change count, for `set_collections`.
    fn collection_changes(&self) -> u64 {
        self.data.lock().expect("shell lock").collection_changes
    }

    /// Adds `made` to the end of the collections if the state is for `key`, and counts
    /// the change; answers the count, or `None` if the state is for another library.
    fn append_collection(&self, key: &Key, made: &ShellCollection) -> Option<u64> {
        let mut data = self.data.lock().expect("shell lock");
        if data.key.as_ref() != Some(key) {
            return None;
        }
        data.collection_changes += 1;
        if let Some(list) = &mut data.view.collections
            && !list.iter().any(|c| c.id == made.id)
        {
            list.push(made.clone());
            data.version += 1;
            let changes = data.collection_changes;
            drop(data);
            self.wake.notify_one();
            return Some(changes);
        }
        Some(data.collection_changes)
    }

    /// Sets the collections read, unless a change of them was made since `changes` was
    /// noted, or the state is for another library than `key` (when given).
    fn set_collections(&self, key: Option<&Key>, changes: u64, list: Vec<ShellCollection>) {
        let mut data = self.data.lock().expect("shell lock");
        if data.collection_changes != changes || key.is_some_and(|k| data.key.as_ref() != Some(k)) {
            return;
        }
        if data.view.collections.as_ref() != Some(&list) {
            data.view.collections = Some(list);
            data.version += 1;
            drop(data);
            self.wake.notify_one();
        }
    }

    /// Tells the listeners, one call at a time, for as long as the model lives.
    async fn announce(self: Arc<Self>) {
        loop {
            self.wake.notified().await;
            let (version, view) = {
                let data = self.data.lock().expect("shell lock");
                (data.version, data.view.clone())
            };
            self.listeners
                .notify(version, |listener| listener.on_change(view.clone()));
        }
    }

    /// Starts the state over for `active`: its names, the rest unknown.
    fn start_over(&self, active: Option<&Active>) {
        let mut view =
            ShellState::unread(active.map(|a| (a.id.clone(), a.name.clone(), a.user_name.clone())));
        if active.is_some_and(|a| a.client.is_none()) {
            // No token is kept, so the library cannot be reached: as a revoked device.
            view.connection = ShellConnection::Ended {
                reason: ConnectionEnd::DeviceRevoked,
            };
        }
        let mut data = self.data.lock().expect("shell lock");
        data.key = active.map(|a| (a.id.clone(), a.device_id));
        data.emptying.start_over();
        if data.view != view {
            data.view = view;
            data.version += 1;
            drop(data);
            self.wake.notify_one();
        }
    }

    /// Reads `parts`, each alone. A fetch that fails keeps what was known; the answer is
    /// the parts that failed.
    async fn read(&self, client: &ApiClient, key: &Key, parts: Parts) -> Parts {
        let mut failed = Parts::default();
        if parts.info {
            failed.info = !self.read_info(client, key).await;
        }
        if parts.me {
            failed.me = !self.read_me(client, key).await;
        }
        if parts.inbox {
            failed.inbox = !self.read_inbox(client).await;
        }
        if parts.collections {
            failed.collections = !self.read_collections(client).await;
        }
        failed
    }

    async fn read_info(&self, client: &ApiClient, key: &Key) -> bool {
        let Ok(info) = client.server_info().await else {
            return false;
        };
        self.shared
            .note_identity(key, Some(&info.library_name), None, None);
        self.update(|view| {
            view.name = info.library_name;
            view.server_version = Some(info.server_version);
        });
        true
    }

    /// The user: their name, role and abilities, and the role the library keeps.
    async fn read_me(&self, client: &ApiClient, key: &Key) -> bool {
        let Ok(me) = client.me().await else {
            return false;
        };
        self.shared.note_sees_sensitive(key, me.sees_sensitive);
        let role = LibraryRole::from(me.user.role);
        let me_name = me.user.name.clone();
        self.update(|view| {
            view.user_name = me.user.name;
            view.role = Some(role);
            view.abilities = Abilities::of(&me.capabilities);
            view.sensitive_granted = me.user.sensitive_granted;
            view.shows_sensitive = me.device.shows_sensitive;
        });
        self.shared
            .note_identity(key, None, Some(&me_name), Some(role));
        self.shared.note_addresses(key, &me.addresses);
        true
    }

    async fn read_inbox(&self, client: &ApiClient) -> bool {
        let query = GridQuery {
            offset: 0,
            limit: Some(1),
            sort: None,
            until: None,
            only: None,
        };
        let Ok(range) = client.grid(GridPlace::Inbox, query).await else {
            return false;
        };
        self.update(|view| view.inbox_count = Some(range.total));
        true
    }

    async fn read_collections(&self, client: &ApiClient) -> bool {
        let changes = self.collection_changes();
        let Ok(collections) = top_level_collections(client).await else {
            return false;
        };
        self.set_collections(None, changes, collections);
        true
    }
}

/// Every top-level collection, in their order, a page at a time on one snapshot.
async fn top_level_collections(client: &ApiClient) -> Result<Vec<ShellCollection>, ClientError> {
    let mut all = Vec::new();
    let mut until = None;
    loop {
        let range = client
            .collections(CollectionsQuery {
                parent: None,
                offset: all.len() as u32,
                limit: PAGE,
                until,
            })
            .await?;
        until = range.until;
        let got = range.collections.len();
        all.extend(range.collections.into_iter().map(|c| ShellCollection {
            id: c.id.0,
            name: c.name,
            kind: c.kind.into(),
        }));
        if got == 0 || all.len() as u64 >= range.total {
            return Ok(all);
        }
    }
}

/// What the stream's task has to read, or has failed to.
#[derive(Clone, Copy, Default)]
struct Parts {
    /// The library's name.
    info: bool,
    /// The user.
    me: bool,
    inbox: bool,
    collections: bool,
}

impl Parts {
    const ALL: Parts = Parts {
        info: true,
        me: true,
        inbox: true,
        collections: true,
    };

    fn any(self) -> bool {
        self.info || self.me || self.inbox || self.collections
    }

    fn or(self, other: Parts) -> Parts {
        Parts {
            info: self.info || other.info,
            me: self.me || other.me,
            inbox: self.inbox || other.inbox,
            collections: self.collections || other.collections,
        }
    }
}

/// What the session's wait ended on.
enum Step {
    /// An update, or the end of the stream.
    Update(Option<Update>),
    /// Nothing is ready (when asked not to wait).
    Idle,
    /// The wait before a failed read is tried again is over.
    Retry,
}

/// The next update, or the end of the retry's wait; with `wait` false, only what is
/// ready now. Not tokio's `select!`, which the Android build leaves out.
async fn step(updates: &mut Subscription, retry: &mut Option<Pin<Box<Sleep>>>, wait: bool) -> Step {
    let mut next = pin!(updates.next());
    std::future::poll_fn(|cx| {
        if let Poll::Ready(update) = next.as_mut().poll(cx) {
            return Poll::Ready(Step::Update(update));
        }
        if !wait {
            return Poll::Ready(Step::Idle);
        }
        if let Some(timer) = retry
            && timer.as_mut().poll(cx).is_ready()
        {
            return Poll::Ready(Step::Retry);
        }
        Poll::Pending
    })
    .await
}

/// Holds a share of the library's event stream and keeps the state read, until dropped,
/// which drops the share (and the stream, when nothing else holds it). Every update
/// that is ready is taken before anything is read, so that a burst of notices costs one
/// read in flight and one after it. While the stream is connected, a read that failed is
/// tried again after the stream's waits: the first, doubling to the longest, and back to
/// the first once a round of reads succeeds. A new connection state, or any read that is
/// scheduled, replaces the wait.
async fn session(inner: Arc<Inner>, client: ApiClient, key: Key) {
    let (stream, mut updates) =
        inner
            .shared
            .streams
            .subscribe_with(&inner.core, key.clone(), client.clone(), inner.events);
    let registered = Registered::new(&inner, stream.retry_handle());
    let mut todo = Parts::default();
    let mut failed = Parts::default();
    let mut connected = false;
    let mut wait = inner.events.first_wait;
    let mut retry: Option<Pin<Box<Sleep>>> = None;
    loop {
        match step(&mut updates, &mut retry, !todo.any()).await {
            // The stream ended, for good: what is known stays as it is.
            Step::Update(None) => break,
            Step::Update(Some(Update::Connection(connection))) => {
                connected = connection == Connection::Connected;
                if connected {
                    inner.update_emptying(&key, Emptying::start_over);
                }
                inner.update(|view| view.connection = connection.into());
                // What failed is read again with the reconnection, if there is one.
                failed = Parts::default();
                retry = None;
                wait = inner.events.first_wait;
                if connected {
                    todo = Parts::ALL;
                }
            }
            Step::Update(Some(Update::Event(ServerEvent::Reset))) => {
                inner.update_emptying(&key, Emptying::start_over);
                todo = Parts::ALL;
            }
            Step::Update(Some(Update::Event(ServerEvent::Job {
                job,
                kind,
                happened,
            }))) if kind == PURGE => {
                inner.update_emptying(&key, |emptying| emptying.happened(job, &happened));
            }
            Step::Update(Some(Update::Event(ServerEvent::ItemsChanged { places, .. }))) => {
                todo.inbox |= places
                    .iter()
                    .any(|place| matches!(place, ApiPlace::Inbox | ApiPlace::Unknown));
            }
            Step::Update(Some(Update::Event(ServerEvent::CollectionsChanged { .. }))) => {
                todo.collections = true;
            }
            // The sensitive switches change the Inbox's count as well as the user.
            Step::Update(Some(Update::Event(ServerEvent::MeChanged { .. }))) => {
                todo.me = true;
                todo.inbox = true;
            }
            Step::Update(Some(Update::Event(_))) => {}
            Step::Retry => {
                retry = None;
                todo = todo.or(std::mem::take(&mut failed));
            }
            Step::Idle => {
                // Nothing more is waiting, and something is to be read: with what failed
                // before, which a new wait replaces.
                let parts = todo.or(std::mem::take(&mut failed));
                todo = Parts::default();
                failed = inner.read(&client, &key, parts).await;
                if connected && failed.any() {
                    #[allow(
                        clippy::disallowed_methods,
                        reason = "the wait before a failed read is tried again, the stream's backoff"
                    )]
                    let timer = tokio::time::sleep(wait);
                    retry = Some(Box::pin(timer));
                    wait = inner.events.after(wait);
                } else {
                    failed = Parts::default();
                    retry = None;
                    wait = inner.events.first_wait;
                }
            }
        }
    }
    drop(registered);
    drop(stream);
    std::future::pending::<()>().await;
}

/// What the follower woke for.
enum Woke {
    /// Which library is active changed, or the model's watching did.
    Changed,
    /// The core is going.
    Gone,
}

/// The model's task: follows the active library for as long as the model lives, and
/// while a listener watches runs a session for it.
async fn follow(
    inner: Arc<Inner>,
    mut active_changes: watch::Receiver<Option<(String, i64)>>,
    mut watching: watch::Receiver<bool>,
) {
    let mut library: Option<Option<(String, i64)>> = None;
    loop {
        active_changes.borrow_and_update();
        let watched = *watching.borrow_and_update();
        let active = inner.shared.active();
        let key = active.as_ref().map(|a| (a.id.clone(), a.device_id));
        if library.as_ref() != Some(&key) {
            inner.start_over(active.as_ref());
            library = Some(key.clone());
        }
        let client = active.and_then(|a| a.client).filter(|_| watched);
        #[cfg(test)]
        inner.handled.send_modify(|handled| *handled += 1);
        let woke = {
            let mut changed = pin!(active_changes.changed());
            let mut toggled = pin!(watching.changed());
            let mut running = pin!(async {
                match client.zip(key.clone()) {
                    Some((client, key)) => session(inner.clone(), client, key).await,
                    None => std::future::pending().await,
                }
            });
            // Without tokio's select, which the Android build does not have.
            std::future::poll_fn(|cx| {
                if let Poll::Ready(result) = changed.as_mut().poll(cx) {
                    return Poll::Ready(result.map_or(Woke::Gone, |()| Woke::Changed));
                }
                if let Poll::Ready(result) = toggled.as_mut().poll(cx) {
                    return Poll::Ready(result.map_or(Woke::Gone, |()| Woke::Changed));
                }
                // The session never ends: it waits for what it is dropped by.
                let _ = running.as_mut().poll(cx);
                Poll::Pending
            })
            .await
        };
        if matches!(woke, Woke::Gone) {
            return;
        }
    }
}

/// The shell view-model.
#[derive(uniffi::Object)]
pub struct ShellModel {
    // Stop the tasks when the model is dropped, before the runtime goes.
    _announcer: Task,
    _follower: Task,
    inner: Arc<Inner>,
    /// Whether a listener watches. Held across a listener being added or removed, so
    /// that the switch and the listeners agree.
    watching: Mutex<watch::Sender<bool>>,
}

impl ShellModel {
    pub(crate) fn new(core: Arc<Core>, shared: Arc<Shared>) -> Arc<ShellModel> {
        ShellModel::with_events(core, shared, EventSettings::default())
    }

    pub(crate) fn with_events(
        core: Arc<Core>,
        shared: Arc<Shared>,
        events: EventSettings,
    ) -> Arc<ShellModel> {
        let active = shared.active();
        let view = ShellState::unread(
            active
                .as_ref()
                .map(|a| (a.id.clone(), a.name.clone(), a.user_name.clone())),
        );
        let changes = shared.watch_active();
        let inner = Arc::new(Inner {
            core: core.clone(),
            shared,
            data: Mutex::new(Data {
                view,
                version: 1,
                key: active.as_ref().map(|a| (a.id.clone(), a.device_id)),
                collection_changes: 0,
                emptying: Emptying::new(),
            }),
            listeners: Listeners::default(),
            wake: Notify::new(),
            retry: Mutex::new(None),
            events: events.clamped(),
            #[cfg(test)]
            handled: watch::channel(0).0,
        });
        let (watching, watched) = watch::channel(false);
        let announcer = core.spawn(inner.clone().announce());
        let follower = core.spawn(follow(inner.clone(), changes, watched));
        Arc::new(ShellModel {
            _announcer: announcer,
            _follower: follower,
            inner,
            watching: Mutex::new(watching),
        })
    }

    fn kept(&self) -> &Kept {
        &self.inner.shared.kept
    }

    /// The active library and its client.
    fn library(&self) -> Result<(Key, ApiClient), StateError> {
        let active = self.inner.shared.active().ok_or(StateError::NoLibrary)?;
        let client = active.client.ok_or(StateError::NoLibrary)?;
        Ok(((active.id, active.device_id), client))
    }

    /// Takes a change of an item's state and waits for its answer. Called by an `async`
    /// command, so the change is taken at the first poll of its future.
    async fn change_state(&self, item: &str, change: Change) -> Result<(), StateError> {
        let item: ItemId = item.parse().map_err(|_| StateError::Gone)?;
        let (key, client) = self.library()?;
        let states = &self.inner.shared.states;
        answer_of(states.take(&self.inner.core, client, key, item, change)).await
    }
}

#[uniffi::export]
impl ShellModel {
    pub fn state(&self) -> ShellState {
        self.inner.state()
    }

    /// Calls `listener` with the current state, then with each change. The first
    /// listener starts the watching: the active library's event stream is opened and
    /// what the shell shows is read. The id stops it.
    pub fn watch(&self, listener: Arc<dyn ShellListener>) -> u64 {
        let watching = self.watching.lock().expect("shell lock");
        let id = self.inner.listeners.add(listener);
        self.inner.wake.notify_one();
        watching.send_if_modified(|on| !std::mem::replace(on, true));
        id
    }

    /// The last listener to go closes the event stream.
    pub fn unwatch(&self, id: u64) {
        let watching = self.watching.lock().expect("shell lock");
        self.inner.listeners.remove(id);
        if self.inner.listeners.is_empty() {
            watching.send_if_modified(|on| std::mem::replace(on, false));
        }
    }

    /// Ends the active library's wait before its next attempt to reach the server, so
    /// that the attempt is made at once. Does nothing while the library is connected,
    /// is not watched, or has none.
    pub fn retry_now(&self) {
        let handle = self.inner.retry.lock().expect("retry lock").clone();
        if let Some(handle) = handle {
            handle.retry_now();
        }
    }

    /// Makes a regular collection, in `parent` or at the top level. The name is checked
    /// as the server checks it, before anything is sent, but for its length, which the
    /// server alone judges. A top-level collection made is in the state, at the end,
    /// before this answers.
    pub async fn make_collection(
        &self,
        name: String,
        parent: Option<i64>,
    ) -> Result<ShellCollection, MakeCollectionError> {
        let name =
            checked_name(&name).map_err(|problem| MakeCollectionError::InvalidName { problem })?;
        let inner = self.inner.clone();
        self.inner
            .core
            .run(async move {
                let active = inner
                    .shared
                    .active()
                    .ok_or(MakeCollectionError::NoLibrary)?;
                let key = (active.id, active.device_id);
                let client = active.client.ok_or(MakeCollectionError::NoLibrary)?;
                let long = name.chars().count() > MAX_NAME_CHARS;
                let made = client
                    .make_collection(NewCollection {
                        name,
                        parent: parent.map(hoard_api::CollectionId),
                        smart: None,
                    })
                    .await
                    .map_err(|error| match error {
                        ClientError::Refused { status: 400, .. } if long => {
                            MakeCollectionError::InvalidName {
                                problem: NameProblem::TooLong,
                            }
                        }
                        other => other.into(),
                    })?;
                let made = ShellCollection {
                    id: made.id.0,
                    name: made.name,
                    kind: made.kind.into(),
                };
                if parent.is_none()
                    && let Some(changes) = inner.append_collection(&key, &made)
                {
                    // The server's order and anything else that changed: read after
                    // the answer, if the server answers.
                    let reader = inner.clone();
                    inner.core.spawn_detached(async move {
                        if let Ok(list) = top_level_collections(&client).await {
                            reader.set_collections(Some(&key), changes, list);
                        }
                    });
                }
                Ok::<_, MakeCollectionError>(made)
            })
            .await?
    }

    /// Moves the item `item` to the Trash. Answers once the library has, as do the other
    /// commands on an item's state; each is taken at the first poll of its future, and
    /// is sent though that future is dropped.
    pub async fn move_to_trash(&self, item: String) -> Result<(), StateError> {
        self.change_state(&item, Change::MoveToTrash).await
    }

    /// Takes the item `item` out of the Trash, back to where it was.
    pub async fn restore(&self, item: String) -> Result<(), StateError> {
        self.change_state(&item, Change::Restore).await
    }

    /// Takes the item `item` out of the Inbox.
    pub async fn mark_triaged(&self, item: String) -> Result<(), StateError> {
        self.change_state(&item, Change::MarkTriaged).await
    }

    /// Puts the item `item` back into the Inbox: the undo of `mark_triaged`.
    pub async fn return_to_inbox(&self, item: String) -> Result<(), StateError> {
        self.change_state(&item, Change::ReturnToInbox).await
    }

    /// Deletes for good the item `item`, which is in the Trash, with the files nothing
    /// else uses.
    pub async fn delete_for_good(&self, item: String) -> Result<(), StateError> {
        self.change_state(&item, Change::DeleteForGood).await
    }

    /// Marks the item `item` sensitive, or not. On a device that does not see sensitive
    /// items, one marked is gone from every grid.
    pub async fn set_sensitive(&self, item: String, sensitive: bool) -> Result<(), StateError> {
        let change = if sensitive {
            Change::MarkSensitive
        } else {
            Change::MarkNotSensitive
        };
        self.change_state(&item, change).await
    }

    /// Changes every item of a selection, in one request. Answers what the library changed.
    /// The command is taken at the first poll of its future, as one item's is, and sent once
    /// every command taken before it on that library is answered.
    pub async fn change_selected(
        &self,
        of: Arc<Selected>,
        change: StateChange,
    ) -> Result<Arc<Changed>, StateError> {
        if of.too_many() {
            return Err(StateError::TooMany);
        }
        let (library, client) = of.library();
        let states = &self.inner.shared.states;
        let wait = states.take_change(
            &self.inner.core,
            client.clone(),
            library.clone(),
            change,
            async move { of.selection().await },
        );
        let done = answer_of(wait).await?;
        Ok(Arc::new(Changed::new(library, client, change, done)))
    }

    /// Makes the opposite change to exactly the items `changed` names. Answers how many the
    /// library changed back. `Failed` for a `Changed` that cannot be undone.
    pub async fn undo(&self, changed: Arc<Changed>) -> Result<u64, StateError> {
        let items = changed.items().ok_or_else(|| StateError::Failed {
            detail: "the library named none of the items it changed".into(),
        })?;
        if items.is_empty() {
            return Ok(0);
        }
        let (library, client) = changed.library();
        let states = &self.inner.shared.states;
        let undone = states.take_change(
            &self.inner.core,
            client,
            library,
            changed.change().opposite(),
            std::future::ready(Ok(Selection::Items(items))),
        );
        Ok(answer_of(undone).await?.count)
    }

    /// Edits every item of a selection, in one request, in the order of every other command
    /// of that library. A built-in field and a tag's name are checked at once, and a custom
    /// field when its turn comes, against the fields there are then. The selection stays.
    pub async fn edit_selected(
        &self,
        of: Arc<Selected>,
        edit: SelectionEdit,
    ) -> Result<Arc<Edited>, EditError> {
        if of.too_many() {
            return Err(EditError::TooMany);
        }
        let (library, _) = of.library();
        let states = &self.inner.shared.states;
        let edit = selection::Edit::new(states.clone(), of, edit)?;
        let wait = states.take_over(&self.inner.core, library, edit.send());
        Ok(Arc::new(answer_of(wait).await?))
    }

    /// Reverses exactly what `edited` changed. Answers how many items it put back. `Failed`
    /// for an `Edited` that cannot be undone, and `Refused` where the tag, the field or the
    /// choice is no more.
    pub async fn undo_edit(&self, edited: Arc<Edited>) -> Result<u64, EditError> {
        let Some(undo) = edited.undo().cloned() else {
            return Err(EditError::Failed {
                detail: "the library answered nothing to reverse the edit by".into(),
            });
        };
        if edited.count() == 0 {
            return Ok(0);
        }
        let (library, client) = edited.library();
        let (states, told) = (self.inner.shared.states.clone(), library.clone());
        let wait = (self.inner.shared.states).take_over(&self.inner.core, library, async move {
            let done = selection::change(&states, &told, &client, undo).await;
            Ok::<u64, EditError>(done.map_err(EditError::over_selection)?.count)
        });
        answer_of(wait).await
    }

    /// Files every item of a selection into a regular collection, out of one, or from one
    /// into another, in one request, in the order of every other command of that library.
    /// Those added are added in the order their grid shows them. The selection stays.
    pub async fn file_selected(
        &self,
        of: Arc<Selected>,
        filing: Filing,
    ) -> Result<Arc<Filed>, FilingError> {
        if of.too_many() {
            return Err(FilingError::TooMany);
        }
        let (library, client) = of.library();
        let (states, told) = (self.inner.shared.states.clone(), library.clone());
        let wait = (self.inner.shared.states).take_over(&self.inner.core, library, async move {
            let selection = of.selection().await?;
            let order = match &selection {
                Selection::Items(_) => of.order(),
                Selection::All(_) => None,
            };
            filing::file(&states, told, client, filing, None, selection, order).await
        });
        Ok(Arc::new(answer_of(wait).await?))
    }

    /// Files one item, as `file_selected` files a selection. One the library no longer has
    /// is passed over.
    pub async fn file_item(&self, item: String, filing: Filing) -> Result<Arc<Filed>, FilingError> {
        let item: ItemId = item.parse().map_err(|_| FilingError::Gone)?;
        let (library, client) = self.library()?;
        let (states, told) = (self.inner.shared.states.clone(), library.clone());
        let wait = (self.inner.shared.states).take_over(&self.inner.core, library, async move {
            let of = Selection::Items(vec![item]);
            filing::file(&states, told, client, filing, None, of, None).await
        });
        Ok(Arc::new(answer_of(wait).await?))
    }

    /// Reverses exactly what `filed` did. Answers how many items it changed. `Failed` for a
    /// `Filed` that cannot be undone, and `CollectionGone` where a collection is no more.
    pub async fn undo_filing(&self, filed: Arc<Filed>) -> Result<u64, FilingError> {
        let Some(refile) = filed.undo().cloned() else {
            return Err(FilingError::Failed {
                detail: "the library answered nothing to reverse the filing by".into(),
            });
        };
        if refile == Refile::default() {
            return Ok(0);
        }
        let (library, client) = filed.library();
        let (states, told) = (self.inner.shared.states.clone(), library.clone());
        let wait = (self.inner.shared.states).take_over(&self.inner.core, library, async move {
            let request = SelectionChange {
                refile: Some(refile),
                ..SelectionChange::default()
            };
            let done = selection::change(&states, &told, &client, request).await?;
            Ok::<u64, FilingError>(done.count)
        });
        answer_of(wait).await
    }

    /// Asks the library to delete a selection of the Trash for good. Answers when the
    /// library has taken the request: `ShellState::emptying` follows the work.
    pub async fn delete_selected_for_good(&self, of: Arc<Selected>) -> Result<(), StateError> {
        if of.too_many() {
            return Err(StateError::TooMany);
        }
        let (library, client) = of.library();
        let inner = self.inner.clone();
        let key = library.clone();
        let wait = (self.inner.shared.states).take_over(&self.inner.core, library, async move {
            let of = of.selection().await?;
            let asked = inner.data.lock().expect("shell lock").emptying.asked();
            let taken = client.delete_items(ItemsDeletion { of }).await?;
            inner.update_emptying(&key, |emptying| emptying.answered(asked, taken.job));
            Ok(())
        });
        answer_of(wait).await
    }

    /// Turns sensitive items on or off for this device. Answers once the library has; the
    /// state and the grids follow its notice.
    pub async fn show_sensitive(&self, show: bool) -> Result<(), StateError> {
        let (_, client) = self.library()?;
        let (answer, wait) = oneshot::channel();
        self.inner.core.spawn_detached(async move {
            let change = DeviceChange {
                shows_sensitive: Some(show),
                ..DeviceChange::default()
            };
            let result = client.change_this_device(change).await;
            // Nobody may be waiting any more.
            let _ = answer.send(result.map(|_| ()).map_err(StateError::from));
        });
        answer_of(wait).await
    }

    /// Asks the library to empty the Trash. Answers when the library has taken the
    /// request, not when the Trash is empty: `ShellState::emptying` follows the work.
    pub async fn empty_trash(&self) -> Result<(), StateError> {
        let (key, client) = self.library()?;
        let inner = self.inner.clone();
        let asked = inner.data.lock().expect("shell lock").emptying.asked();
        let (answer, wait) = oneshot::channel();
        self.inner.core.spawn_detached(async move {
            let result = client.empty_trash().await;
            if let Ok(taken) = &result {
                inner.update_emptying(&key, |emptying| emptying.answered(asked, taken.job));
            }
            // Nobody may be waiting any more.
            let _ = answer.send(result.map(|_| ()).map_err(StateError::from));
        });
        answer_of(wait).await
    }

    /// The place and position last kept for the active library.
    pub fn last_shown(&self) -> Option<LastShown> {
        self.kept().last_shown(&self.inner.shared.active_id()?)
    }

    /// Keeps `place` and `position` for the active library, and saves at once. The app
    /// calls it when it wants the place kept, not on every scroll.
    pub fn keep_last_shown(&self, place: Place, position: u64) -> Result<(), ShellError> {
        let library = self.inner.shared.active_id().ok_or(ShellError::NoLibrary)?;
        self.kept()
            .keep_last_shown(&library, LastShown { place, position })
            .map_err(|error| ShellError::Failed {
                detail: format!("what the device keeps could not be saved: {error}"),
            })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::events::EventStream;
    use crate::http::testing::{At, GatedClient, HANG};
    use crate::http::{
        HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead,
        OpenResponse, ResponseBody, StreamTimeouts,
    };
    use crate::libraries::HoardCore;
    use crate::secrets::MemorySecretStore;

    const ME: &str = r#"{"user":{"id":1,"name":"ann","role":"admin","sensitive_granted":false,"owner":true,"created_at":1},"device":{"id":2,"user_id":1,"name":"Phone","local":true,"shows_sensitive":false,"created_at":1,"last_seen_at":null},"capabilities":[],"sees_sensitive":false,"addresses":[]}"#;
    const INFO: &str = r#"{"api_version":1,"server_version":"9","library_name":"lounge","library_id":"abababababababababababababababab"}"#;

    /// A bundled library's server: answers who and what it is, refuses the rest, and
    /// opens the event stream only once `up` is set. Until then its connection fails, or,
    /// with `forbids`, it is refused with a 403.
    #[derive(Default)]
    struct Server {
        up: AtomicBool,
        forbids: AtomicBool,
        opens: Mutex<VecDeque<()>>,
    }

    struct Silent;

    #[async_trait::async_trait]
    impl ResponseBody for Silent {
        async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
            std::future::pending().await
        }

        fn release(&self) {}
    }

    /// The body of a refusal that says nothing.
    struct Nothing;

    #[async_trait::async_trait]
    impl ResponseBody for Nothing {
        async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
            Ok(None)
        }

        fn release(&self) {}
    }

    #[async_trait::async_trait]
    impl HttpClient for Server {
        async fn send(&self, request: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
            let (status, body) = match request.url.rsplit_once("/api/") {
                Some((_, "server-info")) => (200, INFO),
                Some((_, "me")) => (200, ME),
                _ => (404, r#"{"code":"not_found","message":"no"}"#),
            };
            Ok(HttpResponse {
                head: HttpResponseHead {
                    status,
                    headers: vec![HttpHeader::new("content-type", "application/json")],
                },
                body: body.as_bytes().to_vec(),
            })
        }

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            self.opens.lock().unwrap().push_back(());
            let up = self.up.load(Ordering::SeqCst);
            if !up && !self.forbids.load(Ordering::SeqCst) {
                return Err(HttpError::Connect {
                    detail: "refused".into(),
                });
            }
            if !up {
                return Ok(OpenResponse {
                    head: HttpResponseHead {
                        status: 403,
                        headers: Vec::new(),
                    },
                    body: Arc::new(Nothing),
                });
            }
            Ok(OpenResponse {
                head: HttpResponseHead {
                    status: 200,
                    headers: vec![HttpHeader::new("content-type", "text/event-stream")],
                },
                body: Arc::new(Silent),
            })
        }
    }

    struct Watcher(tokio::sync::mpsc::UnboundedSender<ShellState>);

    impl ShellListener for Watcher {
        fn on_change(&self, state: ShellState) -> Result<(), ListenerError> {
            let _ = self.0.send(state);
            Ok(())
        }
    }

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hoard-core-shell-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// A core whose one library is the bundled `server`, with its shell's backoff an hour.
    async fn core_over(server: Arc<Server>, name: &str) -> Arc<HoardCore> {
        let store = dir(name).to_string_lossy().into_owned();
        // It reads the server before it returns: off the runtime's threads.
        tokio::task::spawn_blocking(move || {
            HoardCore::new(
                server.clone(),
                Arc::new(MemorySecretStore::new()),
                store,
                Some(server),
                None,
            )
            .unwrap()
        })
        .await
        .unwrap()
    }

    async fn until(
        states: &mut tokio::sync::mpsc::UnboundedReceiver<ShellState>,
        ok: impl Fn(&ShellState) -> bool,
    ) {
        tokio::time::timeout(HANG, async {
            while let Some(state) = states.recv().await {
                if ok(&state) {
                    return;
                }
            }
            panic!("the model ended");
        })
        .await
        .expect("the state was not reached");
    }

    #[tokio::test]
    async fn retry_now_reaches_a_server_that_came_back_though_the_backoff_is_an_hour() {
        let server = Arc::new(Server::default());
        let core = core_over(server.clone(), "hour").await;
        let long = EventSettings {
            first_wait: Duration::from_secs(3600),
            longest_wait: Duration::from_secs(3600),
        };
        // The shell of `core` has the default backoff; this one is the same over the
        // same libraries, with an hour.
        let shell = ShellModel::with_events(core.parts().0, core.parts().1, long);
        let (tx, mut states) = tokio::sync::mpsc::unbounded_channel();
        let id = shell.watch(Arc::new(Watcher(tx)));
        until(&mut states, |s| {
            matches!(s.connection, ShellConnection::Retrying { .. })
        })
        .await;
        server.up.store(true, Ordering::SeqCst);
        shell.retry_now();
        until(&mut states, |s| s.connection == ShellConnection::Connected).await;
        assert_eq!(server.opens.lock().unwrap().len(), 2);
        // Nothing is held for a press made while connected.
        shell.retry_now();
        shell.unwatch(id);
    }

    /// A shell over `server`, whose stream was refused and which waits an hour to try again.
    async fn retrying(
        server: &Arc<Server>,
        name: &str,
    ) -> (
        Arc<HoardCore>,
        Arc<ShellModel>,
        tokio::sync::mpsc::UnboundedReceiver<ShellState>,
    ) {
        let core = core_over(server.clone(), name).await;
        let hour = EventSettings {
            first_wait: Duration::from_secs(3600),
            longest_wait: Duration::from_secs(3600),
        };
        let shell = ShellModel::with_events(core.parts().0, core.parts().1, hour);
        let (tx, mut states) = tokio::sync::mpsc::unbounded_channel();
        shell.watch(Arc::new(Watcher(tx)));
        until(&mut states, |s| {
            matches!(s.connection, ShellConnection::Retrying { .. })
        })
        .await;
        (core, shell, states)
    }

    #[tokio::test]
    async fn a_refused_stream_shows_ended_until_the_server_takes_it() {
        let server = Arc::new(Server::default());
        server.forbids.store(true, Ordering::SeqCst);
        let core = core_over(server.clone(), "forbidden").await;
        let hour = EventSettings {
            first_wait: Duration::from_secs(3600),
            longest_wait: Duration::from_secs(3600),
        };
        let shell = ShellModel::with_events(core.parts().0, core.parts().1, hour);
        let (tx, mut states) = tokio::sync::mpsc::unbounded_channel();
        shell.watch(Arc::new(Watcher(tx)));
        let refused = |s: &ShellState| {
            matches!(
                &s.connection,
                ShellConnection::Ended {
                    reason: ConnectionEnd::Refused { status: 403, .. }
                }
            )
        };
        let mut seen = Vec::new();
        until(&mut states, |s| {
            let refused = refused(s);
            assert!(refused || s.connection == ShellConnection::Connecting);
            refused
        })
        .await;
        server.up.store(true, Ordering::SeqCst);
        shell.retry_now();
        tokio::time::timeout(HANG, async {
            while seen.last() != Some(&ShellConnection::Connected) {
                let state = states.recv().await.expect("the model lives");
                assert!(refused(&state) || state.connection == ShellConnection::Connected);
                seen.push(state.connection);
            }
        })
        .await
        .expect("the stream opened");
        assert_eq!(server.opens.lock().unwrap().len(), 2);
    }

    /// Waits until the follower has done what it woke to do `n` times in all.
    async fn handled(shell: &ShellModel, n: usize) {
        let mut handled = shell.inner.handled.subscribe();
        tokio::time::timeout(HANG, handled.wait_for(|handled| *handled >= n))
            .await
            .expect("the follower did not wake")
            .unwrap();
    }

    /// Does `toggle`, which the follower wakes to, and waits until it has handled it.
    async fn toggled<T>(shell: &ShellModel, toggle: impl FnOnce() -> T) -> T {
        let before = *shell.inner.handled.borrow();
        let done = toggle();
        handled(shell, before + 1).await;
        done
    }

    #[tokio::test]
    async fn the_last_unwatch_leaves_an_end_as_it_is() {
        let server = Arc::new(Server::default());
        server.forbids.store(true, Ordering::SeqCst);
        let core = core_over(server.clone(), "end-unwatched").await;
        let shell = core.shell();
        handled(&shell, 1).await;
        let (tx, mut states) = tokio::sync::mpsc::unbounded_channel();
        let id = toggled(&shell, || shell.watch(Arc::new(Watcher(tx)))).await;
        until(&mut states, |s| {
            matches!(s.connection, ShellConnection::Ended { .. })
        })
        .await;
        let ended = shell.state().connection;
        toggled(&shell, || shell.unwatch(id)).await;
        assert_eq!(shell.state().connection, ended);
    }

    #[tokio::test]
    async fn a_library_with_no_token_kept_shows_an_end_however_often_it_is_watched() {
        let dir = dir("no-token");
        std::fs::create_dir_all(&dir).unwrap();
        let id = "ab".repeat(16);
        let file = serde_json::json!({"version": 2, "active": id, "libraries": [{
            "library_id": id, "addresses": ["http://a.test"], "name": "lounge",
            "user_name": "ann", "device_name": "Phone", "device_id": 2, "role": "admin"
        }]});
        std::fs::write(dir.join("libraries.json"), file.to_string()).unwrap();
        let store = dir.to_string_lossy().into_owned();
        let core = tokio::task::spawn_blocking(move || {
            HoardCore::new(
                Arc::new(Server::default()),
                Arc::new(MemorySecretStore::new()),
                store,
                None,
                None,
            )
            .unwrap()
        })
        .await
        .unwrap();
        let shell = core.shell();
        let ended = ShellConnection::Ended {
            reason: ConnectionEnd::DeviceRevoked,
        };
        handled(&shell, 1).await;
        let watcher = || {
            let (tx, states) = tokio::sync::mpsc::unbounded_channel();
            (Arc::new(Watcher(tx)), states)
        };
        // Something known of the library: a start over would lose it, though it would
        // show the same end.
        shell.inner.update(|view| view.inbox_count = Some(3));
        let kept = shell.state();
        assert_eq!(kept.connection, ended);
        for _ in 0..2 {
            let (first, _states) = watcher();
            let id = toggled(&shell, || shell.watch(first)).await;
            assert_eq!(shell.state(), kept);
            toggled(&shell, || shell.unwatch(id)).await;
            assert_eq!(shell.state(), kept);
        }
    }

    #[tokio::test]
    async fn any_answer_from_the_library_ends_retrying_though_the_backoff_is_an_hour() {
        let server = Arc::new(Server::default());
        let (core, _shell, mut states) = retrying(&server, "answer").await;
        server.up.store(true, Ordering::SeqCst);
        // A request of another part of the app, and a refusal: the library answered.
        let client = core.active_client().unwrap();
        assert!(client.fields().await.is_err());
        until(&mut states, |s| s.connection == ShellConnection::Connected).await;
    }

    #[tokio::test]
    async fn an_answer_the_app_reports_ends_retrying_and_a_gateways_failure_does_not() {
        let server = Arc::new(Server::default());
        let (core, shell, mut states) = retrying(&server, "reported").await;
        server.up.store(true, Ordering::SeqCst);
        // Something in front of the library says that it does not answer; and another
        // address is not this library.
        core.answered("http://localhost/api/items/1".into(), 502);
        core.answered("http://localhost:1/api/items/1".into(), 200);
        core.answered("http://elsewhere/api/items/1".into(), 200);
        assert!(matches!(
            shell.state().connection,
            ShellConnection::Retrying { .. }
        ));
        core.answered("http://localhost/api/items/1".into(), 200);
        until(&mut states, |s| s.connection == ShellConnection::Connected).await;
    }

    #[tokio::test]
    async fn the_handle_is_held_while_watched_and_gone_after_the_last_unwatch() {
        let server = Arc::new(Server::default());
        let core = core_over(server.clone(), "handle").await;
        let shell =
            ShellModel::with_events(core.parts().0, core.parts().1, EventSettings::default());
        // Nothing watches: nothing to press.
        assert!(shell.inner.retry.lock().unwrap().is_none());
        shell.retry_now();
        let (tx, mut states) = tokio::sync::mpsc::unbounded_channel();
        let id = shell.watch(Arc::new(Watcher(tx)));
        until(&mut states, |s| s.connection != ShellConnection::Connecting).await;
        assert!(shell.inner.retry.lock().unwrap().is_some());
        shell.unwatch(id);
        tokio::time::timeout(HANG, async {
            while shell.inner.retry.lock().unwrap().is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the handle stayed");
    }

    #[tokio::test]
    async fn an_older_sessions_drop_leaves_a_newer_ones_handle() {
        let server = Arc::new(Server::default());
        let core = core_over(server.clone(), "older").await;
        let shell =
            ShellModel::with_events(core.parts().0, core.parts().1, EventSettings::default());
        let client = core.active_client().unwrap();
        let (first, second) = (
            EventStream::start(&shell.inner.core, client.clone()),
            EventStream::start(&shell.inner.core, client),
        );
        let older = Registered::new(&shell.inner, first.retry_handle());
        let newer = Registered::new(&shell.inner, second.retry_handle());
        drop(older);
        let held = shell.inner.retry.lock().unwrap().clone().unwrap();
        assert!(held.is(&second.retry_handle()));
        drop(newer);
        assert!(shell.inner.retry.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn retry_now_with_no_library_does_nothing() {
        let store = dir("none").to_string_lossy().into_owned();
        let core = tokio::task::spawn_blocking(move || {
            HoardCore::new(
                Arc::new(Server::default()),
                Arc::new(MemorySecretStore::new()),
                store,
                None,
                None,
            )
            .unwrap()
        })
        .await
        .unwrap();
        core.shell().retry_now();
        assert!(core.shell().inner.retry.lock().unwrap().is_none());
    }

    type Hook = Box<dyn FnOnce(&Scripted) + Send>;

    /// A server that reads everything, fails the first reads of `me`, and whose event
    /// stream the test feeds, and ends, by hand. Notes each read and when it was made.
    struct Scripted {
        me_failures: Mutex<usize>,
        /// Run once, inside the first failing read of `me`, before it answers.
        on_me_failure: Mutex<Option<Hook>>,
        /// The opens that fail before one succeeds.
        open_failures: Mutex<usize>,
        /// What the stream now open is fed through; none when it is closed.
        feed: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>,
        up: Arc<AtomicBool>,
        opens: Mutex<usize>,
        /// Each read of the library's name and of `me`, when, and whether the stream was
        /// open.
        reads: Mutex<Vec<(&'static str, tokio::time::Instant, bool)>>,
        read: tokio::sync::watch::Sender<usize>,
        /// How many times the stream's body was asked for its next chunk.
        asked: Arc<tokio::sync::watch::Sender<usize>>,
    }

    impl Scripted {
        fn new(me_failures: usize) -> Arc<Scripted> {
            Arc::new(Scripted {
                me_failures: Mutex::new(me_failures),
                on_me_failure: Mutex::default(),
                open_failures: Mutex::default(),
                feed: Mutex::default(),
                up: Arc::default(),
                opens: Mutex::default(),
                reads: Mutex::default(),
                read: tokio::sync::watch::channel(0).0,
                asked: Arc::new(tokio::sync::watch::channel(0).0),
            })
        }

        /// The stream gets `event`.
        fn push(&self, event: &str) {
            let feed = self.feed.lock().unwrap();
            let sender = feed.as_ref().expect("a stream is open");
            sender
                .send(format!("data: {event}\n\n").into_bytes())
                .unwrap();
        }

        /// The stream ends, as if the connection were lost.
        fn cut(&self) {
            self.feed.lock().unwrap().take();
        }

        fn at(&self, what: &str) -> Vec<(tokio::time::Instant, bool)> {
            let reads = self.reads.lock().unwrap();
            reads
                .iter()
                .filter(|(read, ..)| *read == what)
                .map(|(_, at, up)| (*at, *up))
                .collect()
        }

        /// Waits until the stream's body has been asked for a chunk `n` times: all but
        /// the last answered, their notices have reached the subscribers.
        async fn chunks_asked(&self, n: usize) {
            let mut asked = self.asked.subscribe();
            tokio::time::timeout(HANG, asked.wait_for(|asked| *asked >= n))
                .await
                .expect("the chunks were read")
                .unwrap();
        }

        /// Waits until `n` reads of `me` have been made.
        async fn me_reads(&self, n: usize) {
            let mut seen = self.read.subscribe();
            tokio::time::timeout(HANG, seen.wait_for(|_| self.at("me").len() >= n))
                .await
                .expect("the reads were made")
                .unwrap();
        }
    }

    struct Fed {
        feed: tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>>,
        up: Arc<AtomicBool>,
        asked: Arc<tokio::sync::watch::Sender<usize>>,
    }

    #[async_trait::async_trait]
    impl ResponseBody for Fed {
        async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
            self.asked.send_modify(|asked| *asked += 1);
            let chunk = self.feed.lock().await.recv().await;
            if chunk.is_none() {
                self.up.store(false, Ordering::SeqCst);
            }
            Ok(chunk)
        }

        fn release(&self) {}
    }

    #[async_trait::async_trait]
    impl HttpClient for Scripted {
        async fn send(&self, request: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
            let now = tokio::time::Instant::now();
            let up = self.up.load(Ordering::SeqCst);
            let (status, body) = match request.url.rsplit_once("/api/") {
                Some((_, "server-info")) => {
                    self.reads.lock().unwrap().push(("info", now, up));
                    (200, INFO)
                }
                Some((_, "me")) => {
                    self.reads.lock().unwrap().push(("me", now, up));
                    let failing = {
                        let mut failures = self.me_failures.lock().unwrap();
                        let failing = *failures > 0;
                        *failures = failures.saturating_sub(1);
                        failing
                    };
                    if failing {
                        let hook = self.on_me_failure.lock().unwrap().take();
                        if let Some(hook) = hook {
                            hook(self);
                        }
                    }
                    self.read.send_modify(|count| *count += 1);
                    if failing {
                        (500, r#"{"code":"internal","message":"no"}"#)
                    } else {
                        (200, ME)
                    }
                }
                Some((_, path)) if path.starts_with("places/inbox/items") => (
                    200,
                    r#"{"total":0,"offset":0,"sort":"added:desc","default_sort":"added:desc","until":null,"items":[]}"#,
                ),
                Some((_, path)) if path.starts_with("collections") => (
                    200,
                    r#"{"total":0,"offset":0,"until":null,"collections":[]}"#,
                ),
                _ => (404, r#"{"code":"not_found","message":"no"}"#),
            };
            Ok(HttpResponse {
                head: HttpResponseHead {
                    status,
                    headers: vec![HttpHeader::new("content-type", "application/json")],
                },
                body: body.as_bytes().to_vec(),
            })
        }

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            {
                let mut failures = self.open_failures.lock().unwrap();
                if *failures > 0 {
                    *failures -= 1;
                    return Err(HttpError::Connect {
                        detail: "refused".into(),
                    });
                }
            }
            *self.opens.lock().unwrap() += 1;
            let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
            *self.feed.lock().unwrap() = Some(sender);
            self.up.store(true, Ordering::SeqCst);
            Ok(OpenResponse {
                head: HttpResponseHead {
                    status: 200,
                    headers: vec![HttpHeader::new("content-type", "text/event-stream")],
                },
                body: Arc::new(Fed {
                    feed: tokio::sync::Mutex::new(receiver),
                    up: self.up.clone(),
                    asked: self.asked.clone(),
                }),
            })
        }
    }

    /// A shell session over `scripted` on a paused core, with the backoff `first` to
    /// `longest`; its states come through the channel, and the tasks are held until the
    /// test drops them.
    struct Running {
        states: tokio::sync::mpsc::UnboundedReceiver<ShellState>,
        _tasks: (Task, Task),
        // Keeps the library of the model's shared state.
        _held: Arc<HoardCore>,
    }

    async fn run(scripted: &Arc<Scripted>, first: u64, longest: u64) -> Running {
        run_over(scripted.clone(), first, longest).await
    }

    /// As [`run`], over any client.
    async fn run_over(client: Arc<dyn HttpClient>, first: u64, longest: u64) -> Running {
        // Only to have a `Shared` for the model's inner state.
        let held = core_over(Arc::new(Server::default()), "retry").await;
        let core = Arc::new(Core::paused());
        let settings = EventSettings {
            first_wait: Duration::from_millis(first),
            longest_wait: Duration::from_millis(longest),
        };
        let inner = Arc::new(Inner {
            core: core.clone(),
            shared: held.parts().1,
            data: Mutex::new(Data {
                view: ShellState::unread(Some(("lib".into(), "lib".into(), "ann".into()))),
                version: 1,
                key: Some(("lib".into(), 1)),
                collection_changes: 0,
                emptying: Emptying::new(),
            }),
            listeners: Listeners::default(),
            wake: Notify::new(),
            retry: Mutex::new(None),
            events: settings,
            handled: watch::channel(0).0,
        });
        let (tx, states) = tokio::sync::mpsc::unbounded_channel();
        inner.listeners.add(Arc::new(Watcher(tx)));
        let announcer = core.spawn(inner.clone().announce());
        inner.wake.notify_one();
        let session = core.spawn(session(
            inner.clone(),
            ApiClient::local(client),
            ("lib".into(), 1),
        ));
        Running {
            states,
            _tasks: (announcer, session),
            _held: held,
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[tokio::test]
    async fn the_waits_between_reads_are_the_streams_clamped_ones() {
        let core = core_over(Arc::new(Server::default()), "clamped").await;
        for (first, longest) in [
            (Duration::ZERO, Duration::ZERO),
            (Duration::MAX, Duration::MAX),
        ] {
            let settings = EventSettings {
                first_wait: first,
                longest_wait: longest,
            };
            let shell = ShellModel::with_events(core.parts().0, core.parts().1, settings);
            assert_eq!(shell.inner.events, settings.clamped());
        }
    }

    #[tokio::test]
    async fn a_failed_read_is_tried_again_after_the_streams_waits_and_only_it() {
        let scripted = Scripted::new(2);
        let mut running = run(&scripted, 20, 30).await;
        until(&mut running.states, |s| s.role.is_some()).await;

        let mes = scripted.at("me");
        assert_eq!(mes.len(), 3);
        // The first wait, then doubled up to the longest, which is 30 ms here.
        assert_eq!(mes[1].0 - mes[0].0, ms(20));
        assert_eq!(mes[2].0 - mes[1].0, ms(30));
        assert_eq!(
            scripted.at("info").len(),
            1,
            "only the failed read is read again"
        );
    }

    #[tokio::test]
    async fn the_wait_goes_back_to_the_first_after_a_round_that_succeeded() {
        let scripted = Scripted::new(2);
        let mut running = run(&scripted, 20, 80).await;
        until(&mut running.states, |s| s.role.is_some()).await;
        let mes = scripted.at("me");
        assert_eq!(mes[2].0 - mes[1].0, ms(40), "the wait doubled");

        // A later round fails once: its retry waits the first wait, not a third.
        *scripted.me_failures.lock().unwrap() = 1;
        scripted.push(r#"{"type":"me_changed","device":null}"#);
        scripted.me_reads(5).await;
        let mes = scripted.at("me");
        assert_eq!(mes[4].0 - mes[3].0, ms(20));
    }

    #[tokio::test]
    async fn a_connection_that_is_lost_cancels_the_pending_retry() {
        let scripted = Scripted::new(1);
        // The connection is cut while the failing read is out, and the stream stays
        // down for two attempts: the retry's wait ends well within that.
        *scripted.on_me_failure.lock().unwrap() = Some(Box::new(|scripted| {
            *scripted.open_failures.lock().unwrap() = 2;
            scripted.cut();
        }));
        let mut running = run(&scripted, 20, 20).await;
        until(&mut running.states, |s| s.role.is_some()).await;
        let mes = scripted.at("me");
        assert_eq!(mes.len(), 2, "{mes:?}");
        assert!(mes[1].1, "the retry was made while the stream was down");
        assert_eq!(*scripted.opens.lock().unwrap(), 2);
    }

    #[tokio::test]
    async fn a_notice_or_a_reset_during_the_wait_reads_at_once_and_replaces_it() {
        for event in [
            r#"{"type":"collections_changed","device":null}"#,
            r#"{"type":"reset"}"#,
        ] {
            let scripted = Scripted::new(1);
            // The notice is on its way while the failing read is out.
            *scripted.on_me_failure.lock().unwrap() =
                Some(Box::new(move |scripted| scripted.push(event)));
            let mut running = run(&scripted, 20, 20).await;
            until(&mut running.states, |s| s.role.is_some()).await;
            let mes = scripted.at("me");
            assert_eq!(mes.len(), 2, "{event}: {mes:?}");
            assert_eq!(mes[1].0 - mes[0].0, Duration::ZERO, "{event}");
        }
    }

    #[tokio::test]
    async fn notices_that_come_during_a_read_cost_one_read_more() {
        const NOTICE: &str =
            r#"{"type":"items_changed","items":[],"places":["inbox"],"device":null}"#;
        let scripted = Scripted::new(0);
        let gated = GatedClient::new(scripted.clone());
        let inbox = gated.hold(HttpMethod::Get, "places/inbox/items", At::Send);
        let collections = gated.hold(HttpMethod::Get, "collections", At::Send);
        collections.open();
        let mut running = run_over(gated.clone(), 20, 20).await;
        // The read at the connection.
        inbox.reached(1).await;
        inbox.release();
        until(&mut running.states, |s| s.collections.is_some()).await;

        scripted.push(NOTICE);
        inbox.reached(2).await;
        for _ in 0..30 {
            scripted.push(NOTICE);
        }
        // The first ask, and one after each of the 31 notices.
        scripted.chunks_asked(32).await;
        inbox.open();
        // A sentinel: what the notices call for is read before what comes after them.
        scripted.push(r#"{"type":"collections_changed","device":null}"#);
        collections.reached(2).await;
        let log = gated.log();
        let reads = log
            .iter()
            .filter(|line| line.ends_with("places/inbox/items"));
        assert_eq!(reads.count(), 3, "{log:?}");
    }

    #[tokio::test]
    async fn an_emptying_is_followed_and_let_go_at_a_reset_and_at_a_new_connection() {
        let progress = r#"{"type":"job","job":7,"kind":"purge","happened":{"state":"progress","done":3,"total":9}}"#;
        let running = TrashEmptying::Running {
            done: 3,
            total: Some(9),
        };
        let scripted = Scripted::new(0);
        let mut shell = run(&scripted, 20, 20).await;
        let states = &mut shell.states;
        until(states, |s| s.role.is_some()).await;
        scripted.push(progress);
        until(states, |s| s.emptying == running).await;
        scripted.push(r#"{"type":"reset"}"#);
        until(states, |s| s.emptying == TrashEmptying::No).await;
        scripted.push(progress);
        until(states, |s| s.emptying == running).await;
        scripted.cut();
        until(states, |s| s.emptying == TrashEmptying::No).await;
        assert_eq!(*scripted.opens.lock().unwrap(), 2);
    }
}
