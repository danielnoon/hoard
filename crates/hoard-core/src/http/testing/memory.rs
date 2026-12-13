//! An [`HttpClient`] that plays a scripted server's routes without a socket.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::script::{self, RecordedRequest, ServerState, Step};
use crate::http::release::ReleaseSignal;
use crate::http::{
    HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead,
    OpenResponse, ResponseBody, StreamTimeouts,
};

/// Plays the routes of the [`ScriptedServer`](super::ScriptedServer) its URLs name,
/// without opening a connection. It follows the contract by construction, and is the
/// reference the contract suite is checked against.
///
/// A URL on `127.0.0.1` or `localhost` reaches the scripted server listening on its
/// port; nothing listening there is a refused connection, and any other host is a
/// name that does not resolve. Each exchange counts as a connection of its own, which
/// closes when the client abandons the exchange.
#[derive(Debug, Default)]
pub struct MemoryHttpClient {}

impl MemoryHttpClient {
    pub fn new() -> Self {
        MemoryHttpClient {}
    }
}

#[async_trait::async_trait]
impl HttpClient for MemoryHttpClient {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let (mut player, abandon) = Player::start(request)?;
        let exchange = async {
            let head = player.head().await?;
            let mut body = Vec::new();
            while let Some(chunk) = player.next().await? {
                body.extend(chunk);
            }
            Ok::<_, HttpError>(HttpResponse { head, body })
        };
        let response = tokio::time::timeout(timeout, exchange)
            .await
            .map_err(|_| timed_out("the exchange", timeout))??;
        abandon.disarm();
        Ok(response)
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        let (mut player, abandon) = Player::start(request)?;
        let head = tokio::time::timeout(timeouts.head, player.head())
            .await
            .map_err(|_| timed_out("the response head", timeouts.head))??;
        abandon.disarm();
        let body = MemoryBody {
            state: player.state.clone(),
            connection: player.connection,
            idle: timeouts.idle,
            player: tokio::sync::Mutex::new(Some(player)),
            released: ReleaseSignal::new(),
            finished: AtomicBool::new(false),
        };
        Ok(OpenResponse {
            head,
            body: Arc::new(body),
        })
    }
}

fn timed_out(what: &str, limit: Duration) -> HttpError {
    HttpError::Timeout {
        detail: format!("{what} took longer than {limit:?}"),
    }
}

/// Plays one exchange's steps.
struct Player {
    state: Arc<ServerState>,
    connection: u64,
    steps: VecDeque<Step>,
    head_only: bool,
}

impl Player {
    /// Finds the server, and records the request as received.
    fn start(request: HttpRequest) -> Result<(Player, Abandon), HttpError> {
        let (port, target) = locate(&request.url)?;
        let state = script::lookup(port).ok_or_else(|| HttpError::Connect {
            detail: format!("connection refused: nothing listens on port {port}"),
        })?;
        let connection = state.new_connection();
        state.record(RecordedRequest {
            method: request.method.as_str().to_owned(),
            target: target.clone(),
            headers: request
                .headers
                .iter()
                .map(|h| (h.name.to_ascii_lowercase(), h.value.clone()))
                .collect(),
            body: request.body,
            connection,
        });
        let player = Player {
            steps: state.steps_for(&target).into(),
            head_only: request.method == HttpMethod::Head,
            state: state.clone(),
            connection,
        };
        let abandon = Abandon {
            state,
            connection,
            armed: true,
        };
        Ok((player, abandon))
    }

    /// Plays up to the response head.
    async fn head(&mut self) -> Result<HttpResponseHead, HttpError> {
        loop {
            match self.steps.pop_front() {
                Some(Step::Head { status, headers }) => {
                    let headers = headers
                        .into_iter()
                        .map(|(n, v)| HttpHeader::new(n.to_ascii_lowercase(), v))
                        .collect();
                    return Ok(HttpResponseHead { status, headers });
                }
                Some(Step::Encoded { identity, .. }) => {
                    // This client never asks for gzip.
                    let length = identity.len().to_string();
                    self.steps.push_front(Step::Finish);
                    self.steps.push_front(Step::Chunk(identity));
                    return Ok(HttpResponseHead {
                        status: 200,
                        headers: vec![HttpHeader::new("content-length", length)],
                    });
                }
                Some(Step::Drop) => {
                    return Err(HttpError::ConnectionLost {
                        detail: "the server closed the connection before the response head".into(),
                    });
                }
                Some(Step::Chunk(_) | Step::Finish) => {
                    return Err(HttpError::Unexpected {
                        detail: "the script sends a body before its head".into(),
                    });
                }
                Some(step) => self.wait(step).await,
                // The server waits for the next request; no head ever comes.
                None => std::future::pending().await,
            }
        }
    }

