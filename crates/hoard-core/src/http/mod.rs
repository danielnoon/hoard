//! The HTTP seam: a trait each platform implements, and the core's side of it.
//!
//! The contract every implementation follows is written in `docs/design/core.md`
//! ("The HTTP trait"); the suite in [`testing`] checks it.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[cfg(any(feature = "reqwest", feature = "local-pipe"))]
mod body;
#[cfg(feature = "local-pipe")]
#[cfg_attr(
    not(any(windows, feature = "http-testing")),
    allow(
        dead_code,
        reason = "off Windows only the testing module has a connector for it"
    )
)]
mod local_client;
#[cfg(feature = "local-pipe")]
pub use local_client::LocalHttpClient;
#[cfg(all(windows, feature = "local-pipe"))]
mod pipe;
#[cfg(all(windows, feature = "local-pipe"))]
pub use pipe::{Pipe, PipeServer, PipeStream};
#[cfg(any(feature = "reqwest", feature = "local-pipe", feature = "http-testing"))]
mod release;
#[cfg(feature = "reqwest")]
mod reqwest_client;
#[cfg(feature = "reqwest")]
pub use reqwest_client::ReqwestHttpClient;

#[cfg(feature = "http-testing")]
pub mod testing;

/// How long a platform may spend connecting, inside the call's own limit.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a connection is kept with nothing to do: under the server's 30 seconds, so that
/// a request rarely meets a connection the server is closing.
#[cfg(any(feature = "reqwest", feature = "local-pipe"))]
pub(crate) const KEPT_IDLE: Duration = Duration::from_secs(20);

/// The `content-type` of an upload's bytes, as tus names it.
pub(crate) const UPLOAD_BYTES: &str = "application/offset+octet-stream";

/// Whether `request` sends an upload's bytes. The desktop clients keep those on connections
/// of their own: the server refuses a chunk before it reads it, and closes, and a connection
/// that took the chunk whole would give its next request to nobody (docs/design/core.md,
/// "Implementations").
#[cfg(any(feature = "reqwest", feature = "local-pipe"))]
fn sends_upload_bytes(request: &HttpRequest) -> bool {
    request.headers.iter().any(|header| {
        header.name.eq_ignore_ascii_case("content-type") && header.value == UPLOAD_BYTES
    })
}

/// The platform's HTTP client. Implemented in Rust on the desktop and in Kotlin on
/// Android.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait HttpClient: Send + Sync {
    /// The whole exchange within `timeout`; the whole response in memory.
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError>;

    /// Returns once the response head has arrived. The core pulls the body.
    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError>;
}

