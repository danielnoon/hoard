//! The stub core against an in-memory `HttpClient`, as decision 0005 expects the real
//! core to be testable. The test's own runtime stands in for the foreign executor that
//! polls exported futures.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use super::*;

/// Five events, cut into chunks that split lines and events.
const EVENT_CHUNKS: [&str; 6] = [
    "id: 0\ndata: zero\n\nid: 1\nda",
    "ta: one\n",
    "\nid: 2\ndata: two\n\n",
    "id: 3\ndata: three\n\nid: 4",
    "\ndata: fo",
    "ur\n\n",
];

#[derive(Default)]
struct FakeHttp {
    body_closed: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl HttpClient for FakeHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let ok = |headers: Vec<Header>, body: Vec<u8>| {
            Ok(HttpResponse {
                status: 200,
                headers,
                body,
            })
        };
        match request.url.rsplit('/').next().unwrap_or_default() {
            "hello" => ok(vec![], b"hello n=42 from the fake\n".to_vec()),
            "echo" => {
                let body = request.body.unwrap_or_default();
                let intact = body == pattern(body.len());
                ok(
                    vec![header("X-Request-Intact", if intact { "1" } else { "0" })],
                    body,
                )
            }
            "refused" => Err(HttpError::Connect {
                detail: "nobody listening".to_owned(),
            }),
            "slow" => {
                tokio::time::sleep(Duration::from_secs(60)).await;
                ok(vec![], vec![])
            }
            other => Err(HttpError::Unexpected {
                detail: format!("the fake has no {other}"),
            }),
        }
    }

    async fn stream(&self, _request: HttpRequest, sink: Arc<BodySink>) -> Result<(), HttpError> {
        sink.on_head(HttpResponseHead {
            status: 200,
            headers: vec![],
        })
        .await;
        for chunk in EVENT_CHUNKS {
            if !sink.on_chunk(chunk.as_bytes().to_vec()).await {
                return Err(HttpError::Cancelled);
            }
        }
        Ok(())
    }

    async fn open(&self, _request: HttpRequest) -> Result<OpenResponse, HttpError> {
        Ok(OpenResponse {
            head: HttpResponseHead {
                status: 200,
                headers: vec![],
            },
            body: Arc::new(FakeBody {
                chunks: Mutex::new(EVENT_CHUNKS.iter().map(|c| c.as_bytes().to_vec()).collect()),
                closed: self.body_closed.clone(),
            }),
        })
    }
}

struct FakeBody {
    chunks: Mutex<VecDeque<Vec<u8>>>,
    closed: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl ResponseBody for FakeBody {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        Ok(self.chunks.lock().unwrap().pop_front())
    }

