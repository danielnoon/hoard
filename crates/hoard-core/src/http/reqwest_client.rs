//! The desktop's [`HttpClient`], over reqwest.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};

use super::release::ReleaseSignal;
use super::{
    CONNECT_TIMEOUT, HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse,
    HttpResponseHead, OpenResponse, ResponseBody, StreamTimeouts,
};

// With no TLS backend and no system proxy lookup, nothing here can fail.
const BUILDS: &str = "a plain HTTP reqwest client builds";

/// The desktop's HTTP client: plain HTTP/1.1, no redirects followed, no retries, no
/// proxy. Must be polled on a tokio runtime, the core's own.
pub struct ReqwestHttpClient {
    client: reqwest::Client,
}

impl ReqwestHttpClient {
    pub fn new() -> Self {
        ReqwestHttpClient {
            client: Self::builder().build().expect(BUILDS),
        }
    }

    /// The same client, whose every request goes over the Unix socket at `path`
    /// whatever its URL's host: the bundled server's local endpoint, where the peer is
    /// the library's owner.
    #[cfg(unix)]
    pub fn unix_socket(path: impl AsRef<std::path::Path>) -> Self {
        ReqwestHttpClient {
            client: Self::builder()
                .unix_socket(path.as_ref())
                .build()
                .expect(BUILDS),
        }
    }

    fn builder() -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            // Only a request the client knows was never written is sent again
            // (hyper-util retries those by itself); every other retry is the core's.
            .retry(reqwest::retry::never())
            .connect_timeout(CONNECT_TIMEOUT)
            // Hoard's servers are on the local network or the tailnet, which a proxy
            // from the environment would not reach.
            .no_proxy()
    }

    fn request(&self, request: HttpRequest) -> Result<reqwest::Request, HttpError> {
        let url = reqwest::Url::parse(&request.url).map_err(|e| HttpError::Unexpected {
            detail: format!("not a URL: {:?}: {e}", request.url),
        })?;
        let mut built = reqwest::Request::new(method(request.method), url);
        for header in request.headers {
            let name = HeaderName::from_bytes(header.name.as_bytes());
            let value = HeaderValue::from_str(&header.value);
            let (Ok(name), Ok(value)) = (name, value) else {
                return Err(HttpError::Unexpected {
                    detail: format!("not a valid header: {:?}", header.name),
                });
            };
            built.headers_mut().append(name, value);
        }
        if !request.body.is_empty() {
            *built.body_mut() = Some(request.body.into());
        }
        Ok(built)
    }
}

impl Default for ReqwestHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl HttpClient for ReqwestHttpClient {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let request = self.request(request)?;
        let exchange = async {
            let response = self.client.execute(request).await.map_err(classify)?;
            let head = head(&response);
            let body = response.bytes().await.map_err(classify)?;
            Ok(HttpResponse {
                head,
                body: body.to_vec(),
            })
        };
        tokio::time::timeout(timeout, exchange)
            .await
            .map_err(|_| timed_out("the exchange", timeout))?
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        let request = self.request(request)?;
        let response = tokio::time::timeout(timeouts.head, self.client.execute(request))
            .await
            .map_err(|_| timed_out("the response head", timeouts.head))?
            .map_err(classify)?;
        let head = head(&response);
        let body = ReqwestBody {
            response: tokio::sync::Mutex::new(Some(response)),
            released: ReleaseSignal::new(),
            idle: timeouts.idle,
        };
        Ok(OpenResponse {
            head,
            body: Arc::new(body),
        })
    }
}

/// A streamed body. Dropping the response before its end closes the connection.
struct ReqwestBody {
    /// `None` once the body has ended, failed or been released.
    response: tokio::sync::Mutex<Option<reqwest::Response>>,
    released: ReleaseSignal,
    idle: Duration,
}

enum Read {
    Released,
    TimedOut,
    Done(Result<Option<Vec<u8>>, reqwest::Error>),
}

