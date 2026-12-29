//! The [`HttpClient`] of the server's local endpoint on Windows, over hyper with a connector
//! of Hoard's own: reqwest's pipe leaves no place to check whose it is (docs/design/windows.md,
//! "The local pipe").
//!
//! Everything but the pipe itself is built and tested on every system.

use std::error::Error;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response};
use hyper_util::client::legacy::{self, connect::Connect};
use hyper_util::rt::{TokioExecutor, TokioTimer};

use super::body::{Chunks, StreamedBody, chain, timed_out};
use super::{
    HttpClient, HttpError, HttpHeader, HttpRequest, HttpResponse, HttpResponseHead, KEPT_IDLE,
    OpenResponse, StreamTimeouts, sends_upload_bytes,
};

/// An HTTP client whose connections `C` makes: plain HTTP/1.1, no redirects followed, no
/// retries. Must be polled on a tokio runtime, the core's own.
pub struct LocalHttpClient<C> {
    client: legacy::Client<C, Full<Bytes>>,
    /// For the requests that send an upload's bytes, with connections of its own.
    uploads: legacy::Client<C, Full<Bytes>>,
}

impl<C: Connect + Clone> LocalHttpClient<C> {
    /// `connector` limits how long it takes to [`super::CONNECT_TIMEOUT`] itself.
    pub(super) fn over(connector: C) -> Self {
        // Sends again only a request it knows was never written, as reqwest's client does
        // over the same crate; every other retry is the core's.
        let mut builder = legacy::Client::builder(TokioExecutor::new());
        builder
            .pool_idle_timeout(KEPT_IDLE)
            .pool_timer(TokioTimer::new());
        LocalHttpClient {
            client: builder.build(connector.clone()),
            uploads: builder.build(connector),
        }
    }

    /// Which client's connections `request` goes over.
    fn of(&self, request: &HttpRequest) -> &legacy::Client<C, Full<Bytes>> {
        if sends_upload_bytes(request) {
            &self.uploads
        } else {
            &self.client
        }
    }
}

#[async_trait::async_trait]
impl<C: Connect + Clone + Send + Sync + 'static> HttpClient for LocalHttpClient<C> {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let client = self.of(&request);
        let request = form(request)?;
        let exchange = async {
            let response = client.request(request).await;
            let response = response.map_err(|e| classify(&e))?;
            let head = head(&response);
            let body = response.into_body().collect().await;
            let body = body.map_err(|e| classify(&e))?.to_bytes();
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
        let client = self.of(&request);
        let request = form(request)?;
        let response = tokio::time::timeout(timeouts.head, client.request(request))
            .await
            .map_err(|_| timed_out("the response head", timeouts.head))?
            .map_err(|e| classify(&e))?;
        Ok(OpenResponse {
            head: head(&response),
            body: Arc::new(StreamedBody::new(response.into_body(), timeouts.idle)),
        })
    }
}

/// Dropping the body before its end closes the connection.
impl Chunks for Incoming {
    async fn next(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        match self.frame().await {
            // Trailers are no bytes of the body.
            Some(Ok(frame)) => Ok(Some(
                frame.into_data().map(|d| d.to_vec()).unwrap_or_default(),
            )),
            Some(Err(error)) => Err(classify(&error)),
            None => Ok(None),
        }
    }
}

fn form(request: HttpRequest) -> Result<Request<Full<Bytes>>, HttpError> {
    let mut built = Request::builder()
        .method(request.method.as_str())
        .uri(request.url.as_str());
    for header in &request.headers {
        built = built.header(header.name.as_str(), header.value.as_str());
    }
    let built = built
        .body(Full::from(request.body))
        .map_err(|e| HttpError::Unexpected {
            detail: format!("not a request to {:?}: {e}", request.url),
        })?;
    if built.uri().scheme_str() != Some("http") || built.uri().host().is_none() {
        return Err(HttpError::Unexpected {
            detail: format!("not an absolute http URL: {:?}", request.url),
        });
    }
    Ok(built)
}

fn head(response: &Response<Incoming>) -> HttpResponseHead {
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

/// Which `HttpError` a failed exchange is (docs/design/core.md, "Errors").
fn classify(error: &(dyn Error + 'static)) -> HttpError {
    let detail = chain(error);
    let connecting = error
        .downcast_ref::<legacy::Error>()
        .is_some_and(legacy::Error::is_connect);
    if !connecting {
        // Failed after the connection was made: writing the request, waiting for the head,
        // or reading the body.
        return HttpError::ConnectionLost { detail };
    }
    let too_long = std::iter::successors(Some(error), |&e| e.source())
        .filter_map(|e| e.downcast_ref::<io::Error>())
        .any(took_too_long);
    if too_long {
        HttpError::Timeout { detail }
    } else {
        HttpError::Connect { detail }
    }
}

/// Whether a connection failed because its time ran out, as a pipe's does that stayed busy.
fn took_too_long(error: &io::Error) -> bool {
    #[cfg(windows)]
    if hoard_pipe::is_busy(error) {
        return true;
    }
    error.kind() == io::ErrorKind::TimedOut
}