    /// Plays up to the next chunk, or the end of the body.
    async fn next(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        loop {
            match self.steps.pop_front() {
                Some(Step::Chunk(bytes)) if bytes.is_empty() || self.head_only => {}
                Some(Step::Chunk(bytes)) => return Ok(Some(bytes)),
                Some(Step::Finish) | None => {
                    self.steps.clear();
                    return Ok(None);
                }
                Some(Step::Drop) => {
                    return Err(HttpError::ConnectionLost {
                        detail: "the server closed the connection inside the body".into(),
                    });
                }
                Some(Step::Head { .. } | Step::Encoded { .. }) => {
                    return Err(HttpError::Unexpected {
                        detail: "the script sends a second head".into(),
                    });
                }
                Some(step) => self.wait(step).await,
            }
        }
    }

    /// Plays a step that only waits.
    async fn wait(&self, step: Step) {
        match step {
            #[allow(
                clippy::disallowed_methods,
                reason = "the fake's scripted Step::Wait, the delay a time-limit case asks of it"
            )]
            Step::Wait(duration) => tokio::time::sleep(duration).await,
            Step::Gate(gate) => {
                self.state.reach_gate(gate);
                self.state.gate_opened(gate).await;
            }
            Step::Hang => std::future::pending().await,
            other => unreachable!("{other:?} is not a waiting step"),
        }
    }
}

/// Marks the exchange's connection closed unless disarmed: an exchange the client
/// abandons closes its connection.
struct Abandon {
    state: Arc<ServerState>,
    connection: u64,
    armed: bool,
}

impl Abandon {
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for Abandon {
    fn drop(&mut self) {
        if self.armed {
            self.state.mark_closed(self.connection);
        }
    }
}

struct MemoryBody {
    state: Arc<ServerState>,
    connection: u64,
    idle: Duration,
    /// `None` once the body has ended, failed or been released.
    player: tokio::sync::Mutex<Option<Player>>,
    released: ReleaseSignal,
    finished: AtomicBool,
}

impl MemoryBody {
    fn close_unless_finished(&self) {
        if !self.finished.load(Ordering::SeqCst) {
            self.state.mark_closed(self.connection);
        }
    }
}

#[async_trait::async_trait]
impl ResponseBody for MemoryBody {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        let mut player = tokio::select! {
            player = self.player.lock() => player,
            _ = self.released.raised() => return Err(HttpError::Cancelled),
        };
        if self.released.is_raised() {
            return Err(HttpError::Cancelled);
        }
        let Some(playing) = player.as_mut() else {
            return Err(HttpError::Cancelled);
        };
        let read = tokio::select! {
            biased;
            _ = self.released.raised() => return Err(HttpError::Cancelled),
            read = tokio::time::timeout(self.idle, playing.next()) => read,
        };
        let result = read.unwrap_or_else(|_| Err(timed_out("a read of the body", self.idle)));
        match &result {
            Ok(Some(_)) => {}
            Ok(None) => {
                self.finished.store(true, Ordering::SeqCst);
                *player = None;
            }
            Err(_) => {
                self.close_unless_finished();
                *player = None;
            }
        }
        result
    }

    fn release(&self) {
        if self.released.raise() {
            self.close_unless_finished();
        }
        if let Ok(mut player) = self.player.try_lock() {
            *player = None;
        }
    }
}

impl Drop for MemoryBody {
    fn drop(&mut self) {
        self.close_unless_finished();
    }
}

/// The port and the target (path and query) of an `http` URL on this machine.
fn locate(url: &str) -> Result<(u16, String), HttpError> {
    let malformed = || HttpError::Unexpected {
        detail: format!("not a URL this client can use: {url:?}"),
    };
    let rest = url.strip_prefix("http://").ok_or_else(malformed)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, target) = rest.split_at(end);
    let target = target.split('#').next().unwrap_or("");
    let target = match target {
        "" => "/".to_owned(),
        t if t.starts_with('?') => format!("/{t}"),
        t => t.to_owned(),
    };
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']').ok_or_else(malformed)?;
        (host, after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err(malformed());
    }
    let port = match port {
        Some(port) => port.parse::<u16>().map_err(|_| malformed())?,
        None => 80,
    };
    match host {
        "127.0.0.1" | "localhost" | "::1" => Ok((port, target)),
        _ => Err(HttpError::Connect {
            detail: format!("the in-memory client resolves no name but this machine: {host}"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_a_url_on_this_machine() {
        assert_eq!(
            locate("http://127.0.0.1:8080/a/b?c=d#e").unwrap(),
            (8080, "/a/b?c=d".to_owned())
        );
        assert_eq!(locate("http://localhost:9").unwrap(), (9, "/".to_owned()));
        assert_eq!(locate("http://[::1]:7?q").unwrap(), (7, "/?q".to_owned()));
    }

    #[test]
    fn a_malformed_url_is_unexpected() {
        for url in [
            "not a url",
            "http://[::1",
            "http://:80/",
            "http://127.0.0.1:x/",
        ] {
            assert!(
                matches!(locate(url), Err(HttpError::Unexpected { .. })),
                "{url}"
            );
        }
    }

    #[test]
    fn another_host_does_not_resolve() {
        assert!(matches!(
            locate("http://example.invalid/"),
            Err(HttpError::Connect { .. })
        ));
    }
}
