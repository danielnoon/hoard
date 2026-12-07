//! Stub core for the spike-android-bindings slice.
//!
//! Everything here exists to answer one question each about UniFFI on Android; none of
//! it is the real core. The shapes that work are written up in `docs/design/core.md`.

pub mod sse;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinHandle};

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------------------------
// The HTTP seam (decision 0005): defined here, implemented by the platform.
// ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<Header>,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct HttpResponseHead {
    pub status: u16,
    pub headers: Vec<Header>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum HttpError {
    /// No connection could be made: refused, unreachable, name not resolved.
    Connect { detail: String },
    Timeout { detail: String },
    Cancelled,
    /// A response arrived but was not what the core can use.
    Protocol { detail: String },
    /// Anything the implementation did not classify, including an exception it threw.
    Unexpected { detail: String },
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect { detail } => write!(f, "connect: {detail}"),
            Self::Timeout { detail } => write!(f, "timeout: {detail}"),
            Self::Cancelled => write!(f, "cancelled"),
            Self::Protocol { detail } => write!(f, "protocol: {detail}"),
            Self::Unexpected { detail } => write!(f, "unexpected: {detail}"),
        }
    }
}

impl std::error::Error for HttpError {}

/// What UniFFI hands over when the foreign implementation throws something that is not
/// an `HttpError`. Without this impl such an exception aborts the process.
impl From<uniffi::UnexpectedUniFFICallbackError> for HttpError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Unexpected { detail: e.reason }
    }
}

#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait HttpClient: Send + Sync {
    /// A whole request and a whole response, both in memory. Upload chunks use this.
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError>;

    /// Streaming response, push shape: the implementation feeds `sink` and returns when
    /// the body ends.
    async fn stream(&self, request: HttpRequest, sink: Arc<BodySink>) -> Result<(), HttpError>;

    /// Streaming response, pull shape: the implementation returns once the response
    /// head has arrived, and the core pulls the body from what it returns.
    async fn open(&self, request: HttpRequest) -> Result<OpenResponse, HttpError>;
}

/// Pull shape: what `HttpClient::open` returns.
///
/// A foreign trait's async method cannot return `Arc<dyn ResponseBody>` directly: with
/// UniFFI 0.33.0 and Rust 1.100.1 that fails to compile ("implementation of
/// `FfiConverterArc` is not general enough"). Inside a record it compiles.
#[derive(Clone, uniffi::Record)]
pub struct OpenResponse {
    pub head: HttpResponseHead,
    pub body: Arc<dyn ResponseBody>,
}

/// Pull shape: the body of an open response, implemented by the platform.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait ResponseBody: Send + Sync {
    /// The next chunk, or `None` at the end of the body.
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError>;
    /// Releases the connection. The core calls it when it stops reading.
    ///
    /// Not named `close`: the Kotlin class UniFFI generates for a trait is
    /// `AutoCloseable`, and a trait method called `close` or `destroy` collides with it.
    fn release(&self);
}

enum SinkItem {
    Head(HttpResponseHead),
    Chunk(Vec<u8>),
}

/// Push shape: where the platform puts a streamed response. Implemented in Rust; the
/// bounded channel behind it is the backpressure.
#[derive(uniffi::Object)]
pub struct BodySink {
    tx: mpsc::Sender<SinkItem>,
}

#[uniffi::export]
impl BodySink {
    /// Returns `false` once the core has stopped listening.
    pub async fn on_head(&self, head: HttpResponseHead) -> bool {
        self.tx.send(SinkItem::Head(head)).await.is_ok()
    }

    /// Returns `false` once the core has stopped listening.
    pub async fn on_chunk(&self, chunk: Vec<u8>) -> bool {
        self.tx.send(SinkItem::Chunk(chunk)).await.is_ok()
    }
}

// ---------------------------------------------------------------------------------
// Listeners: continuous updates from the core to the UI.
// ---------------------------------------------------------------------------------