/// The body of a response opened with [`HttpClient::open`], read by the core.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait ResponseBody: Send + Sync {
    /// The next chunk, never empty, or `None` once the server has completed the body.
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError>;

    /// The core calls this when it stops reading, finished or not. Never blocks.
    fn release(&self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HttpMethod {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
    Options,
}

impl HttpMethod {
    /// The method as it is written on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Head => "HEAD",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
            HttpMethod::Options => "OPTIONS",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

impl HttpHeader {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        HttpHeader {
            name: name.into(),
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    /// In order; a name may repeat.
    pub headers: Vec<HttpHeader>,
    /// Empty means no body.
    pub body: Vec<u8>,
}

impl HttpRequest {
    /// A request with no headers and no body.
    pub fn new(method: HttpMethod, url: impl Into<String>) -> Self {
        HttpRequest {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
}

/// The limits of a streamed response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct StreamTimeouts {
    /// From the call until the response head has arrived.
    pub head: Duration,
    /// The longest a read of the body waits without a byte arriving.
    pub idle: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HttpResponseHead {
    pub status: u16,
    /// Names in lower case; the values of a repeated name in the order received.
    pub headers: Vec<HttpHeader>,
}

impl HttpResponseHead {
    /// The values of every header with this name, in order. `name` is in lower case.
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |h| h.name == name)
            .map(|h| h.value.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HttpResponse {
    pub head: HttpResponseHead,
    pub body: Vec<u8>,
}

#[derive(uniffi::Record)]
pub struct OpenResponse {
    pub head: HttpResponseHead,
    pub body: Arc<dyn ResponseBody>,
}

impl fmt::Debug for OpenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenResponse")
            .field("head", &self.head)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum HttpError {
    /// No connection was made: refused, unreachable, the name did not resolve, or TLS
    /// failed. Nothing reached the server.
    Connect { detail: String },
    /// A time limit the core set passed.
    Timeout { detail: String },
    /// The body was released while a read was waiting.
    Cancelled,
    /// The connection failed after it was made: the server may have acted on the request.
    ConnectionLost { detail: String },
    /// A response arrived that the core cannot use. Raised by the core, not the platform.
    Protocol { detail: String },
    /// Anything the platform did not classify, a request it could not form included.
    Unexpected { detail: String },
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::Connect { detail } => write!(f, "no connection: {detail}"),
            HttpError::Timeout { detail } => write!(f, "timed out: {detail}"),
            HttpError::Cancelled => write!(f, "cancelled"),
            HttpError::ConnectionLost { detail } => write!(f, "connection lost: {detail}"),
            HttpError::Protocol { detail } => write!(f, "unusable response: {detail}"),
            HttpError::Unexpected { detail } => write!(f, "unexpected: {detail}"),
        }
    }
}

impl std::error::Error for HttpError {}

impl From<uniffi::UnexpectedUniFFICallbackError> for HttpError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        HttpError::Unexpected {
            detail: error.reason,
        }
    }
}

/// The core's handle on a streamed body. It releases the platform's body when dropped,
/// after the end, after an error, and after a read that was dropped part-way, and then
/// calls the platform no more.
pub struct Body {
    inner: Arc<dyn ResponseBody>,
    state: BodyState,
    released: AtomicBool,
}

enum BodyState {
    Open,
    /// A read began and did not finish: its future was dropped.
    Reading,
    Ended,
    Failed(HttpError),
}

impl Body {
    pub fn new(inner: Arc<dyn ResponseBody>) -> Self {
        Body {
            inner,
            state: BodyState::Open,
            released: AtomicBool::new(false),
        }
    }

    /// The next chunk, or `None` at the end. After the end it keeps returning `None`,
    /// after an error the same error, and after a dropped read `Cancelled`.
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        match &self.state {
            BodyState::Open => {}
            BodyState::Reading => return Err(HttpError::Cancelled),
            BodyState::Ended => return Ok(None),
            BodyState::Failed(error) => return Err(error.clone()),
        }
        if self.released.load(Ordering::SeqCst) {
            return Err(HttpError::Cancelled);
        }
        self.state = BodyState::Reading;
        let guard = ReleaseIfDropped {
            inner: &self.inner,
            released: &self.released,
            armed: true,
        };
        let result = self.inner.next_chunk().await;
        guard.disarm();
        match result {
            Ok(Some(chunk)) => {
                self.state = BodyState::Open;
                Ok(Some(chunk))
            }
            Ok(None) => {
                self.state = BodyState::Ended;
                self.release();
                Ok(None)
            }
            Err(error) => {
                self.state = BodyState::Failed(error.clone());
                self.release();
                Err(error)
            }
        }
    }

    /// Stops reading. Releases the platform's body once, however often it is called.
    pub fn release(&mut self) {
        release_once(&self.inner, &self.released);
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        self.release();
    }
}

fn release_once(inner: &Arc<dyn ResponseBody>, released: &AtomicBool) {
    if !released.swap(true, Ordering::SeqCst) {
        inner.release();
    }
}

/// Releases the body if the read it guards is dropped before it finishes.
struct ReleaseIfDropped<'a> {
    inner: &'a Arc<dyn ResponseBody>,
    released: &'a AtomicBool,
    armed: bool,
}

