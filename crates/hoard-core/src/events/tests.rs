//! The reconnect loop against scripted servers: a fake platform client that answers
//! each open from a queue, and, for the release, a real socket.

use std::collections::VecDeque;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{ErrorCode, ItemId, Place};
use tokio::sync::{Notify, watch};

use super::*;
use crate::api::DeviceToken;
use crate::http::testing::{HANG, Route, ScriptedServer};
use crate::http::{
    HttpClient, HttpHeader, HttpRequest, HttpResponse, HttpResponseHead, OpenResponse,
    ReqwestHttpClient, ResponseBody, StreamTimeouts,
};

const SETTINGS: EventSettings = EventSettings {
    first_wait: Duration::from_millis(20),
    longest_wait: Duration::from_millis(80),
};

/// What a scripted body does at one read.
#[derive(Clone)]
enum Read {
    Data(String),
    End,
    Fail(HttpError),
    /// Never answers.
    Silent,
    /// Answers with the next read once the test lets the gate go.
    Gate(Arc<Gate>),
    /// Answers with the next read after this long on the paused clock.
    After(Duration),
}

/// Holds a scripted read until the test lets it go.
#[derive(Default)]
struct Gate {
    reached: Notify,
    release: Notify,
}

impl Gate {
    async fn pass(&self) {
        self.reached.notify_one();
        self.release.notified().await;
    }

    /// Waits until a read is held.
    async fn reached(&self) {
        tokio::time::timeout(HANG, self.reached.notified())
            .await
            .expect("a read reaches the gate");
    }

    fn release(&self) {
        self.release.notify_one();
    }
}

/// What the scripted platform does at one open.
enum Open {
    Fail(HttpError),
    Answer {
        status: u16,
        content_type: Option<&'static str>,
        body: Vec<Read>,
    },
}

fn stream(body: Vec<Read>) -> Open {
    Open::Answer {
        status: 200,
        content_type: Some("text/event-stream; charset=utf-8"),
        body,
    }
}

fn data(text: &str) -> Read {
    Read::Data(text.to_owned())
}

fn lost() -> Read {
    Read::Fail(HttpError::ConnectionLost {
        detail: "cut".into(),
    })
}

/// A platform client that answers the opens in turn, then waits for ever. It answers
/// none until its gate is opened, so that a test can subscribe first.
struct Platform {
    gate: watch::Sender<bool>,
    opens: Mutex<VecDeque<Open>>,
    requests: Mutex<Vec<HttpRequest>>,
    /// When each open was made, on the runtime's clock.
    opened_at: Mutex<Vec<tokio::time::Instant>>,
    timeouts: Mutex<Vec<StreamTimeouts>>,
    released: Arc<AtomicUsize>,
}

impl Platform {
    fn new(opens: Vec<Open>) -> Arc<Platform> {
        Arc::new(Platform {
            gate: watch::Sender::new(false),
            opens: Mutex::new(opens.into()),
            requests: Mutex::default(),
            opened_at: Mutex::default(),
            timeouts: Mutex::default(),
            released: Arc::default(),
        })
    }

    /// Lets this and every later open through.
    fn open_gate(&self) {
        self.gate.send_replace(true);
    }

    fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }

    fn last_event_id(request: &HttpRequest) -> Option<&str> {
        request
            .headers
            .iter()
            .find(|h| h.name == "last-event-id")
            .map(|h| h.value.as_str())
    }
}

#[async_trait::async_trait]
impl HttpClient for Platform {
    async fn send(&self, _: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
        unreachable!("the event stream only opens")
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.gate
            .subscribe()
            .wait_for(|open| *open)
            .await
            .expect("the platform holds the gate's sender");
        self.requests.lock().unwrap().push(request);
        self.opened_at
            .lock()
            .unwrap()
            .push(tokio::time::Instant::now());
        self.timeouts.lock().unwrap().push(timeouts);
        let open = self.opens.lock().unwrap().pop_front();
        match open {
            None => std::future::pending().await,
            Some(Open::Fail(error)) => Err(error),
            Some(Open::Answer {
                status,
                content_type,
                body,
            }) => Ok(OpenResponse {
                head: HttpResponseHead {
                    status,
                    headers: content_type
                        .map(|t| vec![HttpHeader::new("content-type", t)])
                        .unwrap_or_default(),
                },
                body: Arc::new(ScriptedBody {
                    reads: Mutex::new(body.into()),
                    released: self.released.clone(),
                }),
            }),
        }
    }
}

struct ScriptedBody {
    reads: Mutex<VecDeque<Read>>,
    released: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl ResponseBody for ScriptedBody {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        let read = self.reads.lock().unwrap().pop_front();
        match read {
            Some(Read::Data(text)) => Ok(Some(text.into_bytes())),
            Some(Read::Fail(error)) => Err(error),
            Some(Read::End) => Ok(None),
            Some(Read::Gate(gate)) => {
                gate.pass().await;
                Box::pin(self.next_chunk()).await
            }
            Some(Read::After(wait)) => {
                #[allow(
                    clippy::disallowed_methods,
                    reason = "a scripted body that stays open for a while on the paused clock"
                )]
                tokio::time::sleep(wait).await;
                Box::pin(self.next_chunk()).await
            }
            Some(Read::Silent) | None => std::future::pending().await,
        }
    }

    fn release(&self) {
        self.released.fetch_add(1, Ordering::SeqCst);
    }
}