    fn release(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Ticks {
    seen: Mutex<Vec<u64>>,
    done: AtomicBool,
}

impl TickListener for Ticks {
    fn on_tick(&self, tick: u64) {
        self.seen.lock().unwrap().push(tick);
    }

    fn on_done(&self) {
        self.done.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Events {
    seen: Mutex<Vec<ServerEvent>>,
    /// `Some(error)` once the stream has ended.
    end: Mutex<Option<Option<HttpError>>>,
}

impl EventListener for Events {
    fn on_event(&self, event: ServerEvent) {
        self.seen.lock().unwrap().push(event);
    }

    fn on_end(&self, error: Option<HttpError>) {
        *self.end.lock().unwrap() = Some(error);
    }
}

fn core() -> Arc<Core> {
    Core::new(Arc::new(FakeHttp::default()))
}

/// Polls `future` the way a foreign executor would: from outside the core's runtime.
fn foreign<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(future)
}

async fn until(what: &str, condition: impl Fn() -> bool) {
    for _ in 0..400 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("timed out waiting until {what}");
}

#[test]
fn ping_returns_in_both_runtime_shapes() {
    let core = core();
    foreign(async {
        assert!(core.ping_direct(5).await.starts_with("pong after 5 ms"));
        let spawned = core.ping_spawned(5).await;
        assert!(spawned.contains("ran on [hoard-core]"), "{spawned}");
    });
}

#[test]
fn dropping_a_direct_future_drops_its_work() {
    let core = core();
    foreign(async {
        let slow = tokio::time::timeout(Duration::from_millis(20), core.slow_direct(60_000));
        assert!(slow.await.is_err());
        assert_eq!(core.dropped_count(), 1);
    });
}

#[test]
fn dropping_a_spawned_future_aborts_its_task() {
    let core = core();
    foreign(async {
        let slow = tokio::time::timeout(Duration::from_millis(20), core.slow_spawned(60_000));
        assert!(slow.await.is_err());
        until("the task is aborted", || core.dropped_count() == 1).await;
    });
}

#[test]
fn hello_is_fetched_through_the_trait_and_parsed() {
    let core = core();
    let hello = foreign(core.fetch_hello("http://fake".to_owned())).unwrap();
    assert_eq!(
        hello,
        Hello {
            status: 200,
            greeting: "hello n=42 from the fake".to_owned(),
            n: 42
        }
    );
}

#[test]
fn a_megabyte_survives_the_round_trip() {
    let core = core();
    let report = foreign(core.echo("http://fake".to_owned(), 1 << 20)).unwrap();
    assert_eq!(report.bytes, 1 << 20);
    assert!(report.request_intact && report.response_intact);
}

#[test]
fn a_connect_error_keeps_its_type() {
    let core = core();
    let outcome = foreign(core.outcome_of("http://fake/refused".to_owned()));
    assert_eq!(outcome, "Connect: nobody listening");
}

#[test]
fn cancelling_a_call_waiting_on_http_drops_the_request() {
    let core = core();
    foreign(async {
        let call = tokio::time::timeout(
            Duration::from_millis(20),
            core.slow_http("http://fake".to_owned()),
        );
        assert!(call.await.is_err());
        until("the request is dropped", || core.dropped_count() == 1).await;
    });
}

#[test]
fn ticks_arrive_in_order_and_finish() {
    let core = core();
    let ticks = Arc::new(Ticks::default());
    let _subscription = core.subscribe_ticks(0, 100, ticks.clone());
    foreign(until("the ticks finish", || ticks.done.load(Ordering::SeqCst)));
    assert_eq!(*ticks.seen.lock().unwrap(), (0..100).collect::<Vec<_>>());
    foreign(until("the task ends", || core.active_tasks() == 0));
}

#[test]
fn cancelling_a_subscription_stops_its_task() {
    let core = core();
    let ticks = Arc::new(Ticks::default());
    let subscription = core.subscribe_ticks(1, 0, ticks.clone());
    foreign(until("ticks flow", || ticks.seen.lock().unwrap().len() >= 3));
    assert_eq!(core.active_tasks(), 1);
    subscription.cancel();
    foreign(until("the task ends", || core.active_tasks() == 0));
    assert!(!ticks.done.load(Ordering::SeqCst));
}

fn expected_events() -> Vec<(Option<String>, String)> {
    ["zero", "one", "two", "three", "four"]
        .iter()
        .enumerate()
        .map(|(i, data)| (Some(i.to_string()), (*data).to_owned()))
        .collect()
}

fn watch(shape: StreamShape) -> (Arc<Events>, Arc<AtomicBool>) {
    let http = Arc::new(FakeHttp::default());
    let closed = http.body_closed.clone();
    let core = Core::new(http);
    let events = Arc::new(Events::default());
    let _subscription = core.watch_events("http://fake".to_owned(), shape, events.clone());
    foreign(until("the stream ends", || events.end.lock().unwrap().is_some()));
    foreign(until("the task ends", || core.active_tasks() == 0));
    (events, closed)
}

fn seen(events: &Events) -> Vec<(Option<String>, String)> {
    events
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|e| (e.id.clone(), e.data.clone()))
        .collect()
}

#[test]
fn events_arrive_through_the_push_shape() {
    let (events, _) = watch(StreamShape::Push);
    assert_eq!(seen(&events), expected_events());
    assert_eq!(*events.end.lock().unwrap(), Some(None));
}

#[test]
fn events_arrive_through_the_pull_shape_and_the_body_is_closed() {
    let (events, closed) = watch(StreamShape::Pull);
    assert_eq!(seen(&events), expected_events());
    assert_eq!(*events.end.lock().unwrap(), Some(None));
    assert!(closed.load(Ordering::SeqCst));
}
