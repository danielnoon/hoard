//! The app's own GStreamer source for `hoard://` addresses: an item's file read through
//! the core's HTTP client with Range requests (docs/design/gnome.md, Video and audio;
//! decision 0065).
//!
//! A `hoard://` address is a key into a registry of what to read, filled by the viewer
//! before it hands the address to the player and emptied when it lets go of it.
//!
//! The element is a `BaseSrc` that knows the file's size and is seekable, so a demuxer
//! reads it in pull mode at whatever offsets it likes. Reads happen on GStreamer's
//! streaming thread, which waits on a condition variable; the response is read by a
//! task on the core's runtime that adds what arrives to the shared state. One response
//! stays open while the reads follow on from each other: a read of bytes already
//! arrived, or a little ahead of them ([`SKIP`]), is served from it, reading forward
//! and discarding what is skipped; a read behind it or further ahead drops it and opens
//! one there. The task reads only while the streaming thread waits for more than it
//! has, so it never reads past what was asked for by more than one chunk.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError, Weak};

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
use hoard_core::http::{Body, HttpClient, HttpError, HttpHeader, HttpRequest, StreamTimeouts};
use hoard_core::runtime::{Core, Task};

use super::shown::FileFailure;

/// The scheme of the element's addresses.
pub const SCHEME: &str = "hoard";

/// The name of the details of the element's errors: the file could not be read. GstPlay
/// passes an error's details on, where it does not pass the error's domain. Their field
/// `reason` is the [`FileFailure`]'s name.
pub const READ_FAILED: &str = "hoard-read-failed";

/// How far ahead of the open response a read may be and still be read from it, by
/// reading forward and discarding what lies between: cheaper than a new request for
/// the small skips a demuxer makes.
const SKIP: u64 = 256 * 1024;

/// What a `hoard://` address reads.
pub struct Source {
    /// The file's request, its token's header included when there is one.
    pub request: HttpRequest,
    /// The file's size in bytes.
    pub size: u64,
    pub http: Arc<dyn HttpClient>,
    pub core: Arc<Core>,
}

