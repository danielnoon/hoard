//! The core's reader of the server's event stream (docs/design/core.md, "Listeners";
//! docs/design/server.md, "Events").
//!
//! One [`EventStream`] per library keeps `GET /api/events` open on the core's runtime:
//! it parses the server-sent events, resumes with `Last-Event-ID` after any drop,
//! reconnects with backoff, and gives every [`Subscription`] the events and the
//! connection's state.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use hoard_api::ServerEvent;
use tokio::sync::futures::Notified;
use tokio::sync::{Notify, broadcast, watch};

use crate::addresses::is_https;
use crate::api::{ApiClient, ClientError};
use crate::backoff::{Jitter, LONGEST_WAIT, SHORTEST_FIRST_WAIT};
use crate::http::{Body, HttpError};
use crate::route::Passed;
use crate::runtime::{Core, Task};

pub mod parser;
pub(crate) mod shared;

use parser::SseParser;

/// How long the stream's open waits for the response head.
pub const EVENTS_HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a read of the stream waits for a byte: three of the server's keep-alives.
pub const EVENTS_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

/// Updates a slow subscriber may be behind by before it is told it missed some.
const CHANNEL_CAPACITY: usize = 256;

/// The backoff between attempts to open the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSettings {
    /// The wait after the first failure, and again after a stream that stayed open for
    /// the longest wait.
    pub first_wait: Duration,
    /// The longest wait; each failure in a row doubles the wait up to this.
    pub longest_wait: Duration,
}

impl EventSettings {
    /// The settings a stream runs with: the first wait at least 10 ms, the longest at
    /// least the first, and neither more than one hour, so that doubling and jitter
    /// cannot overflow.
    pub(crate) fn clamped(self) -> EventSettings {
        let first_wait = self.first_wait.clamp(SHORTEST_FIRST_WAIT, LONGEST_WAIT);
        EventSettings {
            first_wait,
            longest_wait: self.longest_wait.clamp(first_wait, LONGEST_WAIT),
        }
    }

    /// The wait that follows `wait` when another try fails: double it, up to the longest.
    pub(crate) fn after(&self, wait: Duration) -> Duration {
        wait.saturating_mul(2).min(self.longest_wait)
    }
}

impl Default for EventSettings {
    fn default() -> Self {
        EventSettings {
            first_wait: Duration::from_secs(1),
            longest_wait: Duration::from_secs(30),
        }
    }
}

/// The state of the stream's connection to the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    /// The first attempt is under way; or the server answered another request while the
    /// stream was `Retrying`, so it is reachable and the stream is not open yet.
    Connecting,
    Connected,
    /// The stream was lost, or could not be opened, or was refused with a 4xx other than
    /// 401; another attempt comes after the wait.
    Retrying {
        error: ClientError,
        next_attempt_in: Duration,
    },
    /// The server no longer knows this device (a 401), and there is no other address to try.
    /// No further attempt is made.
    Ended {
        error: ClientError,
    },
    /// A library with addresses to choose among no longer knows this device (a 401). The
    /// next attempt is made when the network changes: another machine may have said so.
    Unpaired {
        error: ClientError,
    },
}

/// What a subscriber receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    Event(ServerEvent),
    Connection(Connection),
}

/// A test's step the moment `Retrying` is published.
#[cfg(test)]
type Hook = Box<dyn Fn(&Shared) + Send + Sync>;

struct Shared {
    /// Weak, so that the channel closes when the stream's task ends, and with it every
    /// subscription.
    updates: broadcast::WeakSender<Update>,
    /// The latest connection state. Held while publishing and while subscribing, so a
    /// subscriber's first update and the updates after it leave no gap.
    connection: Mutex<Connection>,
    /// Wakes the stream's task while it waits out a backoff. `notify_waiters` stores no
    /// permit, so a wake with no wait under way leaves nothing behind.
    retry: Notify,
    /// Wakes it too, when a request other than the stream's was answered, if the wait may
    /// be cut short by that.
    answer: Notify,
    /// Counts the answers to other requests, so that an attempt that fails knows whether
    /// one came while it was made.
    answers: AtomicU64,
    /// What a test does the moment `Retrying` is published.
    #[cfg(test)]
    after_retrying: Option<Hook>,
}

impl Shared {
    fn latest(&self) -> Connection {
        self.connection.lock().expect("connection lock").clone()
    }

