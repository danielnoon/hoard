//! The desktop's [`HttpClient`], over reqwest.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};

use super::body::{Chunks, StreamedBody, chain, timed_out};
use super::{
    CONNECT_TIMEOUT, HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse,
    HttpResponseHead, KEPT_IDLE, OpenResponse, StreamTimeouts, sends_upload_bytes,
};

// With no TLS backend and no system proxy lookup, nothing here can fail.
const BUILDS: &str = "a plain HTTP reqwest client builds";

/// The desktop's HTTP client: plain HTTP/1.1, no redirects followed, no retries, no
/// proxy. Must be polled on a tokio runtime, the core's own.
pub struct ReqwestHttpClient {
    client: reqwest::Client,
    /// For the requests that send an upload's bytes, with connections of its own.
    uploads: reqwest::Client,
}

impl ReqwestHttpClient {
    pub fn new() -> Self {
        Self::of(Self::builder)
    }

    /// The same client, whose every request goes over the Unix socket at `path`
    /// whatever its URL's host: the bundled server's local endpoint, where the peer is
    /// the library's owner.
    #[cfg(unix)]
    pub fn unix_socket(path: impl AsRef<std::path::Path>) -> Self {
        Self::of(|| Self::builder().unix_socket(path.as_ref()))
    }

    /// The two clients, built the same way, each with its own pool.
    fn of(builder: impl Fn() -> reqwest::ClientBuilder) -> Self {
        ReqwestHttpClient {
            client: builder().build().expect(BUILDS),
            uploads: builder().build().expect(BUILDS),
        }
    }

    fn builder() -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            // Only a request the client knows was never written is sent again
            // (hyper-util retries those by itself); every other retry is the core's.
            .retry(reqwest::retry::never())
            .connect_timeout(CONNECT_TIMEOUT)
            .pool_idle_timeout(KEPT_IDLE)
            // Hoard's servers are on the local network or the tailnet, which a proxy
            // from the environment would not reach.
            .no_proxy()
    }

    /// Which client's connections `request` goes over.
    fn client_of(&self, request: &HttpRequest) -> &reqwest::Client {
        if sends_upload_bytes(request) {
            &self.uploads
        } else {
            &self.client
        }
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
        let client = self.client_of(&request);
        let request = self.request(request)?;
        let exchange = async {
            let response = client.execute(request).await.map_err(classify)?;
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
        let client = self.client_of(&request);
        let request = self.request(request)?;
        let response = tokio::time::timeout(timeouts.head, client.execute(request))
            .await
            .map_err(|_| timed_out("the response head", timeouts.head))?
            .map_err(classify)?;
        let head = head(&response);
        Ok(OpenResponse {
            head,
            body: Arc::new(StreamedBody::new(response, timeouts.idle)),
        })
    }
}

/// Dropping the response before its end closes the connection.
impl Chunks for reqwest::Response {
    async fn next(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        let chunk = self.chunk().await.map_err(classify)?;
        Ok(chunk.map(|chunk| chunk.to_vec()))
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
