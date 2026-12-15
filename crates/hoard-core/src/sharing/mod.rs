//! Sharing the bundled library: the network listener's switch and the add-a-device code
//! kept ready (docs/design/interaction.md, "Libraries and pairing"; docs/design/auth.md,
//! "Pairing"; docs/design/core.md, "Bindings").
//!
//! While at least one listener watches, one task on the core's runtime holds a share of
//! the library's event stream, the one its shell and grids share, and keeps one code: it
//! makes it while sharing is on, makes another when it runs out or the server says it was
//! used, and withdraws it when the last listener goes.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, Weak};
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hoard_api::{CodeStatus, ErrorCode, ServerEvent};
use tokio::sync::{Notify, watch};

use crate::api::{ApiClient, ClientError};
use crate::events::shared::Key;
use crate::events::{Connection, EventStream, Subscription, Update};
use crate::libraries::Shared;
use crate::listener::{ListenerError, Listeners};
use crate::runtime::{Core, Task};

mod records;

pub use records::{CodeView, SharingError, SharingFailure, SharingState};

/// Told the state when it is first watched and after each change, and which device used
/// the code. Called on a core thread, one call at a time, never with a lock of the
/// view-model held. A state may be skipped when changes come quickly, but an older one
/// never follows a newer; a device's name is told before the state that follows its use.
#[uniffi::export(foreign)]
pub trait SharingListener: Send + Sync {
    fn on_change(&self, state: SharingState) -> Result<(), ListenerError>;
    /// A device was added with the code shown: its name.
    fn on_device_added(&self, device_name: String) -> Result<(), ListenerError>;
}

struct Data {
    view: SharingState,
    /// The shown code's id, when `view.code` is `Ready`.
    code_id: Option<i64>,
    /// Counts the changes of `view`, from 1.
    version: u64,
    /// Counts the times the last listener left, so that a code made meanwhile is dropped.
    generation: u64,
    /// Counts the starts and ends of changes of the switch, so that a read of the switch
    /// begun before or during one does not undo it.
    switch: u64,
    /// Counts the calls of `set_sharing`, so that only the latest one's answer is kept.
    changes: u64,
    /// Whether a listener watches: a code is made only then.
    watched: bool,
    /// The codes this watch made that no use has been told of: a use of one that is no
    /// longer shown (it ran out, or was replaced) is still named.
    unclaimed: Vec<i64>,
}

struct Inner {
    client: ApiClient,
    data: Mutex<Data>,
    listeners: Listeners<dyn SharingListener>,
    /// Names of devices that used the code, not yet told.
    added: Mutex<VecDeque<String>>,
    /// Wakes the notifier.
    wake: Notify,
    /// Wakes the watching task: the state changed under it.
    poke: Notify,
    /// Held across each making, renewing or withdrawing of a code, so that two never
    /// run together.
    turn: tokio::sync::Mutex<()>,
}

/// Why a code is to be made.
enum Why {
    /// There is none and sharing is on.
    Missing,
    /// The code with this id ran out or was used.
    Renew(i64),
    /// The person asked for another.
    Replace,
}

impl Inner {
    fn new(client: ApiClient) -> Inner {
        Inner {
            client,
            data: Mutex::new(Data {
                view: SharingState::off(),
                code_id: None,
                version: 1,
                generation: 0,
                switch: 0,
                changes: 0,
                watched: false,
                unclaimed: Vec::new(),
            }),
            listeners: Listeners::default(),
            added: Mutex::new(VecDeque::new()),
            wake: Notify::new(),
            poke: Notify::new(),
            turn: tokio::sync::Mutex::new(()),
        }
    }

    fn generation(&self) -> u64 {
        self.data.lock().expect("sharing lock").generation
    }

    /// Whether the watch `generation` is still the one under way.
    fn current(&self, generation: u64) -> bool {
        self.generation() == generation
    }

    /// Changes the data; a change of the view is announced.
    fn update<R>(&self, change: impl FnOnce(&mut Data) -> R) -> R {
        let mut data = self.data.lock().expect("sharing lock");
        let before = data.view.clone();
        let result = change(&mut data);
        if data.view != before {
            data.version += 1;
            drop(data);
            self.wake.notify_one();
        }
        result
    }