    /// Another request was answered. By the address in use, the server is reachable,
    /// whatever the stream last found; by another, only a new attempt can tell. A stream
    /// that was refused was refused by a server that answers, so it learns nothing.
    fn answered(&self, in_use: bool) {
        let mut latest = self.connection.lock().expect("connection lock");
        self.answers.fetch_add(1, Ordering::SeqCst);
        if in_use
            && matches!(&*latest, Connection::Retrying { error, .. } if !refused_otherwise(error))
        {
            *latest = Connection::Connecting;
            if let Some(updates) = self.updates.upgrade() {
                let _ = updates.send(Update::Connection(Connection::Connecting));
            }
        }
        self.answer.notify_waiters();
    }
}

/// What the stream's task publishes with. Holds the channel's only sender.
struct Publisher {
    shared: Arc<Shared>,
    updates: broadcast::Sender<Update>,
}

impl Publisher {
    fn set_connection(&self, connection: Connection) {
        let mut latest = self.shared.connection.lock().expect("connection lock");
        *latest = connection.clone();
        // No subscriber is not a failure.
        let _ = self.updates.send(Update::Connection(connection));
    }

    /// Publishes `Retrying`, unless `answers` is given and the server answered since it
    /// was that many; whether it did. The count is read under the lock it changes under,
    /// so no answer falls between the two.
    fn set_retrying(&self, retrying: Connection, answers: Option<u64>) -> bool {
        let mut latest = self.shared.connection.lock().expect("connection lock");
        if answers.is_some_and(|seen| seen != self.shared.answers.load(Ordering::SeqCst)) {
            return false;
        }
        *latest = retrying.clone();
        let _ = self.updates.send(Update::Connection(retrying));
        true
    }

    fn send_event(&self, event: ServerEvent) {
        let _ = self.updates.send(Update::Event(event));
    }
}

/// The event stream of one library. Dropping it closes the connection and stops the task.
pub struct EventStream {
    shared: Arc<Shared>,
    _task: Task,
}

impl EventStream {
    /// Starts the stream on `core`'s runtime with the default backoff.
    pub fn start(core: &Core, client: ApiClient) -> EventStream {
        EventStream::start_with(core, client, EventSettings::default())
    }

    pub fn start_with(core: &Core, client: ApiClient, settings: EventSettings) -> EventStream {
        EventStream::start_inner(core, client, settings, |_| {})
    }

    fn start_inner(
        core: &Core,
        client: ApiClient,
        settings: EventSettings,
        #[allow(unused_variables)] hook: impl FnOnce(&mut Shared),
    ) -> EventStream {
        let settings = settings.clamped();
        let (updates, _) = broadcast::channel(CHANNEL_CAPACITY);
        let mut shared = Shared {
            updates: updates.downgrade(),
            connection: Mutex::new(Connection::Connecting),
            retry: Notify::new(),
            answer: Notify::new(),
            answers: AtomicU64::new(0),
            #[cfg(test)]
            after_retrying: None,
        };
        hook(&mut shared);
        let shared = Arc::new(shared);
        let task = core.spawn(run(
            client,
            settings,
            Publisher {
                shared: shared.clone(),
                updates,
            },
        ));
        EventStream {
            shared,
            _task: task,
        }
    }

    /// Ends the backoff the stream is waiting out, if it is, and so starts the next
    /// attempt at once. While the stream is connected, connecting, unpaired or ended it
    /// does nothing, and cannot shorten a later backoff.
    #[cfg(test)]
    pub(crate) fn retry_now(&self) {
        self.shared.retry.notify_waiters();
    }

    /// Told that the server answered a request other than the stream's own. While the
    /// stream is `Retrying` it becomes `Connecting` at once, and the next attempt is made
    /// without waiting. Until a wait has not been cut short this way, or a stream has
    /// stayed open, later answers do less: after an attempt that did not open, the wait is
    /// cut to the first wait; after a stream that opened and dropped it runs on, so that a
    /// server that answers requests and drops the stream is still backed off from. An
    /// answer from an address of the library that is not the one `in_use` hurries the next
    /// attempt alike, and leaves the state as it is. A stream that waits because it was
    /// [refused](refused_otherwise) waits on.
    pub(crate) fn answered(&self, in_use: bool) {
        self.shared.answered(in_use);
    }

    /// A handle that does what [`EventStream::retry_now`] does, for a holder that does
    /// not own the stream.
    pub(crate) fn retry_handle(&self) -> RetryHandle {
        RetryHandle(self.shared.clone())
    }

    /// Starts the stream with `hook` run the moment `Retrying` is published.
    #[cfg(test)]
    fn start_hooked(
        core: &Core,
        client: ApiClient,
        settings: EventSettings,
        hook: impl Fn(&Shared) + Send + Sync + 'static,
    ) -> EventStream {
        EventStream::start_inner(core, client, settings, |shared| {
            shared.after_retrying = Some(Box::new(hook));
        })
    }