static REGISTRY: LazyLock<Mutex<HashMap<u64, Arc<Source>>>> = LazyLock::new(Default::default);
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
    lock(&REGISTRY).insert(key, Arc::new(source));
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
    /// Why, and the words for the log.
    Failed(FileFailure, String),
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
    Failed(FileFailure, String),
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
        // The task holds the shared state weakly: the state holds the task.
        let task = source.core.spawn(read(
            source.http.clone(),
            request,
            offset,
            generation,
            Arc::downgrade(self),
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
        let reads_on = state
            .open
            .as_ref()
            .is_some_and(|open| offset >= open.offset && offset - open.offset <= SKIP);
        if !reads_on {
            state.open = None;
            self.open(&mut state, source, offset);
        }
        let mut reopened = false;
        loop {
            if state.flushing {
                return Err(Unread::Flushing);
            }
            // Closed by `stop` while it waited, which may come with no flush after it.
            let Some(open) = state.open.as_mut() else {
                return Err(Unread::Flushing);
            };
            // What lies before the read is discarded once it has arrived.
            let skip = (offset - open.offset) as usize;
            let needed = skip + length;
            if open.wanted < needed {
                open.wanted = needed;
                // The task is gone only once it has ended, which `end` then says.
                let _ = open.demand.unbounded_send(());
            }
            if open.bytes.len() >= needed {
                open.bytes.drain(..skip);
                let bytes: Vec<u8> = open.bytes.drain(..length).collect();
                open.offset = offset + length as u64;
                open.wanted = 0;
                open.served = true;
                return Ok(bytes);
            }
            match open.end.clone() {
                None => {}
                Some(End::Finished) => {
                    let text = format!(
                        "the file ended at byte {} of {}",
                        open.offset + open.bytes.len() as u64,
                        source.size
                    );
                    return Err(Unread::Failed(FileFailure::Other, text));
                }
                // A response that has been open a while may have been dropped by the
                // server while the player was paused: one more try, from here.
                Some(End::Failed(..)) if open.served && !reopened => {
                    reopened = true;
                    state.open = None;
                    self.open(&mut state, source, offset);
                    continue;
                }
                Some(End::Failed(failure, text)) => return Err(Unread::Failed(failure, text)),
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

/// Runs `f` on the open response if the shared state is still there and its response
/// is still `generation`'s.
fn with_open<T>(
    shared: &Weak<Shared>,
    generation: u64,
    f: impl FnOnce(&mut Open) -> T,
) -> Option<T> {
    shared.upgrade()?.with_open(generation, f)
}

/// Where the body of a 206 starts, from its `Content-Range` (`bytes 6-9/10`).
fn range_start(content_range: &str) -> Option<u64> {
    content_range
        .trim()
        .strip_prefix("bytes ")?
        .split_once('-')?
        .0
        .trim()
        .parse()
        .ok()
}

/// Reads one response, on the core's runtime, adding what arrives to the open response
/// while it is still `generation` and wants more.
async fn read(
    http: Arc<dyn HttpClient>,
    request: HttpRequest,
    offset: u64,
    generation: u64,
    shared: Weak<Shared>,
    mut demanded: UnboundedReceiver<()>,
) {
    let timeouts = StreamTimeouts {
        head: REQUEST_TIMEOUT,
        idle: REQUEST_TIMEOUT,
    };
    let finish = |end: End| {
        with_open(&shared, generation, |open| open.end = Some(end));
    };
    let failed = |error: HttpError| End::Failed(FileFailure::of_error(&error), error.to_string());
    let response = match http.open(request, timeouts).await {
        Ok(response) => response,
        Err(error) => return finish(failed(error)),
    };
    let status = response.head.status;
    let mut body = Body::new(response.body);
    // A 200 is the whole file, which is what was asked for only from its start.
    if !(status == 206 || (status == 200 && offset == 0)) {
        body.release();
        let text = format!("the server answered {status}");
        return finish(End::Failed(FileFailure::of_status(status), text));
    }
    // A 206 says where its bytes start; they must be the ones asked for.
    if status == 206
        && let Some(content_range) = response.head.header_values("content-range").next()
        && range_start(content_range) != Some(offset)
    {
        body.release();
        let text = format!("the server sent {content_range} for bytes from {offset}");
        return finish(End::Failed(FileFailure::Other, text));
    }
    loop {
        loop {
            match with_open(&shared, generation, |open| open.bytes.len() < open.wanted) {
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
                if with_open(&shared, generation, |open| {
                    open.bytes.extend_from_slice(&chunk)
                })
                .is_none()
                {
                    return;
                }
            }
            Ok(None) => return finish(End::Finished),
            Err(error) => return finish(failed(error)),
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
        source: Mutex<Option<Arc<Source>>>,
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

        fn dispose(&self) {
            // Drops a response left open, and the task reading it, if `stop` never ran.
            self.shared.close();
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
                Err(Unread::Failed(failure, text)) => {
                    gst::element_imp_error!(
                        self,
                        gst::ResourceError::Read,
                        ("{}", text),
                        ["reading {} bytes at {}", length, offset],
                        details: gst::Structure::builder(READ_FAILED)
                            .field("reason", failure.name())
                            .build()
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
    const LIMIT: Duration = hoard_core::http::testing::HANG;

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
            Fixture::reading(None, route, size, headers)
        }

        /// As [`Fixture::new`], reading `url` in place of the server's `/file`.
        fn reading(
            url: Option<&str>,
            route: Route,
            size: u64,
            headers: Vec<HttpHeader>,
        ) -> Fixture {
            gst::init().unwrap();
            register_element().unwrap();
            let core = Arc::new(Core::new().unwrap());
            let server = Arc::new(
                core.block_on(ScriptedServer::start(vec![route]))
                    .unwrap()
                    .unwrap(),
            );
            let url = url.map_or_else(|| server.url("/file"), str::to_owned);
            let mut request = HttpRequest::new(HttpMethod::Get, url);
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
    fn a_read_behind_opens_a_second_request_there() {
        let fixture = Fixture::new(file(206), 10, Vec::new());
        assert_eq!(fixture.pull(6, 4).unwrap(), b"0123");
        // The scripted server sends the same bytes whatever the range: what comes is
        // the new response's start.
        assert_eq!(fixture.pull(0, 4).unwrap(), b"0123");
        assert_eq!(fixture.ranges(), ["bytes=6-", "bytes=0-"]);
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
    fn the_read_errors_details_say_why() {
        let reason = |fixture: &Fixture| {
            assert_eq!(fixture.pull(0, 4), Err(gst::FlowError::Error));
            let message = fixture
                .bus
                .timed_pop_filtered(
                    gst::ClockTime::from_nseconds(LIMIT.as_nanos() as u64),
                    &[gst::MessageType::Error],
                )
                .expect("an error is posted");
            let gst::MessageView::Error(error) = message.view() else {
                unreachable!("only errors are popped");
            };
            let details = error.details().expect("the error has details");
            assert_eq!(details.name(), READ_FAILED);
            FileFailure::of_name(details.get::<&str>("reason").expect("a reason"))
        };
        for (status, failure) in [
            (401, FileFailure::DeviceRevoked),
            (500, FileFailure::Other),
        ] {
            let route = Route::new("/file").sized(status, 0).finish();
            let fixture = Fixture::new(route, 10, Vec::new());
            assert_eq!(reason(&fixture), failure, "{status}");
        }
        // Nothing listens at port 1: the connection is refused.
        let url = Some("http://127.0.0.1:1/file");
        let fixture = Fixture::reading(url, file(206), 10, Vec::new());
        assert_eq!(reason(&fixture), FileFailure::NoAnswer);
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

    // A client of its own for what the scripted server cannot do: a different answer
    // for each request, a body that fails part way, a body that never ends.

    use std::collections::VecDeque;
    use std::future::Future;
    use std::pin::Pin;

    use hoard_core::http::{HttpError, HttpResponse, HttpResponseHead, OpenResponse, ResponseBody};

    /// The fake file's byte at `index`.
    fn byte(index: u64) -> u8 {
        (index % 251) as u8
    }

    fn bytes(from: u64, to: u64) -> Vec<u8> {
        (from..to).map(byte).collect()
    }

    const CHUNK: u64 = 4096;

    /// How the fake client answers one request.
    #[derive(Clone, Copy, Debug)]
    enum Answer {
        /// A 206 of the file from the range's start, in chunks of [`CHUNK`].
        Good,
        /// A 206 of this many bytes from the range's start, then a lost connection.
        FailAfter(u64),
        /// This status with the whole file, as a server that ignores the range sends.
        Whole(u16),
        /// A 206 whose `Content-Range` starts here, with the file from here.
        StartsAt(u64),
        /// A 206 whose body sends nothing until it is released.
        Hang,
    }

    type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

    struct FakeClient {
        size: u64,
        /// The answers to the next requests, in order; [`Answer::Good`] after them.
        answers: Mutex<VecDeque<Answer>>,
        /// The offset each request asked for.
        ranges: Mutex<Vec<u64>>,
        opened: mpsc::Sender<u64>,
        released: mpsc::Sender<()>,
    }

    struct FakeBody {
        chunks: Mutex<VecDeque<Result<Vec<u8>, HttpError>>>,
        hang: bool,
        released: mpsc::Sender<()>,
    }

    impl ResponseBody for FakeBody {
        fn next_chunk<'life0, 'async_trait>(
            &'life0 self,
        ) -> Boxed<'async_trait, Result<Option<Vec<u8>>, HttpError>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let next = lock(&self.chunks).pop_front();
            let hang = self.hang;
            Box::pin(async move {
                match next {
                    Some(chunk) => chunk.map(Some),
                    None if hang => std::future::pending().await,
                    None => Ok(None),
                }
            })
        }

        fn release(&self) {
            let _ = self.released.send(());
        }
    }

    impl HttpClient for FakeClient {
        fn send<'life0, 'async_trait>(
            &'life0 self,
            _: HttpRequest,
            _: Duration,
        ) -> Boxed<'async_trait, Result<HttpResponse, HttpError>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            unreachable!("the source only opens")
        }

        fn open<'life0, 'async_trait>(
            &'life0 self,
            request: HttpRequest,
            _: StreamTimeouts,
        ) -> Boxed<'async_trait, Result<OpenResponse, HttpError>>
        where
            'life0: 'async_trait,
            Self: 'async_trait,
        {
            let offset: u64 = request
                .headers
                .iter()
                .find(|header| header.name == "Range")
                .and_then(|header| header.value.strip_prefix("bytes="))
                .and_then(|value| value.strip_suffix('-'))
                .and_then(|value| value.parse().ok())
                .expect("a range from an offset");
            lock(&self.ranges).push(offset);
            let answer = lock(&self.answers).pop_front().unwrap_or(Answer::Good);
            let size = self.size;
            let chunks = |from: u64, to: u64| {
                let mut chunks = VecDeque::new();
                let mut at = from;
                while at < to {
                    let end = (at + CHUNK).min(to);
                    chunks.push_back(Ok(bytes(at, end)));
                    at = end;
                }
                chunks
            };
            let (status, start, mut body) = match answer {
                Answer::Good | Answer::Hang => (206, offset, chunks(offset, size)),
                Answer::FailAfter(length) => (206, offset, chunks(offset, offset + length)),
                Answer::Whole(status) => (status, 0, chunks(0, size)),
                Answer::StartsAt(start) => (206, start, chunks(start, size)),
            };
            if let Answer::FailAfter(_) = answer {
                body.push_back(Err(HttpError::ConnectionLost {
                    detail: "the connection broke".into(),
                }));
            }
            let hang = matches!(answer, Answer::Hang);
            if hang {
                body.clear();
            }
            let mut headers = Vec::new();
            if status == 206 {
                headers.push(HttpHeader::new(
                    "content-range",
                    format!("bytes {start}-{}/{size}", size - 1),
                ));
            }
            let response = OpenResponse {
                head: HttpResponseHead { status, headers },
                body: Arc::new(FakeBody {
                    chunks: Mutex::new(body),
                    hang,
                    released: self.released.clone(),
                }),
            };
            let _ = self.opened.send(offset);
            Box::pin(async move { Ok(response) })
        }
    }

    /// The element reading a fake file of `size` bytes, its pad active in pull mode.
    struct Fake {
        client: Arc<FakeClient>,
        core: Arc<Core>,
        element: gst::Element,
        sink: gst::Pad,
        bus: gst::Bus,
        opened: Mutex<mpsc::Receiver<u64>>,
        released: Mutex<mpsc::Receiver<()>>,
        registered: Option<Registered>,
    }

    impl Fake {
        fn new(size: u64, answers: &[Answer]) -> Fake {
            let fake = Fake::inactive(size, answers);
            fake.sink.activate_mode(gst::PadMode::Pull, true).unwrap();
            fake
        }

        fn inactive(size: u64, answers: &[Answer]) -> Fake {
            gst::init().unwrap();
            register_element().unwrap();
            let core = Arc::new(Core::new().unwrap());
            let (opened_tx, opened) = mpsc::channel();
            let (released_tx, released) = mpsc::channel();
            let client = Arc::new(FakeClient {
                size,
                answers: Mutex::new(answers.iter().copied().collect()),
                ranges: Mutex::new(Vec::new()),
                opened: opened_tx,
                released: released_tx,
            });
            let registered = register(Source {
                request: HttpRequest::new(HttpMethod::Get, "http://fake/file"),
                size,
                http: client.clone(),
                core: core.clone(),
            });
            let element = gst::Element::make_from_uri(gst::URIType::Src, &registered.uri(), None)
                .expect("the element is made from its address");
            let bus = gst::Bus::new();
            element.set_bus(Some(&bus));
            let sink = gst::Pad::builder(gst::PadDirection::Sink).build();
            element.static_pad("src").unwrap().link(&sink).unwrap();
            Fake {
                client,
                core,
                element,
                sink,
                bus,
                opened: Mutex::new(opened),
                released: Mutex::new(released),
                registered: Some(registered),
            }
        }

        fn pull(&self, offset: u64, length: u32) -> Result<Vec<u8>, gst::FlowError> {
            let buffer = self.sink.pull_range(offset, length)?;
            Ok(buffer.map_readable().unwrap().to_vec())
        }

        fn ranges(&self) -> Vec<u64> {
            lock(&self.client.ranges).clone()
        }

        fn imp(&self) -> &imp::HoardSrc {
            self.element.downcast_ref::<HoardSrc>().unwrap().imp()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = self.sink.activate_mode(gst::PadMode::Pull, false);
        }
    }

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn a_read_inside_what_has_arrived_makes_no_request() {
        let fake = Fake::new(10, &[]);
        assert_eq!(fake.pull(0, 4).unwrap(), bytes(0, 4));
        assert_eq!(fake.pull(6, 2).unwrap(), bytes(6, 8));
        assert_eq!(fake.ranges(), [0]);
    }

    #[test]
    fn a_small_skip_forward_reads_on() {
        let fake = Fake::new(MIB, &[]);
        assert_eq!(fake.pull(0, 4).unwrap(), bytes(0, 4));
        assert_eq!(fake.pull(100_000, 4).unwrap(), bytes(100_000, 100_004));
        assert_eq!(fake.ranges(), [0]);
    }

    #[test]
    fn a_read_behind_opens_a_request_there() {
        let fake = Fake::new(MIB, &[]);
        assert_eq!(fake.pull(8192, 4).unwrap(), bytes(8192, 8196));
        assert_eq!(fake.pull(0, 4).unwrap(), bytes(0, 4));
        assert_eq!(fake.ranges(), [8192, 0]);
    }

    #[test]
    fn a_large_skip_opens_a_request_there() {
        let fake = Fake::new(MIB, &[]);
        let far = SKIP + 2 * CHUNK;
        assert_eq!(fake.pull(0, 4).unwrap(), bytes(0, 4));
        assert_eq!(fake.pull(far, 4).unwrap(), bytes(far, far + 4));
        assert_eq!(fake.ranges(), [0, far]);
    }

    #[test]
    fn a_response_that_fails_after_serving_is_opened_again_once() {
        let fake = Fake::new(MIB, &[Answer::FailAfter(8)]);
        assert_eq!(fake.pull(0, 4).unwrap(), bytes(0, 4));
        assert_eq!(fake.pull(4, 8).unwrap(), bytes(4, 12));
        assert_eq!(fake.ranges(), [0, 4]);
    }

    #[test]
    fn a_second_failure_in_the_same_read_is_an_error() {
        let fake = Fake::new(MIB, &[Answer::FailAfter(8), Answer::FailAfter(2)]);
        assert_eq!(fake.pull(0, 4).unwrap(), bytes(0, 4));
        assert_eq!(fake.pull(4, 8), Err(gst::FlowError::Error));
        assert_eq!(fake.ranges(), [0, 4]);
        let (error, text, _) = posted_error(&fake.bus);
        assert!(error.matches(gst::ResourceError::Read), "{error:?}");
        assert!(text.contains("broke"), "{text}");
    }

    #[test]
    fn a_response_that_fails_before_serving_is_not_retried() {
        let fake = Fake::new(MIB, &[Answer::FailAfter(2)]);
        assert_eq!(fake.pull(0, 4), Err(gst::FlowError::Error));
        assert_eq!(fake.ranges(), [0]);
    }

    #[test]
    fn a_200_is_the_file_from_its_start_and_only_that() {
        let fake = Fake::new(10, &[Answer::Whole(200)]);
        assert_eq!(fake.pull(0, 4).unwrap(), bytes(0, 4));
        let fake = Fake::new(10, &[Answer::Whole(200)]);
        assert_eq!(fake.pull(6, 4), Err(gst::FlowError::Error));
        let (_, text, _) = posted_error(&fake.bus);
        assert!(text.contains("200"), "{text}");
    }

    #[test]
    fn a_206_of_other_bytes_than_asked_for_is_an_error() {
        let fake = Fake::new(10, &[Answer::StartsAt(0)]);
        assert_eq!(fake.pull(6, 2), Err(gst::FlowError::Error));
        let (_, text, _) = posted_error(&fake.bus);
        assert!(text.contains("bytes 0-9/10"), "{text}");
    }

    #[test]
    fn a_read_past_the_end_gives_what_is_left() {
        let fake = Fake::new(10, &[]);
        assert_eq!(fake.pull(8, 8).unwrap(), bytes(8, 10));
    }

    #[test]
    fn reads_work_again_after_unlock_and_unlock_stop() {
        let fake = Fake::new(10, &[]);
        fake.imp().unlock().unwrap();
        assert_eq!(fake.pull(0, 4), Err(gst::FlowError::Flushing));
        fake.imp().unlock_stop().unwrap();
        assert_eq!(fake.pull(0, 4).unwrap(), bytes(0, 4));
    }

    #[test]
    fn stopping_in_the_middle_of_a_read_releases_the_body() {
        let fake = Arc::new(Fake::new(10, &[Answer::Hang]));
        let (done, finished) = mpsc::channel();
        let reader = std::thread::spawn({
            let fake = fake.clone();
            move || done.send(fake.pull(0, 4)).unwrap()
        });
        assert_eq!(lock(&fake.opened).recv_timeout(LIMIT).unwrap(), 0);
        // Deactivating the pad unlocks the read and stops the element.
        fake.sink.activate_mode(gst::PadMode::Pull, false).unwrap();
        assert_eq!(
            finished.recv_timeout(LIMIT).unwrap(),
            Err(gst::FlowError::Flushing)
        );
        lock(&fake.released).recv_timeout(LIMIT).unwrap();
        reader.join().unwrap();
    }

    #[test]
    fn a_read_waiting_when_the_response_is_closed_ends_as_flushing() {
        // GStreamer may stop the element and unlock_stop it before a waiting read wakes.
        let fake = Arc::new(Fake::new(10, &[Answer::Hang]));
        let (done, finished) = mpsc::channel();
        let reader = std::thread::spawn({
            let fake = fake.clone();
            move || done.send(fake.pull(0, 4)).unwrap()
        });
        assert_eq!(lock(&fake.opened).recv_timeout(LIMIT).unwrap(), 0);
        fake.imp().stop().unwrap();
        assert_eq!(
            finished.recv_timeout(LIMIT).unwrap(),
            Err(gst::FlowError::Flushing)
        );
        reader.join().unwrap();
    }

    #[test]
    fn starting_fails_once_the_address_is_let_go() {
        let mut fake = Fake::inactive(10, &[]);
        fake.registered.take();
        assert!(fake.sink.activate_mode(gst::PadMode::Pull, true).is_err());
        let (error, _, _) = posted_error(&fake.bus);
        assert!(error.matches(gst::ResourceError::NotFound), "{error:?}");
    }

    #[test]
    fn dropping_the_shared_state_releases_the_body() {
        let fake = Fake::inactive(10, &[Answer::Hang]);
        let source = lock(&REGISTRY)
            .get(&fake.registered.as_ref().unwrap().key)
            .cloned()
            .unwrap();
        let shared = Arc::new(Shared::default());
        {
            let mut state = lock(&shared.state);
            shared.open(&mut state, &source, 0);
            state.open.as_mut().unwrap().wanted = 4;
            let _ = state.open.as_ref().unwrap().demand.unbounded_send(());
        }
        assert_eq!(lock(&fake.opened).recv_timeout(LIMIT).unwrap(), 0);
        drop(shared);
        lock(&fake.released).recv_timeout(LIMIT).unwrap();
        let _ = &fake.core;
    }

    #[test]
    fn an_address_gives_its_key() {
        assert_eq!(key_of("hoard://12"), Some(12));
        assert_eq!(key_of("hoard://x"), None);
        assert_eq!(key_of("http://12"), None);
    }
}