    fn state(&self) -> SharingState {
        self.data.lock().expect("sharing lock").view.clone()
    }

    fn announce_use(&self, device_name: String) {
        self.added
            .lock()
            .expect("sharing lock")
            .push_back(device_name);
        self.wake.notify_one();
    }

    /// Tells the listeners, one call at a time, for as long as the model lives. When the
    /// last listener was dropped for an error, `model` stops watching as at the last
    /// `unwatch`.
    async fn announce(self: Arc<Self>, model: Weak<SharingModel>) {
        loop {
            self.wake.notified().await;
            let names: Vec<String> = self.added.lock().expect("sharing lock").drain(..).collect();
            for name in names {
                self.listeners
                    .notify_all(|listener| listener.on_device_added(name.clone()));
            }
            let (version, view) = {
                let data = self.data.lock().expect("sharing lock");
                (data.version, data.view.clone())
            };
            self.listeners
                .notify(version, |listener| listener.on_change(view.clone()));
            if self.listeners.is_empty()
                && let Some(model) = model.upgrade()
            {
                model.stop_if_unwatched();
            }
        }
    }

    /// Withdraws a code; a failure is ignored, since the code runs out anyway.
    async fn withdraw(&self, id: i64) {
        let _ = self.client.withdraw_code(id).await;
    }

    async fn make_code(&self, why: Why) {
        let _turn = self.turn.lock().await;
        let started = self.update(|data| {
            let due = data.watched
                && data.view.on
                && match why {
                    Why::Missing => data.view.code == CodeView::None,
                    Why::Renew(id) => data.code_id == Some(id),
                    Why::Replace => true,
                };
            if !due {
                return None;
            }
            data.view.code = CodeView::Making;
            Some((data.generation, data.code_id.take()))
        });
        let Some((generation, old)) = started else {
            return;
        };
        if let (Why::Replace, Some(old)) = (&why, old) {
            self.withdraw(old).await;
        }
        let made = self.client.device_code().await;
        let stale = self.update(|data| {
            let stale = data.generation != generation || !data.watched || !data.view.on;
            if data.generation == generation {
                match (&made, stale) {
                    (Ok(made), false) => {
                        data.view.code = CodeView::Ready {
                            link: made.link.clone(),
                            expires_at: made.expires_at,
                        };
                        data.code_id = Some(made.id);
                        data.unclaimed.push(made.id);
                    }
                    (Err(error), false) => {
                        data.view.code = CodeView::Failed {
                            detail: error.to_string(),
                        }
                    }
                    (_, true) => data.view.code = CodeView::None,
                }
            }
            stale
        });
        if let (Ok(made), true) = (made, stale) {
            self.update(|data| data.unclaimed.retain(|id| *id != made.id));
            self.withdraw(made.id).await;
        } else {
            // A code is Ready or Failed: wake the task, whose timer was set before.
            self.poke.notify_one();
        }
    }

    /// Drops the shown code, withdrawing it.
    async fn drop_code(&self) {
        let _turn = self.turn.lock().await;
        let id = self.update(|data| {
            data.view.code = CodeView::None;
            data.code_id.take()
        });
        if let Some(id) = id {
            self.withdraw(id).await;
        }
    }

    /// Makes the code sharing needs, or drops the one it no longer does.
    async fn reconcile(&self) {
        let (on, code) = {
            let data = self.data.lock().expect("sharing lock");
            (data.view.on, data.view.code.clone())
        };
        match (on, code) {
            (true, CodeView::None) => self.make_code(Why::Missing).await,
            (false, CodeView::None) => {}
            (false, _) => self.drop_code().await,
            (true, _) => {}
        }
    }