    /// The latest state of the connection.
    pub fn connection(&self) -> Connection {
        self.shared.latest()
    }

    pub fn subscribe(&self) -> Subscription {
        let latest = self.shared.connection.lock().expect("connection lock");
        // Once the task has ended there is no sender, and the subscription gives the last
        // state and ends.
        let receiver = match self.shared.updates.upgrade() {
            Some(updates) => updates.subscribe(),
            None => broadcast::channel(1).1,
        };
        Subscription {
            first: Some(Update::Connection(latest.clone())),
            receiver,
            shared: self.shared.clone(),
            catch_up: false,
            done: false,
        }
    }
}

impl std::fmt::Debug for EventStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventStream")
            .field("connection", &self.shared.latest())
            .finish_non_exhaustive()
    }
}

/// Wakes a stream's backoff; see [`EventStream::retry_now`].
#[derive(Clone)]
pub(crate) struct RetryHandle(Arc<Shared>);

impl RetryHandle {
    pub(crate) fn retry_now(&self) {
        self.0.retry.notify_waiters();
    }

    pub(crate) fn is(&self, other: &RetryHandle) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// One subscriber's view of an [`EventStream`].
pub struct Subscription {
    first: Option<Update>,
    receiver: broadcast::Receiver<Update>,
    shared: Arc<Shared>,
    /// The subscriber fell behind, so a connection update may be lost: the latest state
    /// comes next.
    catch_up: bool,
    done: bool,
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription")
            .field("first", &self.first)
            .field("catch_up", &self.catch_up)
            .field("done", &self.done)
            .finish_non_exhaustive()
    }
}

impl Subscription {
    /// The next update. The first is the connection's state when subscribing. A
    /// subscriber that fell behind gets `ServerEvent::Reset` in place of what it missed.
    /// `None` once the stream has ended, or its `EventStream` was dropped or its task
    /// stopped, and every update was read.
    pub async fn next(&mut self) -> Option<Update> {
        if self.done {
            return None;
        }
        let update = match self.first.take() {
            Some(update) => update,
            None => self.receive().await?,
        };
        if matches!(update, Update::Connection(Connection::Ended { .. })) {
            self.done = true;
        }
        Some(update)
    }

    /// The next update if one is already waiting, without waiting for more; `None` when
    /// none is, or the stream has ended. Gives what [`Subscription::next`] would.
    pub(crate) fn try_next(&mut self) -> Option<Update> {
        if self.done {
            return None;
        }
        let update = match self.first.take() {
            Some(update) => update,
            None if std::mem::take(&mut self.catch_up) => Update::Connection(self.shared.latest()),
            None => match self.receiver.try_recv() {
                Ok(update) => update,
                Err(broadcast::error::TryRecvError::Lagged(_)) => {
                    self.catch_up = true;
                    Update::Event(ServerEvent::Reset)
                }
                Err(_) => return None,
            },
        };
        if matches!(update, Update::Connection(Connection::Ended { .. })) {
            self.done = true;
        }
        Some(update)
    }

    async fn receive(&mut self) -> Option<Update> {
        if std::mem::take(&mut self.catch_up) {
            return Some(Update::Connection(self.shared.latest()));
        }
        match self.receiver.recv().await {
            Ok(update) => Some(update),
            Err(broadcast::error::RecvError::Lagged(_)) => {
                self.catch_up = true;
                Some(Update::Event(ServerEvent::Reset))
            }
            Err(broadcast::error::RecvError::Closed) => None,
        }
    }
}

