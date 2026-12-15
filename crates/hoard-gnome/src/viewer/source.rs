//! The app's own GStreamer source for `hoard://` addresses: an item's file read through
//! the core's HTTP client with Range requests (docs/design/gnome.md, Video and audio;
//! decision 0064).
//!
//! A `hoard://` address is a key into a registry of what to read, filled by the viewer
//! before it hands the address to the player and emptied when it lets go of it.
//!
//! The element is a `BaseSrc` that knows the file's size and is seekable, so a demuxer
//! reads it in pull mode at whatever offsets it likes. Reads happen on GStreamer's
//! streaming thread, which waits on a condition variable; the response is read by a
//! task on the core's runtime that adds what arrives to the shared state. One response
//! stays open while the reads follow on from each other; a read at another offset drops
//! it and opens one there. The task reads only while the streaming thread waits for more
//! than it has, so it never reads past what was asked for by more than one chunk.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt;
use gst::glib;
use gst::prelude::*;
use gst::subclass::prelude::*;
use gst_base::prelude::*;
use gst_base::subclass::prelude::*;
use gstreamer as gst;
use gstreamer_base as gst_base;
use hoard_core::api::REQUEST_TIMEOUT;
use hoard_core::http::{Body, HttpClient, HttpHeader, HttpRequest, StreamTimeouts};
use hoard_core::runtime::{Core, Task};

/// The scheme of the element's addresses.
pub const SCHEME: &str = "hoard";

/// The name of the details of the element's errors: the file could not be read. GstPlay
/// passes an error's details on, where it does not pass the error's domain.
pub const READ_FAILED: &str = "hoard-read-failed";

/// What a `hoard://` address reads.
#[derive(Clone)]
pub struct Source {
    /// The file's request, its token's header included when there is one.
    pub request: HttpRequest,
    /// The file's size in bytes.
    pub size: u64,
    pub http: Arc<dyn HttpClient>,
    pub core: Arc<Core>,
}

static REGISTRY: LazyLock<Mutex<HashMap<u64, Source>>> = LazyLock::new(Default::default);
static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

/// A source in the registry, under an address of its own, until this is dropped.
pub struct Registered {
    key: u64,
}

impl Registered {
    /// The address that reads it.
    pub fn uri(&self) -> String {
        format!("{SCHEME}://{}", self.key)
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        lock(&REGISTRY).remove(&self.key);
    }
}

/// Puts `source` in the registry.
pub fn register(source: Source) -> Registered {
    let key = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
    lock(&REGISTRY).insert(key, source);
    Registered { key }
}

/// The key of a `hoard://` address.
fn key_of(uri: &str) -> Option<u64> {
    uri.strip_prefix(SCHEME)?.strip_prefix("://")?.parse().ok()
}

