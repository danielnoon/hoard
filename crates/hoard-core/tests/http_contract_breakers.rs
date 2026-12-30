//! The contract suite fails a client that breaks the contract. Each client here wraps
//! the in-memory client, which follows the contract, and breaks one rule.

use std::sync::Arc;
use std::time::Duration;

use hoard_core::http::testing::{HttpContractFailure, MemoryHttpClient, run_http_contract_case};
use hoard_core::http::{
    HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, OpenResponse, ResponseBody,
    StreamTimeouts,
};

/// Runs `case` against `client` and expects it to fail with a detail containing `why`.
async fn expect_failure(case: &str, why: &str, client: impl HttpClient + 'static) {
    match run_http_contract_case(case.to_owned(), Arc::new(client), None).await {
        Err(HttpContractFailure::Failed { detail }) if detail.contains(why) => {}
        other => panic!("{case} should have failed with {why:?}, got {other:?}"),
    }
}

/// Follows a redirect to the path it names.
struct FollowsRedirects(MemoryHttpClient);

#[async_trait::async_trait]
impl HttpClient for FollowsRedirects {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let origin = origin(&request.url);
        let response = self.0.send(request, timeout).await?;
        let location = response
            .head
            .header_values("location")
            .next()
            .map(str::to_owned);
        match location {
            Some(path) if (300..400).contains(&response.head.status) => {
                let follow = HttpRequest::new(HttpMethod::Get, format!("{origin}{path}"));
                self.0.send(follow, timeout).await
            }
            _ => Ok(response),
        }
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.0.open(request, timeouts).await
    }
}

/// `http://host:port` of a URL.
fn origin(url: &str) -> String {
    let after_scheme = url.find("://").map_or(0, |i| i + 3);
    let end = url[after_scheme..]
        .find('/')
        .map_or(url.len(), |i| after_scheme + i);
    url[..end].to_owned()
}

/// Sends a request again when its connection is lost.
struct RetriesOnce(MemoryHttpClient);

#[async_trait::async_trait]
impl HttpClient for RetriesOnce {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        match self.0.send(request.clone(), timeout).await {
            Err(HttpError::ConnectionLost { .. }) => self.0.send(request, timeout).await,
            other => other,
        }
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.0.open(request, timeouts).await
    }
}

/// Wraps every opened body in a body that breaks a rule.
struct BreaksBodies<F>(MemoryHttpClient, F);

#[async_trait::async_trait]
impl<F> HttpClient for BreaksBodies<F>
where
    F: Fn(Arc<dyn ResponseBody>) -> Arc<dyn ResponseBody> + Send + Sync,
{
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        self.0.send(request, timeout).await
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        let opened = self.0.open(request, timeouts).await?;
        Ok(OpenResponse {
            head: opened.head,
            body: (self.1)(opened.body),
        })
    }
}

/// Reports a lost connection as the end of the body.
struct LossLooksLikeTheEnd(Arc<dyn ResponseBody>);

#[async_trait::async_trait]
impl ResponseBody for LossLooksLikeTheEnd {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        match self.0.next_chunk().await {
            Err(HttpError::ConnectionLost { .. }) => Ok(None),
            other => other,
        }
    }

    fn release(&self) {
        self.0.release()
    }
}

/// Does nothing when released.
struct IgnoresRelease(Arc<dyn ResponseBody>);

#[async_trait::async_trait]
impl ResponseBody for IgnoresRelease {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        self.0.next_chunk().await
    }

    fn release(&self) {}
}

/// Hands out an empty chunk before each real one.
struct EmptyChunks(Arc<dyn ResponseBody>, std::sync::atomic::AtomicBool);

#[async_trait::async_trait]
impl ResponseBody for EmptyChunks {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        if !self.1.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Ok(Some(Vec::new()));
        }
        self.1.store(false, std::sync::atomic::Ordering::SeqCst);
        self.0.next_chunk().await
    }

    fn release(&self) {
        self.0.release()
    }
}

#[tokio::test]
async fn following_a_redirect_fails() {
    expect_failure(
        "redirect_is_not_followed",
        "came back as",
        FollowsRedirects(MemoryHttpClient::new()),
    )
    .await;
}

#[tokio::test]
async fn retrying_a_lost_request_fails() {
    expect_failure(
        "connection_dropped_before_head_is_lost_and_not_retried",
        "requests, expected 3",
        RetriesOnce(MemoryHttpClient::new()),
    )
    .await;
}

#[tokio::test]
async fn reporting_a_lost_connection_as_the_end_fails() {
    for case in [
        "chunked_body_cut_short_is_connection_lost",
        "sized_body_cut_short_is_connection_lost",
    ] {
        let client = BreaksBodies(MemoryHttpClient::new(), |body| {
            Arc::new(LossLooksLikeTheEnd(body)) as Arc<dyn ResponseBody>
        });
        expect_failure(case, "ended as if complete", client).await;
    }
}

#[tokio::test]
async fn ignoring_release_fails() {
    let fails = |case| {
        let client = BreaksBodies(MemoryHttpClient::new(), |body| {
            Arc::new(IgnoresRelease(body)) as Arc<dyn ResponseBody>
        });
        expect_failure(case, "within", client)
    };
    // Together, since each takes the whole of the limit it runs into.
    tokio::join!(
        fails("release_closes_an_unread_body"),
        fails("release_ends_a_waiting_read"),
        fails("dropped_read_then_release_closes"),
    );
}

#[tokio::test]
async fn an_empty_chunk_fails() {
    let client = BreaksBodies(MemoryHttpClient::new(), |body| {
        Arc::new(EmptyChunks(body, Default::default())) as Arc<dyn ResponseBody>
    });
    expect_failure("chunked_body_ends_cleanly", "empty chunk", client).await;
}
