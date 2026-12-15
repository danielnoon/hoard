//! The core's reader of the server's event stream (docs/design/core.md, "Listeners";
//! docs/design/server.md, "Events").
//!
//! One [`EventStream`] per library keeps `GET /api/events` open on the core's runtime:
//! it parses the server-sent events, resumes with `Last-Event-ID` after any drop,
//! reconnects with backoff, and gives every [`Subscription`] the events and the
//! connection's state.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use hoard_api::ServerEvent;
use tokio::sync::futures::Notified;
use tokio::sync::{Notify, broadcast};

use crate::api::{ApiClient, ClientError};
use crate::backoff::Jitter;
use crate::http::{Body, HttpError};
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

/// The shortest first wait: a wait of nothing would retry in a tight loop.
const SHORTEST_FIRST_WAIT: Duration = Duration::from_millis(10);
/// The longest wait there may be.
const LONGEST_WAIT: Duration = Duration::from_secs(3600);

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
    /// The first attempt is under way.
    Connecting,
    Connected,
    /// The stream was lost or could not be opened; another attempt comes after the wait.
    Retrying {
        error: ClientError,
        next_attempt_in: Duration,
    },
    /// The server refused the stream with a 4xx other than 408 and 429, such as 401 for
    /// a revoked device. No further attempt is made.
    Ended {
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
type Hook = Box<dyn Fn(&Notify) + Send + Sync>;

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
    /// What a test does the moment `Retrying` is published.
    #[cfg(test)]
    after_retrying: Option<Hook>,
}

impl Shared {
    fn latest(&self) -> Connection {
        self.connection.lock().expect("connection lock").clone()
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
    /// attempt at once. While the stream is connected, connecting or ended it does
    /// nothing, and cannot shorten a later backoff.
    #[cfg(test)]
    pub(crate) fn retry_now(&self) {
        self.shared.retry.notify_waiters();
    }

    /// A handle that does what [`EventStream::retry_now`] does, for a holder that does
    /// not own the stream.
    pub(crate) fn retry_handle(&self) -> RetryHandle {
        RetryHandle(self.shared.clone())
    }

    /// Starts the stream with `press` run the moment `Retrying` is published.
    #[cfg(test)]
    fn start_pressing(
        core: &Core,
        client: ApiClient,
        settings: EventSettings,
        press: impl Fn(&Notify) + Send + Sync + 'static,
    ) -> EventStream {
        EventStream::start_inner(core, client, settings, |shared| {
            shared.after_retrying = Some(Box::new(press));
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

/// The stream's task: open, read, and open again until the server refuses.
async fn run(client: ApiClient, settings: EventSettings, shared: Publisher) {
    let mut last_id: Option<String> = None;
    let mut wait = settings.first_wait;
    let mut jitter = Jitter::new();
    loop {
        let error = match client.events(last_id.as_deref()).await {
            Ok(mut body) => {
                shared.set_connection(Connection::Connected);
                let opened = tokio::time::Instant::now();
                let error = read(&mut body, &mut last_id, &shared).await;
                // A server that accepts and drops at once keeps being backed off from:
                // the wait starts over only for a stream that stayed open.
                if opened.elapsed() >= settings.longest_wait {
                    wait = settings.first_wait;
                }
                error
            }
            Err(error) => error,
        };
        if is_final(&error) {
            shared.set_connection(Connection::Ended { error });
            return;
        }
        let next_attempt_in = jitter.apply(wait);
        // Registered before `Retrying` is published, so a press made on seeing it is
        // not lost.
        let mut retry = pin!(shared.shared.retry.notified());
        retry.as_mut().enable();
        shared.set_connection(Connection::Retrying {
            error,
            next_attempt_in,
        });
        #[cfg(test)]
        if let Some(hook) = &shared.shared.after_retrying {
            hook(&shared.shared.retry);
        }
        wait_or_retry(retry, next_attempt_in).await;
        wait = wait.saturating_mul(2).min(settings.longest_wait);
    }
}

/// Whether the server's answer ends the stream for good: a 4xx, except the two that ask
/// for another try.
fn is_final(error: &ClientError) -> bool {
    matches!(error, ClientError::Refused { status, .. }
        if (400..500).contains(status) && !matches!(status, 408 | 429))
}

/// Waits `wait`, or until `retry_now` is called. Not tokio's `select!`, which the
/// Android build leaves out.
async fn wait_or_retry(mut retry: Pin<&mut Notified<'_>>, wait: Duration) {
    #[allow(
        clippy::disallowed_methods,
        reason = "the event stream's backoff before it retries"
    )]
    let mut slept = pin!(tokio::time::sleep(wait));
    std::future::poll_fn(|cx| {
        if slept.as_mut().poll(cx).is_ready() || retry.as_mut().poll(cx).is_ready() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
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
