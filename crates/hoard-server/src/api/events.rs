//! The event stream: what changed, and what background jobs are doing, as server-sent
//! events (docs/design/server.md, "Events").

use std::convert::Infallible;

use axum::Extension;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream, StreamExt};
use hoard_api::{ApiError, ServerEvent};

use super::AppState;
use crate::accounts::devices;
use crate::auth::Principal;
use crate::connections::{ConnectionHandle, StreamMark};
use crate::db::Database;
use crate::events::{Next, Subscription};

/// The header a client that reconnects sends the last event's ID in.
const LAST_EVENT_ID: &str = "last-event-id";

/// The library's events as they happen: each a server-sent event whose `id` is
/// `<instance>-<sequence>` and whose `data` is one `ServerEvent` as JSON. A comment line
/// comes every 15 seconds when nothing else does.
///
/// A stream opened without `Last-Event-ID` begins with an event that has an `id` and no
/// `data`: the latest event's ID, from which a reconnect misses nothing. A client that
/// reconnects sends the last ID it saw as `Last-Event-ID`, and gets what it missed, then
/// live events. When that cannot be served (the server restarted, or the ID is too old)
/// the first event is a `reset`: fetch again what is shown. A `reset` may also come
/// mid-stream, when the stream or the server fell behind. A notice about items sensitive
/// before and after the change goes only to those who see sensitive items, and a notice
/// that a code was used, or that the user's account changed, only to that user. The
/// stream ends when the device is revoked, its user removed, the listener it came through
/// closes, or the server stops.
#[utoipa::path(
    get,
    path = "/events",
    tag = "events",
    security(("device" = ["view"])),
    params(
        ("Last-Event-ID" = Option<String>, Header,
            description = "The `id` of the last event received, to resume after it"),
    ),
    responses(
        (status = 200, description = "The stream of events", content_type = "text/event-stream",
            body = ServerEvent),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn events(
    State(state): State<AppState>,
    principal: Principal,
    connection: Option<Extension<ConnectionHandle>>,
    headers: HeaderMap,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // A listener already stopping gets a stream that ends at once; one that stops later
    // ends the connection. A request handed over in process has no connection.
    let (ended, mark) = match connection {
        None => (false, None),
        Some(Extension(connection)) => match connection.carries_stream() {
            None => (true, None),
            mark => (false, mark),
        },
    };
    // A header that is not text does not parse as an ID, so it is answered with a reset.
    let last = headers
        .get(LAST_EVENT_ID)
        .map(|value| value.to_str().unwrap_or_default());
    let subscription = state.events.subscribe(last);
    let opening =
        (last.is_none() && !ended).then(|| Ok(Event::default().id(subscription.latest_id())));
    let held = Held {
        subscription,
        database: state.database.clone(),
        device: principal.device.id,
        user: principal.user.id,
        sees_sensitive: principal.sees_sensitive(),
        // The principal was read before the subscription began, so a change in between
        // would be missed without a look at once.
        recheck: true,
        ended,
        _mark: mark,
    };
    Sse::new(stream::iter(opening).chain(stream::unfold(held, next)))
        .keep_alive(KeepAlive::new().interval(state.events.keep_alive()))
}

/// One open stream's state.
struct Held {
    subscription: Subscription,
    database: Database,
    device: i64,
    user: i64,
    sees_sensitive: bool,
    recheck: bool,
    /// Whether the stream is to end before it sends anything.
    ended: bool,
    /// The connection's mark as carrying a stream, cleared when the stream ends.
    _mark: Option<StreamMark>,
}

/// The next event this stream sends, or `None` when it ends.
async fn next(mut held: Held) -> Option<(Result<Event, Infallible>, Held)> {
    if held.ended {
        return None;
    }
    loop {
        if std::mem::take(&mut held.recheck) && !held.recheck_principal().await {
            return None;
        }
        match held.subscription.next().await? {
            Next::AccountsChanged => held.recheck = true,
            Next::Event(published) => {
                // An event for one user goes to that user's streams only, decided on who
                // holds the stream now: the device revoked may have committed before the
                // hub was told.
                if let Some(user) = published.for_user {
                    if user != held.user {
                        continue;
                    }
                    if !held.recheck_principal().await {
                        return None;
                    }
                }
                // A hidden notice is decided on who holds the stream now: a switch turned
                // off, or the device revoked, may have committed before the hub was told.
                // A stream that does not see sensitive items skips it without a read.
                if published.hidden {
                    if !held.sees_sensitive {
                        continue;
                    }
                    if !held.recheck_principal().await {
                        return None;
                    }
                    if !held.sees_sensitive {
                        continue;
                    }
                }
                let data = serde_json::to_string(&published.event)
                    .expect("an event the server sends serialises");
                let event = Event::default().id(published.id).data(data);
                return Some((Ok(event), held));
            }
        }
    }
}

impl Held {
    /// Reads who holds the stream again. False when the device is gone, its user with
    /// it, or the database cannot say: the stream ends, and a client that may still hold
    /// one reconnects.
    async fn recheck_principal(&mut self) -> bool {
        let device = self.device;
        match self
            .database
            .read(move |connection| devices::principal(connection, device))
            .await
        {
            Ok(Some(principal)) => {
                self.sees_sensitive = principal.sees_sensitive();
                true
            }
            Ok(None) => false,
            Err(error) => {
                tracing::warn!("an event stream ended: device {device} could not be read: {error}");
                false
            }
        }
    }
}