/// The stream's task: open, read, and open again until the server no longer knows the device.
async fn run(client: ApiClient, settings: EventSettings, shared: Publisher) {
    let mut last_id: Option<String> = None;
    let mut wait = settings.first_wait;
    let mut jitter = Jitter::new();
    // Whether an answer to another request may cut the next wait short.
    let mut may_hurry = true;
    // Whether the stream was refused, other than with a 401, since it was last open: the
    // address has been chosen again since.
    let mut refused = false;
    let mut network = client.route().map(|route| route.watch_network());
    let mut networks = network.as_ref().map(|network| *network.borrow());
    loop {
        let answers = shared.shared.answers.load(Ordering::SeqCst);
        // A change of network from here on, during the attempt too, is told to the wait
        // after it. One before it, whatever it ended or came during, starts the backoff
        // over: what failed on the last network says nothing of this one.
        let changes = network.as_mut().map(|network| *network.borrow_and_update());
        if changes != networks {
            networks = changes;
            wait = settings.first_wait;
            may_hurry = true;
        }
        let mut did_open = false;
        // Whether the stream opened and was then lost, but for want of an address.
        let mut dropped = false;
        let (opened, passed) = client.open_events(last_id.as_deref()).await;
        // One whose address was given up while it opened, with no other found, is not open.
        let given_up = client
            .route()
            .zip(passed.as_ref())
            .and_then(|(route, passed)| route.failed_since(passed.epoch));
        let opened = opened.and_then(|body| given_up.map_or(Ok(body), Err));
        let error = match opened {
            Ok(mut body) => {
                refused = false;
                shared.set_connection(Connection::Connected);
                did_open = true;
                let opened = tokio::time::Instant::now();
                let stopped = {
                    let mut read = pin!(read(&mut body, &mut last_id, &shared));
                    let mut gone = pin!(gone(&client, passed.as_ref()));
                    std::future::poll_fn(|cx| match gone.as_mut().poll(cx) {
                        Poll::Ready(Gone::Elsewhere) => Poll::Ready(None),
                        // The library is not to be reached where the stream is open.
                        Poll::Ready(Gone::NoAddress(error)) => Poll::Ready(Some(error)),
                        Poll::Pending => read.as_mut().poll(cx).map(|error| {
                            dropped = true;
                            Some(error)
                        }),
                    })
                    .await
                };
                let Some(error) = stopped else {
                    // Another address is in use: the stream is opened there.
                    continue;
                };
                if let (Some(route), Some(passed)) = (client.route(), &passed)
                    && matches!(error, ClientError::Http(HttpError::Timeout { .. }))
                {
                    route.doubt(passed.epoch);
                }
                // A server that accepts and drops at once keeps being backed off from:
                // the wait starts over only for a stream that stayed open.
                if opened.elapsed() >= settings.longest_wait {
                    wait = settings.first_wait;
                    may_hurry = true;
                }
                error
            }
            Err(error) => error,
        };
        if let Some(network) = &mut network
            && is_revoked(&error)
        {
            shared.set_connection(Connection::Unpaired { error });
            // The route, and what it is told by, lives as long as the client.
            let _ = network.changed().await;
            continue;
        }
        if is_revoked(&error) {
            shared.set_connection(Connection::Ended { error });
            return;
        }
        let was_refused = refused_otherwise(&error);
        if let (Some(route), Some(passed)) = (client.route(), &passed)
            && was_refused
            && !is_https(&passed.address)
            && !refused
        {
            // Another machine may have said so: it is believed from the address chosen now.
            refused = true;
            route.doubt(passed.epoch);
            continue;
        }
        let next_attempt_in = jitter.apply(wait);
        // Registered before `Retrying` is published, so a press or an answer made on
        // seeing it is not lost.
        let mut retry = pin!(shared.shared.retry.notified());
        retry.as_mut().enable();
        let mut answer = pin!(shared.shared.answer.notified());
        answer.as_mut().enable();
        let published = shared.set_retrying(
            Connection::Retrying {
                error,
                next_attempt_in,
            },
            (!did_open && may_hurry && !was_refused).then_some(answers),
        );
        if !published {
            // The server answered while this attempt was failing: the attempt says nothing
            // of the server as it is now (one begun while a phone had no network fails
            // seconds after it is back), so another is made at once.
            may_hurry = false;
            continue;
        }
        #[cfg(test)]
        if let Some(hook) = &shared.shared.after_retrying {
            hook(&shared.shared);
        }
        // An answer clears `Retrying`, which only a failed attempt brings back should the
        // server go again, so that attempt must not be far off; but every reconnection
        // reads everything again, so a stream that opens and drops is not hurried twice. One
        // closed because no address passed was not dropped by a server.
        // One that was refused is not hurried at all: the server was answering then.
        let not_before = match (may_hurry, dropped) {
            _ if was_refused => None,
            (true, _) => Some(Duration::ZERO),
            (false, false) => Some(settings.first_wait),
            (false, true) => None,
        };
        let answer = not_before.map(|not_before| (answer, not_before));
        may_hurry = !wait_or_retry(retry, network.as_mut(), answer, next_attempt_in).await;
        wait = settings.after(wait);
    }
}

/// Whether the server no longer knows the device.
fn is_revoked(error: &ClientError) -> bool {
    matches!(error, ClientError::Refused { status: 401, .. })
}

/// Whether the stream was refused with a 4xx that neither says that the device is revoked
/// (401) nor asks for another try (408 and 429): by the library, or by something in front of
/// it, such as a proxy. It is tried again all the same.
pub(crate) fn refused_otherwise(error: &ClientError) -> bool {
    matches!(error, ClientError::Refused { status, .. }
        if (400..500).contains(status) && !matches!(status, 401 | 408 | 429))
}