/// Registers the element in the process, once; after `gst::init`.
pub fn register_element() -> Result<(), glib::BoolError> {
    static REGISTERED: LazyLock<Result<(), glib::BoolError>> = LazyLock::new(|| {
        gst::Element::register(
            None,
            "hoardsrc",
            gst::Rank::PRIMARY,
            HoardSrc::static_type(),
        )
    });
    REGISTERED.clone()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere while holding it leaves data that is still whole.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

glib::wrapper! {
    /// The `hoardsrc` element.
    pub struct HoardSrc(ObjectSubclass<imp::HoardSrc>)
        @extends gst_base::BaseSrc, gst::Element, gst::Object,
        @implements gst::URIHandler;
}

/// How a response's reading ended.
#[derive(Clone, Debug)]
enum End {
    /// The server completed the body.
    Finished,
    Failed(String),
}

/// The response being read.
struct Open {
    /// Tells the task that its data is still wanted.
    generation: u64,
    /// The offset in the file of `bytes`' first byte.
    offset: u64,
    /// Arrived and not yet handed out.
    bytes: Vec<u8>,
    /// How many bytes the streaming thread is waiting for.
    wanted: usize,
    end: Option<End>,
    /// Whether a read was served from it, so that it has been open for a while.
    served: bool,
    /// Wakes the task when `wanted` has grown.
    demand: UnboundedSender<()>,
    /// The task that reads it; dropping it stops the task and releases the body.
    _task: Task,
}

#[derive(Default)]
struct State {
    /// Set by `unlock`: a read waiting returns at once.
    flushing: bool,
    open: Option<Open>,
    generation: u64,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Notified when the open response's data or end changes, and on `unlock`.
    changed: Condvar,
}

/// Why a read gave no bytes.
#[derive(Debug, PartialEq, Eq)]
enum Unread {
    Flushing,
    Eos,
    Failed(String),
}

impl Shared {
    /// Opens a response at `offset`, which replaces the one open.
    fn open(self: &Arc<Self>, state: &mut State, source: &Source, offset: u64) {
        state.generation += 1;
        let generation = state.generation;
        let (demand, demanded) = unbounded();
        let mut request = source.request.clone();
        request
            .headers
            .push(HttpHeader::new("Range", format!("bytes={offset}-")));
        let task = source.core.spawn(read(
            source.http.clone(),
            request,
            offset,
            generation,
            self.clone(),
            demanded,
        ));
        state.open = Some(Open {
            generation,
            offset,
            bytes: Vec::new(),
            wanted: 0,
            end: None,
            served: false,
            demand,
            _task: task,
        });
    }

    /// Runs `f` on the open response if it is still `generation`'s, and wakes the
    /// streaming thread; `None` if it is not.
    fn with_open<T>(&self, generation: u64, f: impl FnOnce(&mut Open) -> T) -> Option<T> {
        let mut state = lock(&self.state);
        let open = state
            .open
            .as_mut()
            .filter(|open| open.generation == generation)?;
        let result = f(open);
        self.changed.notify_all();
        Some(result)
    }

    /// `length` bytes from `offset` of a file of `size`: fewer only at its end.
    fn read(
        self: &Arc<Self>,
        source: &Source,
        offset: u64,
        length: usize,
    ) -> Result<Vec<u8>, Unread> {
        let mut state = lock(&self.state);
        if state.flushing {
            return Err(Unread::Flushing);
        }
        if offset >= source.size {
            return Err(Unread::Eos);
        }
        let length = length.min(usize::try_from(source.size - offset).unwrap_or(usize::MAX));
        if state.open.as_ref().map(|open| open.offset) != Some(offset) {
            state.open = None;
            self.open(&mut state, source, offset);
        }
        let mut reopened = false;
        loop {
            if state.flushing {
                return Err(Unread::Flushing);
            }
            let open = state.open.as_mut().expect("a response is open");
            if open.wanted < length {
                open.wanted = length;
                // The task is gone only once it has ended, which `end` then says.
                let _ = open.demand.unbounded_send(());
            }
            if open.bytes.len() >= length {
                let bytes: Vec<u8> = open.bytes.drain(..length).collect();
                open.offset += length as u64;
                open.wanted = 0;
                open.served = true;
                return Ok(bytes);
            }
            match open.end.clone() {
                None => {}
                Some(End::Finished) => {
                    let had = open.bytes.len() as u64;
                    return Err(Unread::Failed(format!(
                        "the file ended at byte {} of {}",
                        offset + had,
                        source.size
                    )));
                }
                // A response that has been open a while may have been dropped by the
                // server while the player was paused: one more try, from here.
                Some(End::Failed(_)) if open.served && !reopened => {
                    reopened = true;
                    state.open = None;
                    self.open(&mut state, source, offset);
                    continue;
                }
                Some(End::Failed(reason)) => return Err(Unread::Failed(reason)),
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn set_flushing(&self, flushing: bool) {
        lock(&self.state).flushing = flushing;
        self.changed.notify_all();
    }

    fn close(&self) {
        lock(&self.state).open = None;
        self.changed.notify_all();
    }
}

/// Reads one response, on the core's runtime, adding what arrives to the open response
/// while it is still `generation` and wants more.
async fn read(
    http: Arc<dyn HttpClient>,
    request: HttpRequest,
    offset: u64,
    generation: u64,
    shared: Arc<Shared>,
    mut demanded: UnboundedReceiver<()>,
) {
    let timeouts = StreamTimeouts {
        head: REQUEST_TIMEOUT,
        idle: REQUEST_TIMEOUT,
    };
    let finish = |end: End| {
        shared.with_open(generation, |open| open.end = Some(end));
    };
    let response = match http.open(request, timeouts).await {
        Ok(response) => response,
        Err(error) => return finish(End::Failed(error.to_string())),
    };
    let status = response.head.status;
    let mut body = Body::new(response.body);
    // A 200 is the whole file, which is what was asked for only from its start.
    if !(status == 206 || (status == 200 && offset == 0)) {
        body.release();
        return finish(End::Failed(format!("the server answered {status}")));
    }
    loop {
        loop {
            match shared.with_open(generation, |open| open.bytes.len() < open.wanted) {
                None => return,
                Some(true) => break,
                Some(false) => {
                    if demanded.next().await.is_none() {
                        return;
                    }
                }
            }
        }
        match body.next_chunk().await {
            Ok(Some(chunk)) => {
                if shared
                    .with_open(generation, |open| open.bytes.extend_from_slice(&chunk))
                    .is_none()
                {
                    return;
                }
            }
            Ok(None) => return finish(End::Finished),
            Err(error) => return finish(End::Failed(error.to_string())),
        }
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct HoardSrc {
        /// The registry's key, from the address.
        key: Mutex<Option<u64>>,
        /// What is read, from `start` to `stop`.
        source: Mutex<Option<Source>>,
        shared: Arc<Shared>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HoardSrc {
        const NAME: &'static str = "HoardSrc";
        type Type = super::HoardSrc;
        type ParentType = gst_base::BaseSrc;
        type Interfaces = (gst::URIHandler,);
    }

    impl ObjectImpl for HoardSrc {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_format(gst::Format::Bytes);
        }
    }

    impl GstObjectImpl for HoardSrc {}

    impl ElementImpl for HoardSrc {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static METADATA: LazyLock<gst::subclass::ElementMetadata> = LazyLock::new(|| {
                gst::subclass::ElementMetadata::new(
                    "Hoard source",
                    "Source/File",
                    "Reads an item's file from a Hoard library",
                    "Hoard",
                )
            });
            Some(&*METADATA)
        }

        fn pad_templates() -> &'static [gst::PadTemplate] {
            static TEMPLATES: LazyLock<Vec<gst::PadTemplate>> = LazyLock::new(|| {
                vec![
                    gst::PadTemplate::new(
                        "src",
                        gst::PadDirection::Src,
                        gst::PadPresence::Always,
                        &gst::Caps::new_any(),
                    )
                    .expect("the source pad's template"),
                ]
            });
            TEMPLATES.as_ref()
        }
    }

    impl BaseSrcImpl for HoardSrc {
        fn start(&self) -> Result<(), gst::ErrorMessage> {
            let key = *lock(&self.key);
            let source = key.and_then(|key| lock(&REGISTRY).get(&key).cloned());
            let Some(source) = source else {
                return Err(gst::error_msg!(
                    gst::ResourceError::NotFound,
                    ["no file is registered for this address"]
                ));
            };
            *lock(&self.source) = Some(source);
            self.shared.set_flushing(false);
            Ok(())
        }

        fn stop(&self) -> Result<(), gst::ErrorMessage> {
            self.shared.close();
            *lock(&self.source) = None;
            Ok(())
        }

        fn is_seekable(&self) -> bool {
            true
        }

        fn size(&self) -> Option<u64> {
            lock(&self.source).as_ref().map(|source| source.size)
        }

        fn fill(
            &self,
            offset: u64,
            length: u32,
            buffer: &mut gst::BufferRef,
        ) -> Result<gst::FlowSuccess, gst::FlowError> {
            let Some(source) = lock(&self.source).clone() else {
                return Err(gst::FlowError::Flushing);
            };
            match self.shared.read(&source, offset, length as usize) {
                Ok(bytes) => {
                    buffer.set_size(bytes.len());
                    let mut map = buffer.map_writable().map_err(|_| gst::FlowError::Error)?;
                    map.copy_from_slice(&bytes);
                    Ok(gst::FlowSuccess::Ok)
                }
                Err(Unread::Flushing) => Err(gst::FlowError::Flushing),
                Err(Unread::Eos) => Err(gst::FlowError::Eos),
                Err(Unread::Failed(reason)) => {
                    gst::element_imp_error!(
                        self,
                        gst::ResourceError::Read,
                        ("{}", reason),
                        ["reading {} bytes at {}", length, offset],
                        details: gst::Structure::new_empty(READ_FAILED)
                    );
                    Err(gst::FlowError::Error)
                }
            }
        }

        fn unlock(&self) -> Result<(), gst::ErrorMessage> {
            self.shared.set_flushing(true);
            Ok(())
        }

        fn unlock_stop(&self) -> Result<(), gst::ErrorMessage> {
            self.shared.set_flushing(false);
            Ok(())
        }
    }

    impl URIHandlerImpl for HoardSrc {
        const URI_TYPE: gst::URIType = gst::URIType::Src;

        fn protocols() -> &'static [&'static str] {
            &[SCHEME]
        }

        fn uri(&self) -> Option<String> {
            lock(&self.key).map(|key| format!("{SCHEME}://{key}"))
        }

        fn set_uri(&self, uri: &str) -> Result<(), glib::Error> {
            let key = key_of(uri).ok_or_else(|| {
                glib::Error::new(
                    gst::URIError::BadUri,
                    &format!("not a Hoard address: {uri}"),
                )
            })?;
            *lock(&self.key) = Some(key);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use hoard_core::http::HttpMethod;
    use hoard_core::http::testing::{MemoryHttpClient, Route, ScriptedServer};

    use super::*;

    /// A bound that turns a hang into a failure.
    const LIMIT: Duration = Duration::from_secs(10);

    struct Fixture {
        core: Arc<Core>,
        server: Arc<ScriptedServer>,
        element: gst::Element,
        sink: gst::Pad,
        bus: gst::Bus,
        _registered: Registered,
    }

    impl Fixture {
        /// The element reading `/file` of a server with `route`, `size` bytes long,
        /// with the request's `headers`; its pad active in pull mode.
        fn new(route: Route, size: u64, headers: Vec<HttpHeader>) -> Fixture {
            gst::init().unwrap();
            register_element().unwrap();
            let core = Arc::new(Core::new().unwrap());
            let server = Arc::new(
                core.block_on(ScriptedServer::start(vec![route]))
                    .unwrap()
                    .unwrap(),
            );
            let mut request = HttpRequest::new(HttpMethod::Get, server.url("/file"));
            request.headers = headers;
            let registered = register(Source {
                request,
                size,
                http: Arc::new(MemoryHttpClient::new()),
                core: core.clone(),
            });
            let element = gst::Element::make_from_uri(gst::URIType::Src, &registered.uri(), None)
                .expect("the element is made from its address");
            let bus = gst::Bus::new();
            element.set_bus(Some(&bus));
            let sink = gst::Pad::builder(gst::PadDirection::Sink).build();
            element.static_pad("src").unwrap().link(&sink).unwrap();
            sink.activate_mode(gst::PadMode::Pull, true).unwrap();
            Fixture {
                core,
                server,
                element,
                sink,
                bus,
                _registered: registered,
            }
        }

        fn pull(&self, offset: u64, length: u32) -> Result<Vec<u8>, gst::FlowError> {
            let buffer = self.sink.pull_range(offset, length)?;
            Ok(buffer.map_readable().unwrap().to_vec())
        }

        fn ranges(&self) -> Vec<String> {
            self.server
                .requests()
                .iter()
                .map(|request| request.header_values("range").collect::<Vec<_>>().join(","))
                .collect()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.sink.activate_mode(gst::PadMode::Pull, false);
            let _ = &self.element;
        }
    }

    fn file(status: u16) -> Route {
        Route::new("/file")
            .sized(status, 10)
            .chunk(b"0123456789")
            .finish()
    }

    #[test]
    fn two_sequential_reads_use_one_request() {
        let fixture = Fixture::new(file(206), 10, Vec::new());
        assert_eq!(fixture.pull(0, 4).unwrap(), b"0123");
        assert_eq!(fixture.pull(4, 4).unwrap(), b"4567");
        assert_eq!(fixture.ranges(), ["bytes=0-"]);
    }

    #[test]
    fn a_read_elsewhere_opens_a_second_request_there() {
        let fixture = Fixture::new(file(206), 10, Vec::new());
        assert_eq!(fixture.pull(0, 4).unwrap(), b"0123");
        // The scripted server sends the same bytes whatever the range: what comes is
        // the new response's start.
        assert_eq!(fixture.pull(6, 4).unwrap(), b"0123");
        assert_eq!(fixture.ranges(), ["bytes=0-", "bytes=6-"]);
    }

    #[test]
    fn a_read_at_the_end_is_eos() {
        let fixture = Fixture::new(file(206), 10, Vec::new());
        assert_eq!(fixture.pull(10, 4), Err(gst::FlowError::Eos));
        assert!(fixture.server.requests().is_empty());
    }

    /// The error the element posted, with its message.
    fn posted_error(bus: &gst::Bus) -> (glib::Error, String, Option<String>) {
        let message = bus
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(LIMIT.as_secs()),
                &[gst::MessageType::Error],
            )
            .expect("an error is posted");
        let gst::MessageView::Error(error) = message.view() else {
            unreachable!()
        };
        let text = error.error().message().to_owned();
        let details = error.details().map(|details| details.name().to_string());
        (error.error(), text, details)
    }

    #[test]
    fn a_failed_response_is_a_read_error_with_its_reason() {
        let fixture = Fixture::new(Route::new("/file").sized(500, 0).finish(), 10, Vec::new());
        assert_eq!(fixture.pull(0, 4), Err(gst::FlowError::Error));
        let (error, text, details) = posted_error(&fixture.bus);
        assert!(error.matches(gst::ResourceError::Read), "{error:?}");
        assert!(text.contains("500"), "{text}");
        assert_eq!(details.as_deref(), Some(READ_FAILED));
    }

    #[test]
    fn a_short_body_is_a_read_error() {
        let route = Route::new("/file").sized(206, 4).chunk(b"0123").finish();
        let fixture = Fixture::new(route, 10, Vec::new());
        assert_eq!(fixture.pull(0, 8), Err(gst::FlowError::Error));
        let (error, text, _) = posted_error(&fixture.bus);
        assert!(error.matches(gst::ResourceError::Read), "{error:?}");
        assert!(text.contains("byte 4 of 10"), "{text}");
    }

    #[test]
    fn the_requests_headers_are_sent() {
        let token = HttpHeader::new("Authorization", "Bearer device-token");
        let fixture = Fixture::new(file(206), 10, vec![token]);
        fixture.pull(0, 4).unwrap();
        let requests = fixture.server.requests();
        assert_eq!(
            requests[0]
                .header_values("authorization")
                .collect::<Vec<_>>(),
            ["Bearer device-token"]
        );
        assert_eq!(fixture.ranges(), ["bytes=0-"]);
    }

    #[test]
    fn unlocking_ends_a_read_in_flight() {
        let route = Route::new("/file")
            .sized(206, 10)
            .gate(1)
            .chunk(b"0123456789")
            .finish();
        let fixture = Arc::new(Fixture::new(route, 10, Vec::new()));
        let (done, finished) = mpsc::channel();
        let reader = std::thread::spawn({
            let fixture = fixture.clone();
            move || done.send(fixture.pull(0, 4)).unwrap()
        });
        let server = fixture.server.clone();
        fixture
            .core
            .block_on(async move { server.wait_for_gate(1, LIMIT).await })
            .unwrap()
            .unwrap();
        // Deactivating the pad flushes the element, which unlocks the read.
        fixture
            .sink
            .activate_mode(gst::PadMode::Pull, false)
            .unwrap();
        assert_eq!(
            finished.recv_timeout(LIMIT).unwrap(),
            Err(gst::FlowError::Flushing)
        );
        reader.join().unwrap();
    }

    #[test]
    fn an_address_gives_its_key() {
        assert_eq!(key_of("hoard://12"), Some(12));
        assert_eq!(key_of("hoard://x"), None);
        assert_eq!(key_of("http://12"), None);
    }
}