    /// When the shown code runs out: its id and the time left.
    fn expiry(&self) -> Option<(i64, Duration)> {
        let data = self.data.lock().expect("sharing lock");
        let (Some(id), CodeView::Ready { expires_at, .. }) = (data.code_id, &data.view.code) else {
            return None;
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        Some((id, Duration::from_millis((expires_at - now).max(0) as u64)))
    }

    /// Whether `id` is a code this watch made whose use is not yet told; it is told now.
    fn claim(&self, id: i64) -> bool {
        let mut data = self.data.lock().expect("sharing lock");
        let before = data.unclaimed.len();
        data.unclaimed.retain(|unclaimed| *unclaimed != id);
        data.unclaimed.len() != before
    }

    fn shown(&self) -> Option<i64> {
        self.data.lock().expect("sharing lock").code_id
    }

    /// Reads again what events may have missed: the switch and the shown code. A read of
    /// the switch begun before or during a change of it does not undo the change: it is
    /// read again. Stops once the watch `generation` is over.
    async fn resync(&self, generation: u64) {
        loop {
            let switch = self.data.lock().expect("sharing lock").switch;
            let Ok(sharing) = self.client.sharing().await else {
                break;
            };
            // `None` once the watch is over: its answer changes nothing.
            let applied = self.update(|data| {
                if data.generation != generation {
                    return None;
                }
                if data.switch != switch {
                    return Some(false);
                }
                data.view.on = sharing.on;
                data.view.addresses = sharing.addresses;
                if sharing.on {
                    data.view.failure = None;
                }
                Some(true)
            });
            match applied {
                None => return,
                Some(true) => break,
                Some(false) => {}
            }
        }
        let Some(id) = self.shown().filter(|_| self.current(generation)) else {
            return;
        };
        let state = self.client.code_state(id).await;
        if !self.current(generation) {
            return;
        }
        match state {
            Ok(state) => match state.state {
                CodeStatus::Used => {
                    // The server names the device with the use; a use with no name is
                    // claimed, and named to nobody.
                    if self.claim(id)
                        && let Some(name) = state.used_by
                    {
                        self.announce_use(name);
                    }
                    self.make_code(Why::Renew(id)).await;
                }
                CodeStatus::Expired => self.make_code(Why::Renew(id)).await,
                CodeStatus::Waiting | CodeStatus::Unknown => {}
            },
            Err(ClientError::Refused { status: 404, .. }) => self.make_code(Why::Renew(id)).await,
            Err(_) => {}
        }
    }

    async fn handle(&self, update: Update, generation: u64) {
        match update {
            Update::Event(ServerEvent::CodeUsed { code, used_by }) => {
                if self.claim(code) {
                    self.announce_use(used_by);
                }
                if self.shown() == Some(code) {
                    self.make_code(Why::Renew(code)).await;
                }
            }
            // Another device may have opened or closed the listener.
            Update::Event(ServerEvent::Reset | ServerEvent::SharingChanged { .. })
            | Update::Connection(Connection::Connected) => self.resync(generation).await,
            _ => {}
        }
    }
}

/// Held by a call of `set_sharing` until its answer is in: dropped before, as a call is
/// when its caller is cancelled, it ends `changing` if the call is still the latest. What
/// the server made of it, its `sharing_changed` has a watched model read.
struct Unanswered {
    inner: Arc<Inner>,
    mine: u64,
    answered: bool,
}

impl Drop for Unanswered {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        self.inner.update(|data| {
            data.switch += 1;
            if data.changes == self.mine {
                data.view.changing = false;
            }
        });
    }
}

/// What the watching task woke for.
enum Woke {
    Stop,
    Poked,
    Expired(i64),
    Update(Option<Update>),
}

/// The watching task of the watch `generation`: until told to stop, keeps the code and
/// reads the stream, holding its share of it. Once told to stop, or once its watch is
/// over, it does nothing more: a new watch has a task of its own.
async fn watching(
    inner: Arc<Inner>,
    (stream, updates): (Arc<EventStream>, Subscription),
    mut stop: watch::Receiver<bool>,
    generation: u64,
) {
    // Dropped when the stream ends for good, so that a stream that ended is not kept.
    let mut share = Some(stream);
    let stopped = |stop: &watch::Receiver<bool>| {
        *stop.borrow() || stop.has_changed().is_err() || !inner.current(generation)
    };
    let mut updates = Some(updates);
    loop {
        if stopped(&stop) {
            return;
        }
        inner.reconcile().await;
        let expiry = inner.expiry();
        let has_updates = updates.is_some();
        let woke = {
            let mut stopped = pin!(stop.changed());
            let mut poked = pin!(inner.poke.notified());
            #[allow(clippy::disallowed_methods, reason = "the pairing code's expiry")]
            let mut expires = pin!(tokio::time::sleep(
                expiry.map_or(Duration::ZERO, |(_, left)| left)
            ));
            let mut next = pin!(async { updates.as_mut().expect("guarded").next().await });
            // Without tokio's select, which the Android build does not have: poll in
            // this order, so that a stop wins.
            std::future::poll_fn(|cx| {
                if stopped.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Woke::Stop);
                }
                if poked.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Woke::Poked);
                }
                if let Some((id, _)) = expiry
                    && expires.as_mut().poll(cx).is_ready()
                {
                    return Poll::Ready(Woke::Expired(id));
                }
                if has_updates && let Poll::Ready(update) = next.as_mut().poll(cx) {
                    return Poll::Ready(Woke::Update(update));
                }
                Poll::Pending
            })
            .await
        };
        if matches!(woke, Woke::Stop) || stopped(&stop) {
            return;
        }
        match woke {
            Woke::Stop | Woke::Poked => {}
            Woke::Expired(id) => inner.make_code(Why::Renew(id)).await,
            Woke::Update(None) => {
                updates = None;
                drop(share.take());
            }
            Woke::Update(Some(update)) => inner.handle(update, generation).await,
        }
    }
}

