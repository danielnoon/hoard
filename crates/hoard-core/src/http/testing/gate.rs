//! Holds a client's requests until a test lets them go: the core's way to force an order
//! between a request and what else happens (docs/design/tooling.md, "Tests and time").
//! Not exported through the bindings.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{Semaphore, watch};

use crate::http::{
    HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, OpenResponse, StreamTimeouts,
};

/// A test waits for a count within this, or panics: a hang becomes a failure.
const LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Default, Clone, Copy)]
struct Counts {
    arrived: usize,
    passed: usize,
}

/// Holds each request that reaches it until the test lets it go.
#[derive(Debug)]
pub struct RequestGate {
    permits: Semaphore,
    counts: watch::Sender<Counts>,
}

impl RequestGate {
    pub fn new() -> Arc<RequestGate> {
        Arc::new(RequestGate {
            permits: Semaphore::new(0),
            counts: watch::channel(Counts::default()).0,
        })
    }

    /// Called by a client: counts the arrival, then waits for a permit, or for the gate
    /// to be open.
    pub async fn pass(&self) {
        self.counts.send_modify(|counts| counts.arrived += 1);
        // A closed semaphore is an open gate.
        if let Ok(permit) = self.permits.acquire().await {
            permit.forget();
        }
        self.counts.send_modify(|counts| counts.passed += 1);
    }

    /// Waits until `n` requests in all have arrived, however many have gone on since. Not
    /// for a test on tokio's paused clock: the 10 s limit would elapse at once, since the
    /// clock auto-advances while the test waits.
    pub async fn reached(&self, n: usize) {
        self.wait(n, |counts| counts.arrived).await;
    }

    /// Waits until `n` requests in all have gone through [`RequestGate::pass`].
    pub async fn passed(&self, n: usize) {
        self.wait(n, |counts| counts.passed).await;
    }

    /// Lets one request through: the earliest of those held, or the next to arrive. The
    /// order holds since tokio's semaphore is fair, and a request is queued for it in the
    /// same poll that counts its arrival, so one [`RequestGate::reached`] has seen is
    /// queued.
    pub fn release(&self) {
        self.permits.add_permits(1);
    }

    /// Lets every request through, those held and those to come.
    pub fn open(&self) {
        self.permits.close();
    }

    async fn wait(&self, n: usize, count: impl Fn(&Counts) -> usize) {
        let mut counts = self.counts.subscribe();
        let seen = tokio::time::timeout(LIMIT, counts.wait_for(|counts| count(counts) >= n)).await;
        assert!(
            seen.is_ok(),
            "{n} requests did not come within {LIMIT:?}; the counts are {:?}",
            *self.counts.borrow()
        );
    }
}

/// Where a request is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// Before it is sent.
    Send,
    /// After its answer has come back, before the caller gets it.
    Answer,
}

struct Rule {
    method: HttpMethod,
    path_ends_with: String,
    at: At,
    gate: Arc<RequestGate>,
}

/// An [`HttpClient`] that passes everything to an inner one, holds the requests that
/// match a rule at their gate, and logs each request as `"METHOD path"`.
///
/// The rules hold `send`s; an `open` is held only by [`GatedClient::hold_opens`].
pub struct GatedClient {
    inner: Arc<dyn HttpClient>,
    rules: Mutex<Vec<Rule>>,
    opens: Mutex<Option<Arc<RequestGate>>>,
    log: Mutex<Vec<String>>,
}

impl GatedClient {
    pub fn new(inner: Arc<dyn HttpClient>) -> Arc<GatedClient> {
        Arc::new(GatedClient {
            inner,
            rules: Mutex::new(Vec::new()),
            opens: Mutex::new(None),
            log: Mutex::new(Vec::new()),
        })
    }

    /// Every request from now on whose method is `method` and whose path ends with
    /// `path_ends_with` passes the gate returned, at `at`. To hold a later one, the test
    /// `release`s the earlier ones. A second hold of the same method, path and place
    /// leaves the first in force, and its gate is the one that holds.
    pub fn hold(&self, method: HttpMethod, path_ends_with: &str, at: At) -> Arc<RequestGate> {
        let gate = RequestGate::new();
        self.rules.lock().expect("gate lock").push(Rule {
            method,
            path_ends_with: path_ends_with.to_owned(),
            at,
            gate: gate.clone(),
        });
        gate
    }

    /// Every `open`, before it is made, passes the gate returned.
    pub fn hold_opens(&self) -> Arc<RequestGate> {
        let gate = RequestGate::new();
        *self.opens.lock().expect("gate lock") = Some(gate.clone());
        gate
    }

    /// Each request received, in order, as `"METHOD path"`; the path has no scheme, host
    /// or query.
    pub fn log(&self) -> Vec<String> {
        self.log.lock().expect("gate lock").clone()
    }

    fn gate_for(&self, request: &HttpRequest, at: At) -> Option<Arc<RequestGate>> {
        let path = path_of(&request.url);
        self.rules
            .lock()
            .expect("gate lock")
            .iter()
            .find(|rule| {
                rule.at == at
                    && rule.method == request.method
                    && path.ends_with(&rule.path_ends_with)
            })
            .map(|rule| rule.gate.clone())
    }

    fn record(&self, request: &HttpRequest) {
        self.log.lock().expect("gate lock").push(format!(
            "{} {}",
            request.method.as_str(),
            path_of(&request.url)
        ));
    }
}

/// The URL without scheme, host and query.
fn path_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest.find('/').map_or("", |at| &rest[at..]);
    path.split(['?', '#']).next().unwrap_or("")
}