#[uniffi::export(foreign)]
pub trait TickListener: Send + Sync {
    fn on_tick(&self, tick: u64);
    fn on_done(&self);
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerEvent {
    pub id: Option<String>,
    pub data: String,
    /// How many body chunks the core had received when this event completed.
    pub chunks_seen: u64,
}

#[uniffi::export(foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: ServerEvent);
    /// The stream ended by itself: cleanly (`None`) or with an error. Not called when
    /// the subscription is cancelled.
    fn on_end(&self, error: Option<HttpError>);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StreamShape {
    Push,
    Pull,
}

/// A running stream. Cancelling it, or dropping it, stops the task behind it.
#[derive(uniffi::Object)]
pub struct Subscription {
    abort: AbortHandle,
}

#[uniffi::export]
impl Subscription {
    pub fn cancel(&self) {
        self.abort.abort();
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.abort.abort();
    }
}

// ---------------------------------------------------------------------------------
// The core object.
// ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Hello {
    pub status: u16,
    pub greeting: String,
    /// Parsed in Rust out of the response body.
    pub n: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EchoReport {
    pub bytes: u32,
    pub millis: u64,
    /// The server said the request body it received was the expected pattern.
    pub request_intact: bool,
    /// The response body equals what was sent.
    pub response_intact: bool,
}

#[derive(Default)]
struct Counters {
    /// Futures and tasks that were dropped before they finished.
    dropped: AtomicU64,
    /// Stream tasks currently alive.
    active: AtomicI64,
}

#[derive(uniffi::Object)]
pub struct Core {
    http: Arc<dyn HttpClient>,
    /// `None` only while dropping.
    runtime: Option<Runtime>,
    counters: Arc<Counters>,
}

impl Drop for Core {
    fn drop(&mut self) {
        // A runtime dropped on a thread that is itself inside a runtime panics; this
        // form never blocks.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Runtime shape 1: the exported future runs wherever the foreign side polls it, and
/// UniFFI's `async_runtime = "tokio"` supplies a tokio context for timers and I/O.
#[uniffi::export(async_runtime = "tokio")]
impl Core {
    #[uniffi::constructor]
    pub fn new(http: Arc<dyn HttpClient>) -> Arc<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("hoard-core")
            .enable_time()
            .build()
            .expect("the tokio runtime starts");
        Arc::new(Self {
            http,
            runtime: Some(runtime),
            counters: Arc::default(),
        })
    }

    pub async fn ping_direct(&self, delay_ms: u64) -> String {
        let before = thread_label();
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        format!(
            "pong after {delay_ms} ms; polled on [{before}] then [{}]",
            thread_label()
        )
    }

    pub async fn slow_direct(&self, delay_ms: u64) -> String {
        let mut probe = DropProbe::new(&self.counters);
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        probe.finished = true;
        "finished".to_owned()
    }
}

/// Runtime shape 2: the work is spawned on the core's own runtime, and the exported
/// future only waits for it. Dropping the exported future aborts the task.
#[uniffi::export]
impl Core {
    pub async fn ping_spawned(&self, delay_ms: u64) -> String {
        self.run(async move {
            let before = thread_label();
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            format!(
                "pong after {delay_ms} ms; ran on [{before}] then [{}]",
                thread_label()
            )
        })
        .await
    }

    pub async fn slow_spawned(&self, delay_ms: u64) -> String {
        let counters = self.counters.clone();
        self.run(async move {
            let mut probe = DropProbe::new(&counters);
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            probe.finished = true;
            "finished".to_owned()
        })
        .await
    }

    /// GET `{base_url}/hello` through the platform's client; the number is parsed here.
    pub async fn fetch_hello(&self, base_url: String) -> Result<Hello, HttpError> {
        let http = self.http.clone();
        self.run(async move {
            let response = http.send(get(format!("{base_url}/hello"))).await?;
            let greeting = String::from_utf8_lossy(&response.body).trim().to_owned();
            let n = greeting
                .split_whitespace()
                .find_map(|word| word.strip_prefix("n="))
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| HttpError::Protocol {
                    detail: format!("no n= in {greeting:?}"),
                })?;
            Ok(Hello {
                status: response.status,
                greeting,
                n,
            })
        })
        .await
    }