impl ReleaseIfDropped<'_> {
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for ReleaseIfDropped<'_> {
    fn drop(&mut self) {
        if self.armed {
            release_once(self.inner, self.released);
        }
    }
}

#[cfg(test)]
mod body_tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    type Reply = Result<Option<Vec<u8>>, HttpError>;

    /// A platform body that gives these replies in turn, then waits for ever, and counts
    /// what the core asked of it.
    #[derive(Default)]
    struct Platform {
        replies: Mutex<VecDeque<Reply>>,
        reads: AtomicUsize,
        releases: AtomicUsize,
    }

    impl Platform {
        fn new(replies: Vec<Reply>) -> Arc<Platform> {
            Arc::new(Platform {
                replies: Mutex::new(replies.into()),
                ..Platform::default()
            })
        }

        fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }

        fn releases(&self) -> usize {
            self.releases.load(Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl ResponseBody for Platform {
        async fn next_chunk(&self) -> Reply {
            self.reads.fetch_add(1, Ordering::SeqCst);
            let reply = self.replies.lock().unwrap().pop_front();
            match reply {
                Some(reply) => reply,
                None => std::future::pending().await,
            }
        }

        fn release(&self) {
            self.releases.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn lost() -> HttpError {
        HttpError::ConnectionLost {
            detail: "cut".into(),
        }
    }

    #[test]
    fn dropping_the_body_releases_it() {
        let platform = Platform::new(vec![]);
        drop(Body::new(platform.clone()));
        assert_eq!(platform.releases(), 1);
    }

    #[tokio::test]
    async fn the_end_releases_once_and_reads_no_more() {
        let platform = Platform::new(vec![Ok(Some(b"a".to_vec())), Ok(None)]);
        let mut body = Body::new(platform.clone());
        assert_eq!(body.next_chunk().await, Ok(Some(b"a".to_vec())));
        assert_eq!(platform.releases(), 0);
        assert_eq!(body.next_chunk().await, Ok(None));
        assert_eq!(platform.releases(), 1);
        assert_eq!(body.next_chunk().await, Ok(None));
        drop(body);
        assert_eq!((platform.reads(), platform.releases()), (2, 1));
    }

    #[tokio::test]
    async fn an_error_releases_once_and_is_repeated() {
        let platform = Platform::new(vec![Err(lost())]);
        let mut body = Body::new(platform.clone());
        assert_eq!(body.next_chunk().await, Err(lost()));
        assert_eq!(platform.releases(), 1);
        assert_eq!(body.next_chunk().await, Err(lost()));
        drop(body);
        assert_eq!((platform.reads(), platform.releases()), (1, 1));
    }

    #[tokio::test]
    async fn a_dropped_read_releases_and_reads_no_more() {
        let platform = Platform::new(vec![]);
        let mut body = Body::new(platform.clone());
        // Polled once: the platform's read waits for ever, and the read is dropped
        // while it waits.
        let mut read = Box::pin(body.next_chunk());
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(
            read.as_mut().poll(&mut context).is_pending(),
            "the read should have waited"
        );
        drop(read);
        assert_eq!(platform.releases(), 1);
        assert_eq!(body.next_chunk().await, Err(HttpError::Cancelled));
        drop(body);
        assert_eq!((platform.reads(), platform.releases()), (1, 1));
    }

    #[test]
    fn releasing_twice_releases_once() {
        let platform = Platform::new(vec![]);
        let mut body = Body::new(platform.clone());
        body.release();
        body.release();
        drop(body);
        assert_eq!(platform.releases(), 1);
    }

    #[tokio::test]
    async fn a_released_body_reads_no_more() {
        let platform = Platform::new(vec![Ok(Some(b"a".to_vec()))]);
        let mut body = Body::new(platform.clone());
        body.release();
        assert_eq!(body.next_chunk().await, Err(HttpError::Cancelled));
        assert_eq!(platform.reads(), 0);
    }
}
