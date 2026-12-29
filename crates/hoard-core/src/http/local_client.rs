//! The [`HttpClient`] of the server's local endpoint on Windows, over hyper with a connector
//! of Hoard's own: reqwest's pipe leaves no place to check whose it is (docs/design/windows.md,
//! "The local pipe").
//!
//! Everything but the pipe itself is built and tested on every system.

use std::convert::Infallible;
use std::error::Error;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::{Request, Response};
use hyper_util::client::legacy::{self, connect::Connect};
use hyper_util::rt::{TokioExecutor, TokioTimer};

use super::body::{Chunks, StreamedBody, chain, timed_out};
use super::{
    HttpClient, HttpError, HttpHeader, HttpRequest, HttpResponse, HttpResponseHead, KEPT_IDLE,
    OpenResponse, StreamTimeouts,
};

/// The most of a request's body in one frame.
const FRAME: usize = 64 * 1024;

/// A request's body, given to hyper in frames: a body of one frame it copies whole into its
/// own buffer for a connection that takes no vectored writes, as the pipe is, and then holds
/// the request as sent. An early answer would leave that connection to the next request,
/// which would be lost (docs/design/core.md, "Implementations").
struct Frames(Bytes);

impl Body for Frames {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if self.0.is_empty() {
            return Poll::Ready(None);
        }
        let n = self.0.len().min(FRAME);
        Poll::Ready(Some(Ok(Frame::data(self.0.split_to(n)))))
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.0.len() as u64)
    }
}

/// An HTTP client whose connections `C` makes: plain HTTP/1.1, no redirects followed, no
/// retries. Must be polled on a tokio runtime, the core's own.
pub struct LocalHttpClient<C> {
    client: legacy::Client<C, Frames>,
}

impl<C: Connect + Clone> LocalHttpClient<C> {
    /// `connector` limits how long it takes to [`super::CONNECT_TIMEOUT`] itself.
    pub(super) fn over(connector: C) -> Self {
        // Sends again only a request it knows was never written, as reqwest's client does
        // over the same crate; every other retry is the core's.
        let client = legacy::Client::builder(TokioExecutor::new())
            .pool_idle_timeout(KEPT_IDLE)
            .pool_timer(TokioTimer::new())
            .build(connector);
        LocalHttpClient { client }
    }
}

#[async_trait::async_trait]
impl<C: Connect + Clone + Send + Sync + 'static> HttpClient for LocalHttpClient<C> {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let request = form(request)?;
        let exchange = async {
            let response = self.client.request(request).await;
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
        let request = form(request)?;
        let response = tokio::time::timeout(timeouts.head, self.client.request(request))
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

fn form(request: HttpRequest) -> Result<Request<Frames>, HttpError> {
    let mut built = Request::builder()
        .method(request.method.as_str())
        .uri(request.url.as_str());
    for header in &request.headers {
        built = built.header(header.name.as_str(), header.value.as_str());
    }
    let built =
        built
            .body(Frames(Bytes::from(request.body)))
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

#[cfg(test)]
mod tests {
    use std::task::Waker;

    use super::*;

    #[test]
    fn a_body_is_given_in_frames_that_share_its_bytes_and_add_up_to_its_size() {
        for length in [0, 1, FRAME, FRAME + 1, 3 * FRAME] {
            let bytes = Bytes::from((0..length).map(|i| i as u8).collect::<Vec<_>>());
            let mut body = Frames(bytes.clone());
            let mut cx = Context::from_waker(Waker::noop());
            let mut given = 0;
            while !body.is_end_stream() {
                assert_eq!(body.size_hint().exact(), Some((length - given) as u64));
                let Poll::Ready(Some(Ok(frame))) = Pin::new(&mut body).poll_frame(&mut cx) else {
                    panic!("{length}: no frame at {given}");
                };
                let data = frame.into_data().expect("a frame of data");
                assert!(
                    !data.is_empty() && data.len() <= FRAME,
                    "{length}: {}",
                    data.len()
                );
                assert_eq!(data.as_ptr(), bytes[given..].as_ptr(), "{length}: copied");
                given += data.len();
            }
            assert_eq!(given, length);
            assert_eq!(body.size_hint().exact(), Some(0));
        }
    }
}