/// The sharing view-model of the bundled library.
#[derive(uniffi::Object)]
pub struct SharingModel {
    // Stops the notifier when the model is dropped, before the runtime goes.
    _announcer: Task,
    core: Arc<Core>,
    inner: Arc<Inner>,
    /// The libraries' shared state, whose streams the watching task subscribes to.
    shared: Arc<Shared>,
    /// The bundled library and the device it is used as, the key of its stream.
    key: Key,
    /// Tells the watching task to stop; present while one runs. Held across a listener
    /// being added or removed, so that the task and the listeners agree.
    stop: Mutex<Option<watch::Sender<bool>>>,
}

impl SharingModel {
    pub(crate) fn new(
        core: Arc<Core>,
        client: ApiClient,
        shared: Arc<Shared>,
        key: Key,
    ) -> Arc<SharingModel> {
        let inner = Arc::new(Inner::new(client));
        Arc::new_cyclic(|model| SharingModel {
            _announcer: core.spawn(inner.clone().announce(model.clone())),
            core,
            inner,
            shared,
            key,
            stop: Mutex::new(None),
        })
    }

    /// Stops the watching if no listener is left: the event stream's share is dropped and
    /// the shown code withdrawn. Holds the stop's lock, so that the listeners and the
    /// task agree.
    fn stop_if_unwatched(&self) {
        let mut stop = self.stop.lock().expect("sharing lock");
        if !self.inner.listeners.is_empty() {
            return;
        }
        let Some(sender) = stop.take() else {
            return;
        };
        let _ = sender.send(true);
        let shown = self.inner.update(|data| {
            data.generation += 1;
            data.watched = false;
            data.unclaimed.clear();
            data.view.failure = None;
            data.view.code = CodeView::None;
            data.code_id.take()
        });
        if let Some(id) = shown {
            let inner = self.inner.clone();
            self.core
                .spawn_detached(async move { inner.withdraw(id).await });
        }
    }
}

#[uniffi::export]
impl SharingModel {
    pub fn state(&self) -> SharingState {
        self.inner.state()
    }

    /// Calls `listener` with the current state, then with each change. The first
    /// listener starts the watching: the state is read from the server and a code kept
    /// ready while sharing is on. The id stops it.
    pub fn watch(&self, listener: Arc<dyn SharingListener>) -> u64 {
        let mut stop = self.stop.lock().expect("sharing lock");
        let id = self.inner.listeners.add(listener);
        self.inner.wake.notify_one();
        self.inner.update(|data| data.watched = true);
        if stop.is_none() {
            let generation = self.inner.generation();
            let (sender, receiver) = watch::channel(false);
            let share = self.shared.streams.subscribe(
                &self.core,
                self.key.clone(),
                self.inner.client.clone(),
            );
            self.core
                .spawn_detached(watching(self.inner.clone(), share, receiver, generation));
            *stop = Some(sender);
        }
        id
    }

    /// The last listener to go, or to be dropped for an error, ends the watching task,
    /// which drops its share of the event stream, and withdraws the shown code.
    pub fn unwatch(&self, id: u64) {
        // Taken out under the stop's lock, as `watch` adds under it.
        let stop = self.stop.lock().expect("sharing lock");
        self.inner.listeners.remove(id);
        drop(stop);
        self.stop_if_unwatched();
    }