#[async_trait::async_trait]
impl ResponseBody for ReqwestBody {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        let response = tokio::select! {
            response = self.response.lock() => response,
            _ = self.released.raised() => return Err(HttpError::Cancelled),
        };
        let mut response = DropIfReleased {
            response,
            released: &self.released,
        };
        let response = &mut *response.response;
        loop {
            let read = {
                let Some(reading) = response.as_mut() else {
                    return Err(HttpError::Cancelled);
                };
                tokio::select! {
                    biased;
                    _ = self.released.raised() => Read::Released,
                    read = tokio::time::timeout(self.idle, reading.chunk()) => match read {
                        Ok(read) => Read::Done(read.map(|chunk| chunk.map(|c| c.to_vec()))),
                        Err(_) => Read::TimedOut,
                    },
                }
            };
            return match read {
                Read::Done(Ok(Some(chunk))) if chunk.is_empty() => continue,
                Read::Done(Ok(Some(chunk))) => Ok(Some(chunk)),
                Read::Done(Ok(None)) => {
                    *response = None;
                    Ok(None)
                }
                Read::Done(Err(error)) => {
                    *response = None;
                    Err(classify(error))
                }
                Read::TimedOut => {
                    *response = None;
                    Err(timed_out("a read of the body", self.idle))
                }
                Read::Released => {
                    *response = None;
                    Err(HttpError::Cancelled)
                }
            };
        }
    }

    fn release(&self) {
        self.released.raise();
        // A read in progress holds the lock; its guard drops the response once the read
        // ends, however it ends, its future being dropped included.
        if let Ok(mut response) = self.response.try_lock() {
            *response = None;
        }
    }
}

/// Held by a read: drops the response when the read ends if the body was released
/// meanwhile, so a release never depends on the read being polled again.
struct DropIfReleased<'a> {
    response: tokio::sync::MutexGuard<'a, Option<reqwest::Response>>,
    released: &'a ReleaseSignal,
}

impl Drop for DropIfReleased<'_> {
    fn drop(&mut self) {
        if self.released.is_raised() {
            *self.response = None;
        }
    }
}

fn method(method: HttpMethod) -> reqwest::Method {
    match method {
        HttpMethod::Get => reqwest::Method::GET,
        HttpMethod::Head => reqwest::Method::HEAD,
        HttpMethod::Post => reqwest::Method::POST,
        HttpMethod::Put => reqwest::Method::PUT,
        HttpMethod::Patch => reqwest::Method::PATCH,
        HttpMethod::Delete => reqwest::Method::DELETE,
        HttpMethod::Options => reqwest::Method::OPTIONS,
    }
}

fn head(response: &reqwest::Response) -> HttpResponseHead {
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            HttpHeader::new(
                name.as_str(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    HttpResponseHead {
        status: response.status().as_u16(),
        headers,
    }
}

fn timed_out(what: &str, limit: Duration) -> HttpError {
    HttpError::Timeout {
        detail: format!("{what} took longer than {limit:?}"),
    }
}

/// Which `HttpError` a reqwest error is (docs/design/core.md, "Errors").
fn classify(error: reqwest::Error) -> HttpError {
    let detail = chain(&error);
    if error.is_builder() {
        HttpError::Unexpected { detail }
    } else if error.is_timeout() {
        HttpError::Timeout { detail }
    } else if error.is_connect() {
        HttpError::Connect { detail }
    } else if error.is_request() || error.is_body() || error.is_decode() {
        // Failed after the connection was made: writing the request, waiting for the
        // head, or reading the body. With no decompression enabled, a decode error is a
        // failed read too.
        HttpError::ConnectionLost { detail }
    } else {
        HttpError::Unexpected { detail }
    }
}

/// The error and its sources, as one line.
fn chain(error: &dyn std::error::Error) -> String {
    let mut detail = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        detail.push_str(": ");
        detail.push_str(&cause.to_string());
        source = cause.source();
    }
    detail
}