#[async_trait::async_trait]
impl HttpClient for GatedClient {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        self.record(&request);
        if let Some(gate) = self.gate_for(&request, At::Send) {
            gate.pass().await;
        }
        let answer = self.gate_for(&request, At::Answer);
        let response = self.inner.send(request, timeout).await;
        if let Some(gate) = answer {
            gate.pass().await;
        }
        response
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.record(&request);
        let gate = self.opens.lock().expect("gate lock").clone();
        if let Some(gate) = gate {
            gate.pass().await;
        }
        self.inner.open(request, timeouts).await
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MemoryHttpClient, Route, ScriptedServer};
    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);

    async fn gated() -> (Arc<GatedClient>, ScriptedServer) {
        let server = ScriptedServer::start(vec![
            Route::new("/api/a").sized(200, 2).chunk("ok").finish(),
            Route::new("/api/b").sized(200, 2).chunk("ok").finish(),
        ])
        .await
        .unwrap();
        (GatedClient::new(Arc::new(MemoryHttpClient::new())), server)
    }

    fn get(server: &ScriptedServer, path: &str) -> HttpRequest {
        HttpRequest::new(HttpMethod::Get, server.url(&format!("{path}?q=1")))
    }

    fn spawn_send(
        client: &Arc<GatedClient>,
        request: HttpRequest,
    ) -> tokio::task::JoinHandle<Result<HttpResponse, HttpError>> {
        let client = client.clone();
        tokio::spawn(async move { client.send(request, TIMEOUT).await })
    }

    #[tokio::test]
    async fn a_request_held_at_send_goes_when_released() {
        let (client, server) = gated().await;
        let gate = client.hold(HttpMethod::Get, "/api/a", At::Send);
        let sent = spawn_send(&client, get(&server, "/api/a"));
        gate.reached(1).await;
        assert!(server.requests().is_empty(), "held before it is sent");
        assert!(!sent.is_finished());
        gate.release();
        assert_eq!(sent.await.unwrap().unwrap().body, b"ok");
        gate.passed(1).await;
        assert_eq!(server.requests().len(), 1);
    }

    #[tokio::test]
    async fn a_request_held_at_answer_is_sent_but_not_returned() {
        let (client, server) = gated().await;
        let gate = client.hold(HttpMethod::Get, "/api/a", At::Answer);
        let sent = spawn_send(&client, get(&server, "/api/a"));
        gate.reached(1).await;
        assert_eq!(server.requests().len(), 1, "the answer has come back");
        assert!(!sent.is_finished());
        gate.release();
        assert_eq!(sent.await.unwrap().unwrap().body, b"ok");
    }

    #[tokio::test]
    async fn reached_does_not_miss_a_request_that_came_first() {
        let (client, server) = gated().await;
        let gate = client.hold(HttpMethod::Get, "/api/a", At::Send);
        let first = spawn_send(&client, get(&server, "/api/a"));
        let second = spawn_send(&client, get(&server, "/api/a"));
        // Both arrive before anything asks.
        gate.reached(2).await;
        gate.reached(1).await;
        gate.release();
        gate.passed(1).await;
        gate.release();
        gate.passed(2).await;
        first.await.unwrap().unwrap();
        second.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_release_before_the_request_lets_the_next_one_through() {
        let (client, server) = gated().await;
        let gate = client.hold(HttpMethod::Get, "/api/a", At::Send);
        gate.release();
        client.send(get(&server, "/api/a"), TIMEOUT).await.unwrap();
        gate.passed(1).await;
    }

    #[tokio::test]
    async fn open_lets_every_request_through() {
        let (client, server) = gated().await;
        let gate = client.hold(HttpMethod::Get, "/api/a", At::Send);
        let held = spawn_send(&client, get(&server, "/api/a"));
        gate.reached(1).await;
        gate.open();
        held.await.unwrap().unwrap();
        for _ in 0..3 {
            client.send(get(&server, "/api/a"), TIMEOUT).await.unwrap();
        }
        gate.passed(4).await;
    }

    #[tokio::test]
    async fn only_a_matching_request_is_held_and_all_are_logged() {
        let (client, server) = gated().await;
        client.hold(HttpMethod::Post, "/api/a", At::Send);
        client.hold(HttpMethod::Get, "/api/c", At::Send);
        client.send(get(&server, "/api/a"), TIMEOUT).await.unwrap();
        client.send(get(&server, "/api/b"), TIMEOUT).await.unwrap();
        assert_eq!(client.log(), ["GET /api/a", "GET /api/b"]);
    }

    #[tokio::test]
    async fn opens_are_held_when_asked() {
        let (client, server) = gated().await;
        let gate = client.hold_opens();
        let opening = {
            let (client, request) = (client.clone(), get(&server, "/api/a"));
            tokio::spawn(async move {
                client
                    .open(
                        request,
                        StreamTimeouts {
                            head: TIMEOUT,
                            idle: TIMEOUT,
                        },
                    )
                    .await
                    .map(|opened| opened.head.status)
            })
        };
        gate.reached(1).await;
        assert!(server.requests().is_empty());
        gate.release();
        assert_eq!(opening.await.unwrap().unwrap(), 200);
    }

    #[test]
    fn a_path_has_no_scheme_host_or_query() {
        assert_eq!(path_of("http://127.0.0.1:8/api/x?a=b#c"), "/api/x");
        assert_eq!(path_of("http://h"), "");
    }
}