    /// Opens or closes the network listener. A refusal is in the state it returns:
    /// `failure`, with the switch as it was, or off for a port in use. Closing drops the
    /// code. Of calls that overlap, the latest one's answer is kept, and `changing` stays
    /// until it comes.
    pub async fn set_sharing(&self, on: bool) -> Result<SharingState, SharingError> {
        let inner = self.inner.clone();
        Ok(self
            .core
            .run(async move {
                let mine = inner.update(|data| {
                    data.switch += 1;
                    data.changes += 1;
                    data.view.changing = true;
                    data.changes
                });
                // Ends the change should the call be dropped before its answer.
                let mut unanswered = Unanswered {
                    inner: inner.clone(),
                    mine,
                    answered: false,
                };
                let answer = inner.client.change_sharing(on).await;
                unanswered.answered = true;
                let port = matches!(
                    answer,
                    Err(ClientError::Refused {
                        code: ErrorCode::PortInUse,
                        ..
                    })
                );
                // Only the latest call's answer is kept, and only it ends the change: it is
                // what was asked for last. Should the server have applied the calls in
                // another order, its `sharing_changed` has the switch read again.
                let kept = inner.update(|data| {
                    data.switch += 1;
                    if data.changes != mine {
                        return None;
                    }
                    data.view.changing = false;
                    match &answer {
                        Ok(sharing) => {
                            data.view.on = sharing.on;
                            data.view.addresses = sharing.addresses.clone();
                            data.view.failure = None;
                        }
                        Err(_) if port => {
                            data.view.on = false;
                            data.view.addresses.clear();
                            data.view.failure = Some(SharingFailure::PortInUse);
                        }
                        Err(error) => {
                            data.view.failure = Some(SharingFailure::Failed {
                                detail: error.to_string(),
                            });
                        }
                    }
                    answer.as_ref().ok().map(|sharing| sharing.on)
                });
                match kept {
                    Some(true) => inner.poke.notify_one(),
                    Some(false) => inner.drop_code().await,
                    None => {}
                }
                inner.state()
            })
            .await?)
    }

    /// Withdraws the shown code and shows another, while sharing is on.
    pub async fn new_code(&self) -> Result<SharingState, SharingError> {
        let inner = self.inner.clone();
        Ok(self
            .core
            .run(async move {
                inner.make_code(Why::Replace).await;
                inner.state()
            })
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::http::testing::{At, GatedClient};
    use crate::http::{
        HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead,
        OpenResponse, ResponseBody, StreamTimeouts,
    };

    /// An event stream's body that carries nothing, and stays open.
    struct Quiet;

    #[async_trait::async_trait]
    impl ResponseBody for Quiet {
        async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
            std::future::pending().await
        }

        fn release(&self) {}
    }

    /// A bundled server whose switch is on, whose code 4 was used with no name given, and
    /// which makes code 5 when asked; it notes each request. Its event stream opens and
    /// stays quiet.
    #[derive(Default)]
    struct Scripted {
        requests: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl HttpClient for Scripted {
        async fn send(&self, request: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
            let path = request
                .url
                .rsplit_once("/api/")
                .map_or("", |(_, path)| path)
                .to_owned();
            self.requests
                .lock()
                .unwrap()
                .push(format!("{} {path}", request.method.as_str()));
            let body = match path.as_str() {
                "sharing" => r#"{"on":true,"addresses":[]}"#,
                "codes/4" => {
                    r#"{"id":4,"kind":"device","expires_at":1,"state":"used","used_at":1,"used_by":null}"#
                }
                "me/codes" => {
                    r#"{"id":5,"code":"00000000000000000000000000000005","link":"hoard://pair?at=x&code=5","expires_at":9999999999999}"#
                }
                _ => panic!("not scripted: {path}"),
            };
            Ok(HttpResponse {
                head: HttpResponseHead {
                    status: 200,
                    headers: vec![HttpHeader::new("content-type", "application/json")],
                },
                body: body.as_bytes().to_vec(),
            })
        }

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            Ok(OpenResponse {
                head: HttpResponseHead {
                    status: 200,
                    headers: vec![HttpHeader::new("content-type", "text/event-stream")],
                },
                body: Arc::new(Quiet),
            })
        }
    }

    /// A body with nothing in it.
    struct Empty;

    #[async_trait::async_trait]
    impl ResponseBody for Empty {
        async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
            Ok(None)
        }

        fn release(&self) {}
    }

