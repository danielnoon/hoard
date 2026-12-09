//! The core's reader of the server's event stream (docs/design/core.md, "Listeners";
//! docs/design/server.md, "Events").
//!
//! One [`EventStream`] per library keeps `GET /api/events` open on the core's runtime:
//! it parses the server-sent events, resumes with `Last-Event-ID` after any drop,
//! reconnects with backoff, and gives every [`Subscription`] the events and the
//! connection's state.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::ServerEvent;
use tokio::sync::broadcast;

use crate::api::{ApiClient, ClientError};
use crate::http::{Body, HttpError};
use crate::runtime::{Core, Task};

pub mod parser;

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
    /// The wait after the first failure, and again after a stream opened.
    pub first_wait: Duration,
    /// The longest wait; each failure in a row doubles the wait up to this.
    pub longest_wait: Duration,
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
    /// The server refused the stream with a 4xx, such as 401 for a revoked device. No
    /// further attempt is made.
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

struct Shared {
    /// Weak, so that the channel closes when the stream's task ends, and with it every
    /// subscription.
    updates: broadcast::WeakSender<Update>,
    /// The latest connection state. Held while publishing and while subscribing, so a
    /// subscriber's first update and the updates after it leave no gap.
    connection: Mutex<Connection>,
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
        let (updates, _) = broadcast::channel(CHANNEL_CAPACITY);
        let shared = Arc::new(Shared {
            updates: updates.downgrade(),
            connection: Mutex::new(Connection::Connecting),
        });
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
                wait = settings.first_wait;
                read(&mut body, &mut last_id, &shared).await
            }
            Err(error) => error,
        };
        if matches!(error, ClientError::Refused { status, .. } if (400..500).contains(&status)) {
            shared.set_connection(Connection::Ended { error });
            return;
        }
        let next_attempt_in = jitter.apply(wait);
        shared.set_connection(Connection::Retrying {
            error,
            next_attempt_in,
        });
        tokio::time::sleep(next_attempt_in).await;
        wait = (wait * 2).min(settings.longest_wait);
    }
}

/// Reads the body to its end or failure, sending the events and keeping `last_id`.
/// Returns why it stopped.
async fn read(body: &mut Body, last_id: &mut Option<String>, shared: &Publisher) -> ClientError {
    let mut parser = SseParser::resuming(last_id.as_deref());
    loop {
        match body.next_chunk().await {
            Ok(Some(chunk)) => {
                for event in parser.push(&chunk) {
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

/// Waits within ±20 % of the wait asked for.
struct Jitter {
    random: RandomState,
    count: u64,
}

impl Jitter {
    fn new() -> Jitter {
        Jitter {
            random: RandomState::new(),
            count: 0,
        }
    }

    fn apply(&mut self, wait: Duration) -> Duration {
        self.count += 1;
        let unit = self.random.hash_one(self.count) as f64 / u64::MAX as f64;
        wait.mul_f64(0.8 + 0.4 * unit)
    }
}

#[cfg(test)]
mod tests;