    /// POST `size` patterned bytes to `{base_url}/echo` and check they come back.
    pub async fn echo(&self, base_url: String, size: u32) -> Result<EchoReport, HttpError> {
        let http = self.http.clone();
        self.run(async move {
            let sent = pattern(size as usize);
            let started = Instant::now();
            let response = http
                .send(HttpRequest {
                    method: "POST".to_owned(),
                    url: format!("{base_url}/echo"),
                    headers: vec![header("content-type", "application/octet-stream")],
                    body: Some(sent.clone()),
                })
                .await?;
            let millis = started.elapsed().as_millis() as u64;
            let request_intact = response
                .headers
                .iter()
                .any(|h| h.name.eq_ignore_ascii_case("x-request-intact") && h.value == "1");
            Ok(EchoReport {
                bytes: size,
                millis,
                request_intact,
                response_intact: response.body == sent,
            })
        })
        .await
    }

    /// GET `url` and describe the outcome, so the app can check which error arrived.
    pub async fn outcome_of(&self, url: String) -> String {
        let http = self.http.clone();
        self.run(async move {
            match http.send(get(url)).await {
                Ok(response) => format!("Ok {}", response.status),
                Err(HttpError::Connect { detail }) => format!("Connect: {detail}"),
                Err(HttpError::Timeout { detail }) => format!("Timeout: {detail}"),
                Err(HttpError::Cancelled) => "Cancelled".to_owned(),
                Err(HttpError::Protocol { detail }) => format!("Protocol: {detail}"),
                Err(HttpError::Unexpected { detail }) => format!("Unexpected: {detail}"),
            }
        })
        .await
    }

    /// GET `{base_url}/slow`, which the server answers after a long wait. For the
    /// cancellation check.
    pub async fn slow_http(&self, base_url: String) -> Result<u16, HttpError> {
        let http = self.http.clone();
        let counters = self.counters.clone();
        self.run(async move {
            let mut probe = DropProbe::new(&counters);
            let response = http.send(get(format!("{base_url}/slow"))).await;
            probe.finished = true;
            Ok(response?.status)
        })
        .await
    }

    pub fn dropped_count(&self) -> u64 {
        self.counters.dropped.load(Ordering::SeqCst)
    }

    pub fn active_tasks(&self) -> i64 {
        self.counters.active.load(Ordering::SeqCst)
    }

    /// Calls `listener` with 0, 1, 2, ... every `interval_ms` (0: as fast as possible),
    /// stopping after `limit` ticks (0: never).
    pub fn subscribe_ticks(
        &self,
        interval_ms: u64,
        limit: u64,
        listener: Arc<dyn TickListener>,
    ) -> Arc<Subscription> {
        let active = ActiveGauge::new(&self.counters);
        self.subscribe(async move {
            let _active = active;
            let mut tick = 0u64;
            while limit == 0 || tick < limit {
                listener.on_tick(tick);
                tick += 1;
                if interval_ms == 0 {
                    tokio::task::yield_now().await;
                } else {
                    tokio::time::sleep(Duration::from_millis(interval_ms)).await;
                }
            }
            listener.on_done();
        })
    }

    /// Reads the event stream at `{base_url}/events` through the platform's client, in
    /// the given shape, and passes each parsed event to `listener`.
    pub fn watch_events(
        &self,
        base_url: String,
        shape: StreamShape,
        listener: Arc<dyn EventListener>,
    ) -> Arc<Subscription> {
        let http = self.http.clone();
        let active = ActiveGauge::new(&self.counters);
        self.subscribe(async move {
            let _active = active;
            let request = HttpRequest {
                method: "GET".to_owned(),
                url: format!("{base_url}/events"),
                headers: vec![header("accept", "text/event-stream")],
                body: None,
            };
            let mut pump = EventPump::new(listener.as_ref());
            let result = match shape {
                StreamShape::Push => events_push(http.as_ref(), request, &mut pump).await,
                StreamShape::Pull => events_pull(http.as_ref(), request, &mut pump).await,
            };
            listener.on_end(result.err());
        })
    }
}

impl Core {
    fn runtime(&self) -> &Runtime {
        self.runtime.as_ref().expect("the runtime lives as long as the core")
    }

    /// Runs `work` on the core's runtime. The returned future can be polled from any
    /// executor, and dropping it aborts the work.
    fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> impl Future<Output = T> + Send + 'static {
        AbortOnDrop(self.runtime().spawn(work))
    }

    fn subscribe(&self, work: impl Future<Output = ()> + Send + 'static) -> Arc<Subscription> {
        let handle = self.runtime().spawn(work);
        Arc::new(Subscription {
            abort: handle.abort_handle(),
        })
    }
}