fn client(platform: &Arc<Platform>) -> ApiClient {
    ApiClient::local(platform.clone())
}

/// Starts a stream on `platform` and subscribes to it before the platform answers the
/// first open, so that the subscriber misses no update.
fn started(platform: &Arc<Platform>, core: &Core) -> (EventStream, Subscription) {
    let events = EventStream::start_with(core, client(platform), SETTINGS);
    let updates = events.subscribe();
    platform.open_gate();
    (events, updates)
}

/// As `started`, with a second subscription taken before the gate opens, so both see
/// every update from `Connecting` on.
fn started_twice(
    platform: &Arc<Platform>,
    core: &Core,
) -> (EventStream, Subscription, Subscription) {
    let events = EventStream::start_with(core, client(platform), SETTINGS);
    let first = events.subscribe();
    let second = events.subscribe();
    platform.open_gate();
    (events, first, second)
}

fn refused_body(code: &str) -> Vec<Read> {
    vec![
        data(&format!(r#"{{"code":"{code}","message":"no"}}"#)),
        Read::End,
    ]
}

fn changed(id: &str) -> String {
    let event = ServerEvent::ItemsChanged {
        items: vec![ItemId::new_v7(1, [7; 10])],
        many: false,
        places: vec![Place::Inbox],
        device: Some(3),
    };
    format!(
        "id: {id}\ndata: {}\n\n",
        serde_json::to_string(&event).unwrap()
    )
}

fn trash_change(id: &str) -> String {
    let event = ServerEvent::ItemsChanged {
        items: vec![ItemId::new_v7(1, [7; 10])],
        many: false,
        places: vec![Place::Trash],
        device: None,
    };
    format!(
        "id: {id}\ndata: {}\n\n",
        serde_json::to_string(&event).unwrap()
    )
}

fn item_event() -> ServerEvent {
    ServerEvent::ItemsChanged {
        items: vec![ItemId::new_v7(1, [7; 10])],
        many: false,
        places: vec![Place::Inbox],
        device: Some(3),
    }
}

/// The next update, within a limit.
async fn next(subscription: &mut Subscription) -> Update {
    tokio::time::timeout(HANG, subscription.next())
        .await
        .expect("an update arrives")
        .expect("the stream has not ended")
}

#[tokio::test]
async fn a_subscriber_made_before_the_first_open_gets_every_update() {
    let platform = Platform::new(vec![stream(vec![Read::Silent])]);
    let core = Core::paused();
    let events = EventStream::start_with(&core, client(&platform), SETTINGS);
    let mut updates = events.subscribe();
    assert_eq!(
        next(&mut updates).await,
        Update::Connection(Connection::Connecting)
    );
    assert!(platform.requests().is_empty());
    platform.open_gate();
    assert_eq!(
        next(&mut updates).await,
        Update::Connection(Connection::Connected)
    );
}

#[tokio::test]
async fn the_stream_resumes_after_the_body_ends_and_after_it_is_lost() {
    for ending in [Read::End, lost()] {
        let platform = Platform::new(vec![
            stream(vec![data(&changed("a-1")), ending]),
            stream(vec![
                data(&changed("a-2")),
                data(": keep-alive\n\n"),
                lost(),
            ]),
            stream(vec![Read::Silent]),
        ]);
        let core = Core::paused();
        let (_events, mut updates) = started(&platform, &core);

        let mut kinds = Vec::new();
        while kinds.len() < 8 {
            kinds.push(match next(&mut updates).await {
                Update::Event(event) => {
                    assert_eq!(event, item_event());
                    "event"
                }
                Update::Connection(Connection::Connecting) => "connecting",
                Update::Connection(Connection::Connected) => "connected",
                Update::Connection(Connection::Retrying { .. }) => "retrying",
                Update::Connection(Connection::Ended { .. }) => "ended",
                Update::Connection(Connection::Unpaired { .. }) => "unpaired",
            });
        }
        assert_eq!(
            kinds,
            [
                "connecting",
                "connected",
                "event",
                "retrying",
                "connected",
                "event",
                "retrying",
                "connected"
            ]
        );

        let requests = platform.requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(Platform::last_event_id(&requests[0]), None);
        assert_eq!(Platform::last_event_id(&requests[1]), Some("a-1"));
        assert_eq!(Platform::last_event_id(&requests[2]), Some("a-2"));
        assert!(requests[0].url.ends_with("/api/events"));
        assert!(
            requests[0]
                .headers
                .contains(&HttpHeader::new("accept", "text/event-stream"))
        );
        assert_eq!(
            *platform.timeouts.lock().unwrap().first().unwrap(),
            StreamTimeouts {
                head: EVENTS_HEAD_TIMEOUT,
                idle: EVENTS_IDLE_TIMEOUT
            }
        );
    }
}

/// Waits until an attempt has reached `platform`, whose gate holds it.
async fn attempt_reached(platform: &Platform) {
    tokio::time::timeout(HANG, async {
        while platform.gate.receiver_count() == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the attempt began");
}

/// An answer that refuses the stream with `status`.
fn refusing(status: u16) -> Open {
    let code = match status {
        401 => "unauthenticated",
        403 => "forbidden",
        404 => "not_found",
        _ => "unavailable",
    };
    Open::Answer {
        status,
        content_type: Some("application/json"),
        body: refused_body(code),
    }
}

#[tokio::test]
async fn a_401_ends_the_stream_and_no_further_request_is_made() {
    let platform = Platform::new(vec![refusing(401)]);
    let core = Core::paused();
    let (events, mut updates) = started(&platform, &core);
    let mut last = next(&mut updates).await;
    while !matches!(last, Update::Connection(Connection::Ended { .. })) {
        last = next(&mut updates).await;
    }
    let Update::Connection(Connection::Ended { error }) = last else {
        unreachable!()
    };
    assert!(
        matches!(
            &error,
            ClientError::Refused {
                status: 401,
                code: ErrorCode::Unauthenticated,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(events.connection(), Connection::Ended { error });
    assert_eq!(updates.next().await, None);
    // The sentinel for "no further request": on the paused core this sleep ends
    // only after every timer due before it has fired, so a retry the task had
    // scheduled would have opened by then.
    #[allow(
        clippy::disallowed_methods,
        reason = "a sentinel on the paused core: the sleep ends only after every timer before it has run"
    )]
    core.run(tokio::time::sleep(SETTINGS.longest_wait * 2))
        .await
        .unwrap();
    assert_eq!(platform.requests().len(), 1);
    // The answer's body was released.
    assert_eq!(platform.released.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_failure_that_may_pass_gives_retrying_and_a_new_attempt() {
    let platform = Platform::new(vec![
        Open::Answer {
            status: 500,
            content_type: None,
            body: vec![Read::End],
        },
        Open::Fail(HttpError::Connect {
            detail: "refused".into(),
        }),
        Open::Answer {
            status: 200,
            content_type: Some("text/html"),
            body: vec![Read::End],
        },
        stream(vec![Read::Fail(HttpError::Timeout {
            detail: "idle".into(),
        })]),
        stream(vec![Read::Silent]),
    ]);
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    let mut errors = Vec::new();
    loop {
        match next(&mut updates).await {
            Update::Connection(Connection::Retrying { error, .. }) => errors.push(error),
            Update::Connection(Connection::Connected) if errors.len() == 4 => {
                // The next open is the fifth only after the fourth failed to stay open.
                if platform.requests().len() == 5 {
                    break;
                }
            }
            Update::Connection(Connection::Ended { .. }) => panic!("ended"),
            _ => {}
        }
    }
    assert!(matches!(
        &errors[0],
        ClientError::Refused { status: 500, .. }
    ));
    assert!(matches!(
        &errors[1],
        ClientError::Http(HttpError::Connect { .. })
    ));
    assert!(matches!(&errors[2], ClientError::Protocol { .. }));
    assert!(matches!(
        &errors[3],
        ClientError::Http(HttpError::Timeout { .. })
    ));
    assert_eq!(platform.requests().len(), 5);
}

/// The waits the stream announces in `Retrying`, until `count` have been seen.
async fn waits(updates: &mut Subscription, count: usize) -> Vec<Duration> {
    let mut waits = Vec::new();
    while waits.len() < count {
        if let Update::Connection(Connection::Retrying {
            next_attempt_in, ..
        }) = next(updates).await
        {
            waits.push(next_attempt_in);
        }
    }
    waits
}

/// Asserts each wait is within 20 % of the centre in milliseconds.
fn assert_waits(waits: &[Duration], expected: &[u64]) {
    assert_eq!(waits.len(), expected.len());
    for (wait, centre) in waits.iter().zip(expected) {
        let centre = *centre as f64;
        let ms = wait.as_secs_f64() * 1000.0;
        assert!(
            (0.8 * centre..=1.2 * centre).contains(&ms),
            "{waits:?}: {ms} ms is not within 20 % of {centre} ms"
        );
    }
}

#[tokio::test]
async fn the_waits_double_to_a_cap_with_jitter() {
    let platform = Platform::new((0..6).map(|_| refused()).collect());
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    let seen = waits(&mut updates, 6).await;
    assert_waits(&seen, &[20, 40, 80, 80, 80, 80]);
}

#[tokio::test]
async fn a_server_that_answers_and_ends_at_once_is_backed_off_from() {
    let platform = Platform::new(vec![
        stream(vec![Read::End]),
        stream(vec![lost()]),
        stream(vec![Read::End]),
        stream(vec![Read::End]),
        stream(vec![Read::End]),
    ]);
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    let seen = waits(&mut updates, 5).await;
    assert_waits(&seen, &[20, 40, 80, 80, 80]);
}

#[tokio::test]
async fn the_wait_starts_over_once_a_stream_stayed_open_for_the_longest_wait() {
    let platform = Platform::new(vec![
        refused(),
        refused(),
        // Open for the longest wait, then ends.
        stream(vec![Read::After(SETTINGS.longest_wait), Read::End]),
        stream(vec![lost()]),
        // Open for a little less: the doubling goes on.
        stream(vec![
            Read::After(SETTINGS.longest_wait - Duration::from_millis(1)),
            Read::End,
        ]),
    ]);
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    let seen = waits(&mut updates, 5).await;
    assert_waits(&seen, &[20, 40, 20, 40, 80]);
}

#[tokio::test]
async fn any_other_4xx_is_tried_again_with_backoff_until_the_server_takes_the_stream() {
    for status in [403, 404, 408, 410, 429] {
        let platform = Platform::new(vec![
            refusing(status),
            refusing(status),
            refusing(status),
            stream(vec![Read::Silent]),
        ]);
        let core = Core::paused();
        let (_events, mut updates) = started(&platform, &core);
        let mut seen = Vec::new();
        for connection in states_until(&mut updates, |c| *c == Connection::Connected).await {
            match connection {
                Connection::Retrying {
                    error,
                    next_attempt_in,
                } => {
                    assert!(
                        matches!(&error, ClientError::Refused { status: s, .. } if *s == status),
                        "{error:?}"
                    );
                    seen.push(next_attempt_in);
                }
                Connection::Connecting | Connection::Connected => {}
                other => panic!("{status}: {other:?}"),
            }
        }
        assert_waits(&seen, &[20, 40, 80]);
        assert_eq!(platform.requests().len(), 4);
    }
}

#[tokio::test]
async fn an_answer_to_another_request_changes_nothing_after_a_refusal() {
    let platform = Platform::new(vec![
        refusing(403),
        refusing(404),
        stream(vec![Read::Silent]),
    ]);
    let core = Core::paused();
    // The library was answering when it refused the stream: more answers say nothing new.
    let events = EventStream::start_hooked(&core, client(&platform), HOUR, |shared| {
        shared.answered(true);
        shared.answered(false);
    });
    let mut updates = events.subscribe();
    // Nor does one that comes while the attempt is made.
    attempt_reached(&platform).await;
    events.answered(true);
    platform.open_gate();
    let seen = states_until(&mut updates, |c| *c == Connection::Connected).await;
    assert!(
        matches!(
            &seen[..],
            [
                Connection::Connecting,
                Connection::Retrying { .. },
                Connection::Retrying { .. },
                Connection::Connected
            ]
        ),
        "{seen:?}"
    );
    let at = platform.opened_at.lock().unwrap().clone();
    for two in at.windows(2) {
        assert!(two[1] - two[0] >= HOUR.first_wait * 4 / 5, "{at:?}");
    }
}

#[tokio::test]
async fn retry_now_ends_the_wait_after_a_refusal() {
    let platform = Platform::new(vec![refusing(403), stream(vec![Read::Silent])]);
    let core = Core::new().unwrap();
    let events = EventStream::start_with(&core, client(&platform), HOUR);
    let mut updates = events.subscribe();
    platform.open_gate();
    states_until(&mut updates, retrying).await;
    events.answered(true);
    assert!(retrying(&events.connection()));
    events.retry_now();
    assert_eq!(
        states_until(&mut updates, |c| *c == Connection::Connected).await,
        [Connection::Connected]
    );
}

#[tokio::test]
async fn an_event_that_is_not_a_server_event_is_skipped_and_its_id_still_counts() {
    let platform = Platform::new(vec![
        stream(vec![
            data("id: a-1\ndata: this is not json\n\n"),
            data(&changed("a-2")),
            data("id: a-3\ndata: {\"type\":\"items_changed\"}\n\n"),
            Read::End,
        ]),
        stream(vec![Read::Silent]),
    ]);
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    let mut event_count = 0;
    let mut retried = false;
    // Until the second stream is connected: the `Connected` after the `Retrying`. On
    // the paused core the second open can come before this subscriber has read the
    // first stream's updates, so the count of opens does not say which one it is at.
    loop {
        match next(&mut updates).await {
            Update::Event(event) => {
                assert_eq!(event, item_event());
                event_count += 1;
            }
            Update::Connection(Connection::Retrying { .. }) => retried = true,
            Update::Connection(Connection::Connected) if retried => break,
            _ => {}
        }
    }
    assert_eq!(event_count, 1);
    assert_eq!(platform.requests().len(), 2);
    assert_eq!(
        Platform::last_event_id(&platform.requests()[1]),
        Some("a-3")
    );
}

#[tokio::test]
async fn a_subscriber_that_falls_behind_gets_reset_the_state_then_what_is_held_and_live_events() {
    let mut chunks: Vec<Read> = (1..=300)
        .map(|n| data(&changed(&format!("a-{n}"))))
        .collect();
    let gate = Arc::new(Gate::default());
    chunks.push(Read::Gate(gate.clone()));
    chunks.push(data(&trash_change("a-301")));
    chunks.push(Read::Silent);
    let platform = Platform::new(vec![stream(chunks)]);
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    assert_eq!(
        next(&mut updates).await,
        Update::Connection(Connection::Connecting)
    );
    // The task has read and published all 300 while this subscriber read nothing.
    gate.reached().await;
    assert_eq!(next(&mut updates).await, Update::Event(ServerEvent::Reset));
    assert_eq!(
        next(&mut updates).await,
        Update::Connection(Connection::Connected)
    );
    // What the channel still holds follows, then the event sent after the reset.
    for _ in 0..CHANNEL_CAPACITY {
        assert_eq!(next(&mut updates).await, Update::Event(item_event()));
    }
    gate.release();
    let live = next(&mut updates).await;
    assert!(
        matches!(&live, Update::Event(ServerEvent::ItemsChanged { places, .. }) if places == &[Place::Trash]),
        "{live:?}"
    );
}

#[tokio::test]
async fn a_subscriber_that_fell_behind_still_learns_the_stream_ended() {
    let mut chunks: Vec<Read> = (1..=600)
        .map(|n| data(&changed(&format!("a-{n}"))))
        .collect();
    chunks.push(Read::End);
    let platform = Platform::new(vec![
        stream(chunks),
        Open::Answer {
            status: 401,
            content_type: None,
            body: refused_body("unauthenticated"),
        },
    ]);
    let core = Core::paused();
    let (events, mut updates) = started(&platform, &core);
    // The stream ends after the task has published every chunk of the first open and
    // read the 401, so this subscriber, which has read nothing, has fallen behind and
    // the stream has ended meanwhile. A poll, on the test's own clock: nothing but the
    // updates this subscriber must not read yet announces it.
    let deadline = tokio::time::Instant::now() + HANG;
    while !matches!(events.connection(), Connection::Ended { .. })
        && tokio::time::Instant::now() < deadline
    {
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the subscriber's stream ended; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        matches!(events.connection(), Connection::Ended { .. }),
        "{:?}",
        events.connection()
    );
    let mut last = None;
    while let Some(update) = next_or_end(&mut updates).await {
        last = Some(update);
    }
    assert!(
        matches!(last, Some(Update::Connection(Connection::Ended { .. }))),
        "{last:?}"
    );
}

async fn next_or_end(subscription: &mut Subscription) -> Option<Update> {
    tokio::time::timeout(HANG, subscription.next())
        .await
        .expect("the subscription ends")
}

#[tokio::test]
async fn a_new_subscriber_starts_from_the_current_state() {
    let platform = Platform::new(vec![stream(vec![Read::Silent])]);
    let core = Core::paused();
    let (events, mut first) = started(&platform, &core);
    while next(&mut first).await != Update::Connection(Connection::Connected) {}
    let mut late = events.subscribe();
    assert_eq!(
        next(&mut late).await,
        Update::Connection(Connection::Connected)
    );
    assert_eq!(events.connection(), Connection::Connected);
}

#[tokio::test]
async fn dropping_the_stream_releases_the_body_and_ends_the_task() {
    let platform = Platform::new(vec![stream(vec![Read::Silent])]);
    let core = Core::paused();
    let (events, mut updates) = started(&platform, &core);
    while next(&mut updates).await != Update::Connection(Connection::Connected) {}
    assert!(Arc::strong_count(&platform) > 1);
    drop(events);
    // A poll, on the test's own clock: nothing announces that the task let go.
    let deadline = tokio::time::Instant::now() + HANG;
    while (platform.released.load(Ordering::SeqCst) == 0 || Arc::strong_count(&platform) > 1)
        && tokio::time::Instant::now() < deadline
    {
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the task let go of the platform; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(platform.released.load(Ordering::SeqCst), 1);
    assert_eq!(
        Arc::strong_count(&platform),
        1,
        "the task still holds the client"
    );
}

#[tokio::test]
async fn dropping_the_stream_closes_the_connection_to_the_server() {
    let server = ScriptedServer::start(vec![
        Route::new("/api/events")
            .head(200, &[("content-type", "text/event-stream")])
            .chunk(": hello\n\n")
            .hang(),
    ])
    .await
    .unwrap();
    // A real socket: on the paused core the clock would jump past the client's
    // timeouts while the task waits on I/O.
    let core = Core::new().unwrap();
    let client = ApiClient::with_token(
        Arc::new(ReqwestHttpClient::new()),
        server.url(""),
        DeviceToken::new("t".into()),
    );
    let events = EventStream::start_with(&core, client, SETTINGS);
    let mut updates = events.subscribe();
    while next(&mut updates).await != Update::Connection(Connection::Connected) {}
    let requests = server.wait_for_requests(1, HANG).await.unwrap();
    let connection = requests[0].connection;
    assert!(!server.is_closed(connection));
    drop(events);
    server
        // Well inside EVENTS_IDLE_TIMEOUT, which would close it too.
        .wait_for_close(connection, EVENTS_IDLE_TIMEOUT / 2)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_id_line_without_its_blank_line_is_not_resumed_from() {
    let platform = Platform::new(vec![
        stream(vec![
            data(&changed("a-1")),
            data("id: a-2\ndata: {\"type\":"),
            lost(),
        ]),
        stream(vec![Read::Silent]),
    ]);
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    while platform.requests().len() < 2 {
        next(&mut updates).await;
    }
    assert_eq!(
        Platform::last_event_id(&platform.requests()[1]),
        Some("a-1")
    );
}

#[tokio::test]
async fn an_empty_id_clears_the_resume_id() {
    let platform = Platform::new(vec![
        stream(vec![data(&changed("a-1")), data("id:\n\n"), Read::End]),
        stream(vec![Read::Silent]),
    ]);
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    while platform.requests().len() < 2 {
        next(&mut updates).await;
    }
    assert_eq!(Platform::last_event_id(&platform.requests()[1]), None);
}

#[tokio::test]
async fn a_subscription_ends_when_its_stream_is_dropped() {
    let platform = Platform::new(vec![stream(vec![Read::Silent])]);
    let core = Core::paused();
    let (events, mut updates) = started(&platform, &core);
    while next(&mut updates).await != Update::Connection(Connection::Connected) {}
    drop(events);
    let ended = tokio::time::timeout(HANG, updates.next())
        .await
        .expect("next() does not wait for ever");
    assert_eq!(ended, None);
}

fn refused() -> Open {
    Open::Fail(HttpError::Connect {
        detail: "refused".into(),
    })
}

#[tokio::test]
async fn retry_now_starts_the_next_attempt_at_once_while_a_long_backoff_is_waited_out() {
    let platform = Platform::new(vec![refused(), stream(vec![Read::Silent])]);
    let core = Core::new().unwrap();
    let long = EventSettings {
        first_wait: Duration::from_secs(60),
        longest_wait: Duration::from_secs(60),
    };
    let events = EventStream::start_with(&core, client(&platform), long);
    let mut updates = events.subscribe();
    platform.open_gate();
    while !matches!(
        next(&mut updates).await,
        Update::Connection(Connection::Retrying { .. })
    ) {}
    assert_eq!(platform.requests().len(), 1);
    events.retry_now();
    while next(&mut updates).await != Update::Connection(Connection::Connected) {}
    assert_eq!(platform.requests().len(), 2);
}

#[tokio::test]
async fn a_press_made_the_moment_retrying_is_published_is_not_lost() {
    let platform = Platform::new(vec![refused(), stream(vec![Read::Silent])]);
    let core = Core::new().unwrap();
    let long = EventSettings {
        first_wait: Duration::from_secs(3600),
        longest_wait: Duration::from_secs(3600),
    };
    let events = EventStream::start_hooked(&core, client(&platform), long, |shared| {
        shared.retry.notify_waiters()
    });
    let mut updates = events.subscribe();
    platform.open_gate();
    while next(&mut updates).await != Update::Connection(Connection::Connected) {}
    assert_eq!(platform.requests().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_press_made_before_the_wait_does_not_end_it() {
    let retry = Notify::new();
    // Nobody waits: a press leaves nothing behind.
    retry.notify_waiters();
    let mut notified = pin!(retry.notified());
    notified.as_mut().enable();
    let began = tokio::time::Instant::now();
    wait_or_retry(notified, None, None, Duration::from_secs(60)).await;
    assert_eq!(began.elapsed(), Duration::from_secs(60));
}

#[tokio::test(start_paused = true)]
async fn a_press_during_the_wait_ends_it_at_once() {
    let retry = Arc::new(Notify::new());
    let presser = retry.clone();
    let press = tokio::spawn(async move {
        #[allow(
            clippy::disallowed_methods,
            reason = "a press five paused seconds in: the paused clock jumps to it, no real time passes"
        )]
        tokio::time::sleep(Duration::from_secs(5)).await;
        presser.notify_waiters();
    });
    let mut notified = pin!(retry.notified());
    notified.as_mut().enable();
    let began = tokio::time::Instant::now();
    wait_or_retry(notified, None, None, Duration::from_secs(60)).await;
    assert_eq!(began.elapsed(), Duration::from_secs(5));
    press.await.unwrap();
}

#[tokio::test]
async fn try_next_gives_what_is_waiting_and_never_waits() {
    let platform = Platform::new(vec![stream(vec![data(&changed("a-1")), Read::Silent])]);
    let core = Core::paused();
    let events = EventStream::start_with(&core, client(&platform), SETTINGS);
    let mut waiter = events.subscribe();
    let mut polled = events.subscribe();
    // The first update is the state when subscribing; nothing else is waiting.
    assert_eq!(
        polled.try_next(),
        Some(Update::Connection(Connection::Connecting))
    );
    assert_eq!(polled.try_next(), None);
    platform.open_gate();
    // Once the waiter has seen the event, it is waiting for this one too.
    while next(&mut waiter).await != Update::Event(item_event()) {}
    assert_eq!(
        polled.try_next(),
        Some(Update::Connection(Connection::Connected))
    );
    assert_eq!(polled.try_next(), Some(Update::Event(item_event())));
    assert_eq!(polled.try_next(), None);
}

#[tokio::test]
async fn try_next_gives_a_reset_then_the_latest_state_to_a_subscriber_that_fell_behind() {
    let mut chunks: Vec<Read> = (1..=300)
        .map(|n| data(&changed(&format!("a-{n}"))))
        .collect();
    let gate = Arc::new(Gate::default());
    chunks.push(Read::Gate(gate.clone()));
    chunks.push(Read::Silent);
    let platform = Platform::new(vec![stream(chunks)]);
    let core = Core::paused();
    let (_events, mut polled) = started(&platform, &core);
    gate.reached().await;
    assert_eq!(
        polled.try_next(),
        Some(Update::Connection(Connection::Connecting))
    );
    assert_eq!(polled.try_next(), Some(Update::Event(ServerEvent::Reset)));
    assert_eq!(
        polled.try_next(),
        Some(Update::Connection(Connection::Connected))
    );
    for _ in 0..CHANNEL_CAPACITY {
        assert_eq!(polled.try_next(), Some(Update::Event(item_event())));
    }
    assert_eq!(polled.try_next(), None);
    gate.release();
}

#[tokio::test]
async fn try_next_ends_with_an_ended_stream_and_with_a_closed_one() {
    let platform = Platform::new(vec![Open::Answer {
        status: 401,
        content_type: None,
        body: refused_body("unauthenticated"),
    }]);
    let core = Core::paused();
    let (_events, mut waiter, mut polled) = started_twice(&platform, &core);
    while !matches!(
        next_or_end(&mut waiter).await,
        Some(Update::Connection(Connection::Ended { .. }))
    ) {}
    assert_eq!(
        polled.try_next(),
        Some(Update::Connection(Connection::Connecting))
    );
    assert!(matches!(
        polled.try_next(),
        Some(Update::Connection(Connection::Ended { .. }))
    ));
    assert_eq!(polled.try_next(), None);

    // A stream dropped with nothing left to read.
    let platform = Platform::new(vec![stream(vec![Read::Silent])]);
    let (events, mut waiter, mut polled) = started_twice(&platform, &core);
    while next(&mut waiter).await != Update::Connection(Connection::Connected) {}
    assert_eq!(
        polled.try_next(),
        Some(Update::Connection(Connection::Connecting))
    );
    assert_eq!(
        polled.try_next(),
        Some(Update::Connection(Connection::Connected))
    );
    assert_eq!(polled.try_next(), None, "nothing more until the drop");
    drop(events);
    assert_eq!(polled.try_next(), None);
}

#[tokio::test]
async fn a_stream_that_gives_a_bad_id_resumes_from_the_last_good_one() {
    let platform = Platform::new(vec![
        stream(vec![
            data(&changed("a-1")),
            data("id: a-2\u{e9}\ndata: {\"type\":\"reset\"}\n\n"),
            data("id: a-3\x01\n\n"),
            Read::End,
        ]),
        stream(vec![Read::Silent]),
    ]);
    let core = Core::paused();
    let (_events, mut updates) = started(&platform, &core);
    while platform.requests().len() < 2 {
        next(&mut updates).await;
    }
    assert_eq!(
        Platform::last_event_id(&platform.requests()[1]),
        Some("a-1")
    );
}

#[tokio::test]
async fn a_body_past_a_buffer_limit_is_lost_and_retried_from_the_last_id() {
    let long_line = format!("data: {}\n", "x".repeat(parser::MAX_LINE));
    let long_data = format!("data: {}\n", "x".repeat(parser::MAX_LINE - 7)).repeat(9);
    for bad in [long_line, long_data] {
        let platform = Platform::new(vec![
            stream(vec![data(&changed("a-1")), data(&bad), Read::Silent]),
            stream(vec![Read::Silent]),
        ]);
        let core = Core::paused();
        let (_events, mut updates) = started(&platform, &core);
        let mut lost = None;
        while platform.requests().len() < 2 {
            if let Update::Connection(Connection::Retrying { error, .. }) = next(&mut updates).await
            {
                lost = Some(error);
            }
        }
        assert!(
            matches!(
                &lost,
                Some(ClientError::Http(HttpError::ConnectionLost { .. }))
            ),
            "{lost:?}"
        );
        assert_eq!(
            Platform::last_event_id(&platform.requests()[1]),
            Some("a-1")
        );
        assert_eq!(platform.released.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn settings_are_clamped_into_range() {
    let ms = Duration::from_millis;
    let hour = Duration::from_secs(3600);
    let clamp = |first, longest| {
        let c = EventSettings {
            first_wait: first,
            longest_wait: longest,
        }
        .clamped();
        (c.first_wait, c.longest_wait)
    };
    // In range: unchanged.
    assert_eq!(clamp(ms(20), ms(80)), (ms(20), ms(80)));
    assert_eq!(EventSettings::default().clamped(), EventSettings::default());
    // The first wait at least 10 ms.
    assert_eq!(clamp(Duration::ZERO, ms(80)), (ms(10), ms(80)));
    assert_eq!(clamp(Duration::ZERO, Duration::ZERO), (ms(10), ms(10)));
    // The longest at least the first.
    assert_eq!(clamp(ms(500), ms(100)), (ms(500), ms(500)));
    // Neither past an hour.
    assert_eq!(clamp(ms(20), Duration::MAX), (ms(20), hour));
    assert_eq!(clamp(Duration::MAX, Duration::MAX), (hour, hour));
}

#[test]
fn a_wait_doubles_up_to_the_longest_and_cannot_overflow() {
    assert_eq!(
        SETTINGS.after(SETTINGS.first_wait),
        Duration::from_millis(40)
    );
    assert_eq!(
        SETTINGS.after(Duration::from_millis(41)),
        SETTINGS.longest_wait
    );
    assert_eq!(SETTINGS.after(Duration::MAX), SETTINGS.longest_wait);
}

#[tokio::test]
async fn a_zero_first_wait_does_not_retry_in_a_tight_loop() {
    let platform = Platform::new((0..3).map(|_| refused()).collect());
    let core = Core::paused();
    let zero = EventSettings {
        first_wait: Duration::ZERO,
        longest_wait: Duration::ZERO,
    };
    let events = EventStream::start_with(&core, client(&platform), zero);
    let mut updates = events.subscribe();
    platform.open_gate();
    let seen = waits(&mut updates, 3).await;
    // 10 ms within the jitter, every time.
    assert_waits(&seen, &[10, 10, 10]);
}

#[tokio::test]
async fn settings_of_the_greatest_durations_do_not_overflow() {
    let platform = Platform::new((0..3).map(|_| refused()).collect());
    let core = Core::paused();
    let huge = EventSettings {
        first_wait: Duration::MAX,
        longest_wait: Duration::MAX,
    };
    let events = EventStream::start_with(&core, client(&platform), huge);
    let mut updates = events.subscribe();
    platform.open_gate();
    // Each wait is an hour within the jitter; the paused clock jumps over them.
    let seen = waits(&mut updates, 3).await;
    assert_waits(&seen, &[3_600_000; 3]);
}

#[tokio::test]
async fn an_event_stream_and_a_subscription_can_be_printed() {
    let platform = Platform::new(vec![stream(vec![Read::Silent])]);
    let core = Core::paused();
    let events = EventStream::start_with(&core, client(&platform), SETTINGS);
    let updates = events.subscribe();
    let printed = format!("{events:?}");
    assert!(printed.contains("EventStream"), "{printed}");
    assert!(printed.contains("Connecting"), "{printed}");
    let printed = format!("{updates:?}");
    assert!(printed.contains("Subscription"), "{printed}");
    assert!(printed.contains("Connecting"), "{printed}");
}

const HOUR: EventSettings = EventSettings {
    first_wait: Duration::from_secs(3600),
    longest_wait: Duration::from_secs(3600),
};

/// The connection states `updates` gives, up to and including the first `last` matches.
async fn states_until(
    updates: &mut Subscription,
    last: impl Fn(&Connection) -> bool,
) -> Vec<Connection> {
    let mut seen = Vec::new();
    loop {
        if let Update::Connection(connection) = next(updates).await {
            let done = last(&connection);
            seen.push(connection);
            if done {
                return seen;
            }
        }
    }
}

fn retrying(connection: &Connection) -> bool {
    matches!(connection, Connection::Retrying { .. })
}

#[tokio::test]
async fn an_answer_to_another_request_ends_retrying_and_its_wait() {
    let platform = Platform::new(vec![refused(), stream(vec![Read::Silent])]);
    let core = Core::new().unwrap();
    let events = EventStream::start_with(&core, client(&platform), HOUR);
    let mut updates = events.subscribe();
    platform.open_gate();
    states_until(&mut updates, retrying).await;
    events.answered(true);
    // Not retrying from the moment of the answer, before the stream is open again.
    assert_eq!(
        states_until(&mut updates, |c| *c == Connection::Connected).await,
        [Connection::Connecting, Connection::Connected]
    );
    assert_eq!(platform.requests().len(), 2);
}

#[tokio::test]
async fn answers_do_not_keep_a_stream_that_drops_at_once_from_being_backed_off_from() {
    let platform = Platform::new((0..5).map(|_| stream(vec![Read::End])).collect());
    let core = Core::paused();
    // Each drop is met by an answer at once, as when every reconnection reads things again.
    let events = EventStream::start_hooked(&core, client(&platform), HOUR, |shared| {
        shared.answered(true);
    });
    let mut updates = events.subscribe();
    platform.open_gate();
    waits(&mut updates, 5).await;
    let at = platform.opened_at.lock().unwrap().clone();
    // A sixth may have been made already.
    let gaps: Vec<bool> = at[..5]
        .windows(2)
        .map(|two| two[1] - two[0] >= HOUR.first_wait / 2)
        .collect();
    // Every other wait runs in full.
    assert_eq!(gaps, [false, true, false, true], "{at:?}");
}

#[tokio::test]
async fn an_answer_soon_has_an_unopened_stream_tried_again_each_time() {
    // The library answers now and then and does not let the stream open: each answer clears
    // `Retrying`, so an attempt that would bring it back must not be an hour away.
    let platform = Platform::new((0..5).map(|_| refused()).collect());
    let core = Core::paused();
    let settings = EventSettings {
        first_wait: Duration::from_secs(1),
        longest_wait: Duration::from_secs(3600),
    };
    let events = EventStream::start_hooked(&core, client(&platform), settings, |shared| {
        shared.answered(true);
    });
    let mut updates = events.subscribe();
    platform.open_gate();
    waits(&mut updates, 5).await;
    let at = platform.opened_at.lock().unwrap()[..5].to_vec();
    let gaps: Vec<Duration> = at.windows(2).map(|two| two[1] - two[0]).collect();
    // The first at once, the later ones after the first wait, not after 2, 4 and 8 seconds.
    assert!(gaps[0] < Duration::from_millis(100), "{gaps:?}");
    for gap in &gaps[1..] {
        assert!(
            (Duration::from_millis(790)..Duration::from_millis(1100)).contains(gap),
            "{gaps:?}"
        );
    }
}

#[tokio::test]
async fn an_attempt_that_fails_after_an_answer_came_during_it_is_made_again_at_once() {
    // As on a phone: the attempt began while the library was away and fails after it is back.
    let platform = Platform::new(vec![refused(), stream(vec![Read::Silent])]);
    let core = Core::new().unwrap();
    let events = EventStream::start_with(&core, client(&platform), HOUR);
    let mut updates = events.subscribe();
    attempt_reached(&platform).await;
    events.answered(true);
    platform.open_gate();
    assert_eq!(
        states_until(&mut updates, |c| *c == Connection::Connected).await,
        [Connection::Connecting, Connection::Connected]
    );
    assert_eq!(platform.requests().len(), 2);
}

#[tokio::test]
async fn an_answer_while_connected_changes_nothing_and_a_later_drop_is_told() {
    let gate = Arc::new(Gate::default());
    let platform = Platform::new(vec![stream(vec![Read::Gate(gate.clone()), Read::End])]);
    let core = Core::new().unwrap();
    let events = EventStream::start_with(&core, client(&platform), HOUR);
    let mut updates = events.subscribe();
    platform.open_gate();
    states_until(&mut updates, |c| *c == Connection::Connected).await;
    events.answered(true);
    assert_eq!(events.connection(), Connection::Connected);
    gate.release();
    let after = states_until(&mut updates, retrying).await;
    assert_eq!(after.len(), 1, "{after:?}");
}
