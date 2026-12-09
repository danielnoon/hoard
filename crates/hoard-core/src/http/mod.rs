//! The HTTP seam: a trait each platform implements, and the core's side of it.
//!
//! The contract every implementation follows is written in `docs/design/core.md`
//! ("The HTTP trait"); the suite in [`testing`] checks it.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

#[cfg(any(feature = "reqwest", feature = "http-testing"))]
mod release;
#[cfg(feature = "reqwest")]
mod reqwest_client;
#[cfg(feature = "reqwest")]
pub use reqwest_client::ReqwestHttpClient;

#[cfg(feature = "http-testing")]
pub mod testing;

/// How long a platform may spend connecting, inside the call's own limit.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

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