struct AbortOnDrop<T>(JoinHandle<T>);

impl<T> Future for AbortOnDrop<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|joined| joined.expect("a core task panicked or was aborted while awaited"))
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Counts itself in `Counters::dropped` when dropped before `finished` is set.
struct DropProbe {
    counters: Arc<Counters>,
    finished: bool,
}

impl DropProbe {
    fn new(counters: &Arc<Counters>) -> Self {
        Self {
            counters: counters.clone(),
            finished: false,
        }
    }
}

impl Drop for DropProbe {
    fn drop(&mut self) {
        if !self.finished {
            self.counters.dropped.fetch_add(1, Ordering::SeqCst);
        }
    }
}

struct ActiveGauge(Arc<Counters>);

impl ActiveGauge {
    fn new(counters: &Arc<Counters>) -> Self {
        counters.active.fetch_add(1, Ordering::SeqCst);
        Self(counters.clone())
    }
}

impl Drop for ActiveGauge {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Turns body chunks into events for a listener.
struct EventPump<'a> {
    listener: &'a dyn EventListener,
    parser: sse::SseParser,
    chunks: u64,
}

impl<'a> EventPump<'a> {
    fn new(listener: &'a dyn EventListener) -> Self {
        Self {
            listener,
            parser: sse::SseParser::new(),
            chunks: 0,
        }
    }

    fn head(&self, head: &HttpResponseHead) -> Result<(), HttpError> {
        if head.status == 200 {
            Ok(())
        } else {
            Err(HttpError::Protocol {
                detail: format!("event stream answered {}", head.status),
            })
        }
    }

    fn chunk(&mut self, chunk: &[u8]) {
        self.chunks += 1;
        for event in self.parser.feed(chunk) {
            self.listener.on_event(ServerEvent {
                id: event.id,
                data: event.data,
                chunks_seen: self.chunks,
            });
        }
    }

    fn item(&mut self, item: SinkItem) -> Result<(), HttpError> {
        match item {
            SinkItem::Head(head) => self.head(&head),
            SinkItem::Chunk(chunk) => {
                self.chunk(&chunk);
                Ok(())
            }
        }
    }
}

async fn events_push(
    http: &dyn HttpClient,
    request: HttpRequest,
    pump: &mut EventPump<'_>,
) -> Result<(), HttpError> {
    // Small on purpose: a full channel suspends the platform's `on_chunk` call.
    let (tx, mut rx) = mpsc::channel(4);
    let call = http.stream(request, Arc::new(BodySink { tx }));
    tokio::pin!(call);
    loop {
        tokio::select! {
            biased;
            item = rx.recv() => match item {
                Some(item) => pump.item(item)?,
                // The platform let go of the sink without finishing the call.
                None => return (&mut call).await,
            },
            // The foreign side may keep its reference to the sink until its garbage
            // collector runs, so the end of the body is the call returning, not the
            // channel closing.
            finished = &mut call => {
                while let Ok(item) = rx.try_recv() {
                    pump.item(item)?;
                }
                return finished;
            }
        }
    }
}

async fn events_pull(
    http: &dyn HttpClient,
    request: HttpRequest,
    pump: &mut EventPump<'_>,
) -> Result<(), HttpError> {
    let response = http.open(request).await?;
    let body = ReleaseOnDrop(response.body);
    pump.head(&response.head)?;
    while let Some(chunk) = body.0.next_chunk().await? {
        pump.chunk(&chunk);
    }
    Ok(())
}

/// Dropping the last Rust reference to a foreign object only frees its handle; the
/// foreign object learns nothing. So the connection is released explicitly.
struct ReleaseOnDrop(Arc<dyn ResponseBody>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.release();
    }
}

fn get(url: String) -> HttpRequest {
    HttpRequest {
        method: "GET".to_owned(),
        url,
        headers: Vec::new(),
        body: None,
    }
}

fn header(name: &str, value: &str) -> Header {
    Header {
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

/// The bytes the echo check sends. `server.py` knows the same pattern.
pub fn pattern(size: usize) -> Vec<u8> {
    (0..size).map(|i| ((i * 31 + 7) & 0xff) as u8).collect()
}

fn thread_label() -> String {
    let thread = std::thread::current();
    thread.name().unwrap_or("unnamed").to_owned()
}

#[cfg(test)]
mod tests;