/// What takes an open stream away from the address it was opened at.
#[derive(Debug)]
pub(crate) enum Gone {
    /// Another address is in use.
    Elsewhere,
    /// No address passed at a later choice, for this reason.
    NoAddress(ClientError),
}

/// Completes once a choice later than the one the stream was opened at, `opened_at`, gave
/// another address or none; never for a client with one address. It compares the choices'
/// numbers with the values held, since a choice may end before this is first polled, and an
/// earlier one be told of after the stream was opened.
pub(crate) async fn gone(client: &ApiClient, opened_at: Option<&Passed>) -> Gone {
    let (Some(route), Some(opened_at)) = (client.route(), opened_at) else {
        return std::future::pending().await;
    };
    let (mut chosen, mut failed) = (route.watch(), route.watch_failed());
    // The route, and so what is waited on, lives as long as the client.
    let mut elsewhere = pin!(chosen.wait_for(|chosen| {
        chosen.as_ref().is_some_and(|chosen| {
            chosen.epoch > opened_at.epoch && chosen.address != opened_at.address
        })
    }));
    let mut no_address = pin!(failed.wait_for(|failed| {
        failed
            .as_ref()
            .is_some_and(|failed| failed.epoch > opened_at.epoch)
    }));
    std::future::poll_fn(|cx| {
        if elsewhere.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Gone::Elsewhere);
        }
        if let Poll::Ready(Ok(failed)) = no_address.as_mut().poll(cx)
            && let Some(failed) = &*failed
        {
            return Poll::Ready(Gone::NoAddress(failed.error.clone()));
        }
        Poll::Pending
    })
    .await
}

/// Waits `wait`, or until `retry_now` is called or the network changed, or, when `answer`
/// is given, until it has come and its duration has passed; whether it was the answer that
/// ended the wait. Not tokio's `select!`, which the Android build leaves out.
async fn wait_or_retry(
    mut retry: Pin<&mut Notified<'_>>,
    network: Option<&mut watch::Receiver<u64>>,
    answer: Option<(Pin<&mut Notified<'_>>, Duration)>,
    wait: Duration,
) -> bool {
    #[allow(
        clippy::disallowed_methods,
        reason = "the event stream's backoff before it retries"
    )]
    let mut slept = pin!(tokio::time::sleep(wait));
    let mut changed = pin!(async move {
        if let Some(network) = network
            && network.changed().await.is_ok()
        {
            return;
        }
        std::future::pending().await
    });
    let mut hurried = pin!(async move {
        let Some((answer, not_before)) = answer else {
            return std::future::pending().await;
        };
        let began = tokio::time::Instant::now();
        answer.await;
        #[allow(
            clippy::disallowed_methods,
            reason = "the shortest wait an answer may leave, part of the backoff"
        )]
        tokio::time::sleep_until(began + not_before).await;
    });
    std::future::poll_fn(|cx| {
        if slept.as_mut().poll(cx).is_ready()
            || retry.as_mut().poll(cx).is_ready()
            || changed.as_mut().poll(cx).is_ready()
        {
            Poll::Ready(false)
        } else if hurried.as_mut().poll(cx).is_ready() {
            Poll::Ready(true)
        } else {
            Poll::Pending
        }
    })
    .await
}

/// Reads the body to its end or failure, sending the events and keeping `last_id`.
/// Returns why it stopped.
async fn read(body: &mut Body, last_id: &mut Option<String>, shared: &Publisher) -> ClientError {
    let mut parser = SseParser::resuming(last_id.as_deref());
    loop {
        match body.next_chunk().await {
            Ok(Some(chunk)) => {
                let events = match parser.push(&chunk) {
                    Ok(events) => events,
                    // The connection is dropped and the next resumes from the last ID
                    // kept, which is the last one a whole chunk was read for.
                    Err(error) => {
                        return ClientError::Http(HttpError::ConnectionLost {
                            detail: error.to_string(),
                        });
                    }
                };
                for event in events {
                    // An event this build cannot read is skipped; its ID still counts.
                    if let Ok(event) = serde_json::from_str::<ServerEvent>(&event.data) {
                        shared.send_event(event);
                    }
                }
                *last_id = parser.last_id().map(str::to_owned);
            }
            Ok(None) => {
                return ClientError::Http(HttpError::ConnectionLost {
                    detail: "the server ended the stream".to_owned(),
                });
            }
            Err(error) => return ClientError::Http(error),
        }
    }
}

#[cfg(test)]
mod tests;