    /// A bundled server that refuses the event stream with a 401, and answers nothing else.
    struct Refusing;

    #[async_trait::async_trait]
    impl HttpClient for Refusing {
        async fn send(&self, _: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
            std::future::pending().await
        }

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            Ok(OpenResponse {
                head: HttpResponseHead {
                    status: 401,
                    headers: vec![HttpHeader::new("content-type", "application/json")],
                },
                body: Arc::new(Empty),
            })
        }
    }

    #[tokio::test]
    async fn a_watching_task_lets_go_of_a_stream_that_ended() {
        let client = ApiClient::local(Arc::new(Refusing));
        let inner = Arc::new(Inner::new(client.clone()));
        inner.update(|data| data.watched = true);
        let core = Core::new().unwrap();
        let stream = Arc::new(EventStream::start(&core, client));
        let held = Arc::downgrade(&stream);
        let updates = stream.subscribe();
        let (_stop, stopped) = watch::channel(false);
        let _task = core.run(watching(inner, (stream, updates), stopped, 0));
        // The stream is refused and ends; the task, still watching, lets it go.
        let started = std::time::Instant::now();
        while held.strong_count() > 0 {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the ended stream is still held"
            );
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that the last share was dropped"
            )]
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn a_watching_task_told_to_stop_does_nothing_more_though_its_read_was_out() {
        let scripted = Arc::new(Scripted::default());
        let gated = GatedClient::new(scripted.clone());
        // The read of the switch at the connection has its answer, on, and is held.
        let read = gated.hold(HttpMethod::Get, "/api/sharing", At::Answer);
        let client = ApiClient::local(gated);
        let inner = Arc::new(Inner::new(client.clone()));
        inner.update(|data| data.watched = true);
        let core = Core::new().unwrap();
        let stream = Arc::new(EventStream::start(&core, client));
        let updates = stream.subscribe();
        let (stop, stopped) = watch::channel(false);
        let task = core.run(watching(inner.clone(), (stream, updates), stopped, 0));
        read.reached(1).await;

        // Told to stop, and watched again at once, as an `unwatch` and a `watch` do: the
        // new watch is the next generation, and has a task of its own.
        stop.send(true).unwrap();
        inner.update(|data| data.generation += 1);
        let (before, version) = {
            let data = inner.data.lock().unwrap();
            (data.view.clone(), data.version)
        };
        read.release();
        // Sentinel: the task ends. Whatever it did after its read came back, it did
        // before it ended.
        tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .expect("the task ended")
            .unwrap();
        let data = inner.data.lock().unwrap();
        assert_eq!((&data.view, data.version), (&before, version));
        assert_eq!(*scripted.requests.lock().unwrap(), ["GET sharing"]);
    }

    #[tokio::test]
    async fn a_code_read_as_used_with_no_name_is_renewed_and_names_nobody() {
        let scripted = Arc::new(Scripted::default());
        let inner = Inner::new(ApiClient::local(scripted.clone()));
        inner.update(|data| {
            data.watched = true;
            data.view.on = true;
            data.view.code = CodeView::Ready {
                link: "hoard://pair?at=x&code=4".into(),
                expires_at: 9_999_999_999_999,
            };
            data.code_id = Some(4);
            data.unclaimed.push(4);
        });
        inner.resync(inner.generation()).await;
        assert!(inner.added.lock().unwrap().is_empty(), "nobody is named");
        let data = inner.data.lock().unwrap();
        // Claimed, and renewed.
        assert_eq!(data.unclaimed, [5]);
        assert_eq!(data.code_id, Some(5));
        assert_eq!(
            *scripted.requests.lock().unwrap(),
            ["GET sharing", "GET codes/4", "POST me/codes"]
        );
    }

    #[test]
    fn a_new_model_is_off_with_no_code() {
        assert_eq!(
            SharingState::off(),
            SharingState {
                on: false,
                changing: false,
                addresses: vec![],
                failure: None,
                code: CodeView::None,
            }
        );
    }
}
