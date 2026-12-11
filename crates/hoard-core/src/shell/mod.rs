//! The shell view-model: what the app's frame shows of the active library, and the
//! place last shown in each (docs/design/interaction.md, "The shell"; docs/design/core.md,
//! "Bindings").
//!
//! One model for the core's life follows the active library. While at least one listener
//! watches, one task on the core's runtime holds the active library's event stream and
//! reads what the shell shows at each (re)connection and `reset`, and the Inbox's count
//! at each notice that may change it. When the active library changes the stream is
//! dropped, the state starts over for the new library and a new stream is opened.

use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;

use hoard_api::{CollectionsQuery, GridQuery, NewCollection, Place as ApiPlace, ServerEvent};
use tokio::sync::{Notify, watch};

use crate::api::{ApiClient, ClientError, GridPlace};
use crate::events::{Connection, EventSettings, EventStream, RetryHandle, Subscription, Update};
use crate::kept::Kept;
use crate::libraries::{Active, LibraryRole, Shared};
use crate::listener::{ListenerError, Listeners};
use crate::runtime::{Core, Task};

mod records;

use records::checked_name;
pub use records::{
    Abilities, ConnectionEnd, LastShown, MakeCollectionError, NameProblem, Place, ShellCollection,
    ShellCollectionKind, ShellConnection, ShellError, ShellState,
};

/// The most collections one request asks for.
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
    /// The backoff of the streams the sessions open; a test sets a long one.
    events: EventSettings,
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
        if data.view != view {
            data.view = view;
            data.version += 1;
            drop(data);
            self.wake.notify_one();
        }
    }

    /// Reads what a (re)connection or `reset` may have missed. A fetch that fails keeps
    /// what was known.
    async fn reload(&self, client: &ApiClient, key: &Key) {
        if let Ok(info) = client.server_info().await {
            self.update(|view| {
                view.name = info.library_name;
                view.server_version = Some(info.server_version);
            });
        }
        if let Ok(me) = client.me().await {
            let role = LibraryRole::from(me.user.role);
            self.update(|view| {
                view.user_name = me.user.name;
                view.role = Some(role);
                view.abilities = Abilities::of(&me.capabilities);
            });
            self.shared.note_role(key, role);
        }
        self.read_inbox(client).await;
        let changes = self.collection_changes();
        if let Ok(collections) = top_level_collections(client).await {
            self.set_collections(None, changes, collections);
        }
    }

    async fn read_inbox(&self, client: &ApiClient) {
        let query = GridQuery {
            offset: 0,
            limit: 1,
            sort: None,
            until: None,
        };
        if let Ok(range) = client.grid(GridPlace::Inbox, query).await {
            self.update(|view| view.inbox_count = Some(range.total));
        }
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

/// What the stream's task still has to read.
#[derive(Default)]
struct Todo {
    reload: bool,
    inbox: bool,
}

impl Todo {
    fn any(&self) -> bool {
        self.reload || self.inbox
    }
}

/// The next update if one is ready; `None` if it would wait.
async fn ready(updates: &mut Subscription) -> Option<Option<Update>> {
    let mut next = pin!(updates.next());
    std::future::poll_fn(|cx| match next.as_mut().poll(cx) {
        Poll::Ready(update) => Poll::Ready(Some(update)),
        Poll::Pending => Poll::Ready(None),
    })
    .await
}

/// Holds `client`'s event stream and keeps the state read, until dropped. Every update
/// that is ready is taken before anything is read, so that a burst of notices costs one
/// read in flight and one after it.
async fn session(inner: Arc<Inner>, client: ApiClient, key: Key) {
    let stream = EventStream::start_with(&inner.core, client.clone(), inner.events);
    let registered = Registered::new(&inner, stream.retry_handle());
    let mut updates = stream.subscribe();
    let mut todo = Todo::default();
    loop {
        let next = if todo.any() {
            ready(&mut updates).await
        } else {
            Some(updates.next().await)
        };
        match next {
            // The stream ended, for good: what is known stays as it is.
            Some(None) => break,
            Some(Some(Update::Connection(connection))) => {
                let connected = connection == Connection::Connected;
                inner.update(|view| view.connection = connection.into());
                todo.reload |= connected;
            }
            Some(Some(Update::Event(ServerEvent::Reset))) => todo.reload = true,
            Some(Some(Update::Event(ServerEvent::ItemsChanged { places, .. }))) => {
                todo.inbox |= places
                    .iter()
                    .any(|place| matches!(place, ApiPlace::Inbox | ApiPlace::Unknown));
            }
            Some(Some(Update::Event(_))) => {}
            None => {
                // Nothing more is waiting, and something is to be read.
                if todo.reload {
                    todo = Todo::default();
                    inner.reload(&client, &key).await;
                } else {
                    todo.inbox = false;
                    inner.read_inbox(&client).await;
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

    fn with_events(core: Arc<Core>, shared: Arc<Shared>, events: EventSettings) -> Arc<ShellModel> {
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
            }),
            listeners: Listeners::default(),
            wake: Notify::new(),
            retry: Mutex::new(None),
            events,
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
    /// as the server checks it, before anything is sent. A top-level collection made is
    /// in the state, at the end, before this answers.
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
                let made = client
                    .make_collection(NewCollection {
                        name,
                        parent: parent.map(hoard_api::CollectionId),
                        smart: None,
                    })
                    .await?;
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
    use crate::http::{
        HttpClient, HttpError, HttpHeader, HttpRequest, HttpResponse, HttpResponseHead,
        OpenResponse, ResponseBody, StreamTimeouts,
    };
    use crate::libraries::HoardCore;
    use crate::secrets::MemorySecretStore;

    const ME: &str = r#"{"user":{"id":1,"name":"ann","role":"admin","sensitive_granted":false,"owner":true,"created_at":1},"device":{"id":2,"user_id":1,"name":"Phone","local":true,"shows_sensitive":false,"created_at":1,"last_seen_at":null},"capabilities":[],"sees_sensitive":false}"#;
    const INFO: &str = r#"{"api_version":1,"server_version":"9","library_name":"lounge"}"#;

    /// A bundled library's server: answers who and what it is, refuses the rest, and
    /// opens the event stream only once `up` is set.
    #[derive(Default)]
    struct Server {
        up: AtomicBool,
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
            if !self.up.load(Ordering::SeqCst) {
                return Err(HttpError::Connect {
                    detail: "refused".into(),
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
        tokio::time::timeout(Duration::from_secs(10), async {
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
        tokio::time::timeout(Duration::from_secs(10), async {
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
            )
            .unwrap()
        })
        .await
        .unwrap();
        core.shell().retry_now();
        assert!(core.shell().inner.retry.lock().unwrap().is_none());
    }
}
