//! The API client: one typed call per endpoint, over the platform's [`HttpClient`]
//! (docs/design/core.md, "What lives in the core"; docs/design/server.md, "HTTP API").
//!
//! A call sends its request through the trait, decodes a success as the operation's
//! `hoard-api` type, and reads any other status as [`ClientError::Refused`] with the
//! server's [`ErrorCode`]. The client does no logging, and no retrying but one: a request
//! the library did nothing with is sent once more when a paired library's address was
//! chosen again for it ([`ApiClient::send_where_chosen`]).

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use hoard_api::{
    API_VERSION, ApiError, CollectionId, ErrorCode, QueryMistake, ServerInfo, TagsInUse, TakenBy,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::watch;

use crate::addresses::is_https;
use crate::events::shared::Answers;
use crate::http::{
    HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead,
};
use crate::pairing;
use crate::route::{self, Passed, Route};
use crate::runtime::TaskFailed;
use crate::secrets::{SecretStore, SecretStoreError};

mod calls;

pub use calls::{GridPlace, NOT_HERE, OPERATIONS, ThumbnailSize};

/// The limit on every request a client sends, unless it was given another.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// A device's bearer token. Its `Debug` form shows nothing of it.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceToken(String);

impl DeviceToken {
    pub fn new(token: String) -> DeviceToken {
        DeviceToken(token)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DeviceToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceToken(…)")
    }
}

/// What the library says of a refused command on tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagRefusal {
    /// `refused` is the name or alias refused, as the request gave it.
    Taken {
        by: TakenBy,
        refused: String,
    },
    InUse(TagsInUse),
}

/// Why a call did not give its result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The exchange failed; see [`HttpError`] for whether anything reached the server.
    Http(HttpError),
    /// None of the library's addresses proved to be it. The request was not sent, or the
    /// library did nothing with it.
    NoAnswer {
        detail: String,
        /// The addresses that were asked, in the library's order.
        asked: Vec<String>,
        /// The addresses the platform held back, in the library's order.
        held_back: Vec<String>,
    },
    /// The server answered with a failure status. `code` is `Unknown`, and `message`
    /// empty, when the body was not an [`ApiError`]; `status` is then all there is
    /// (docs/design/server.md, "Errors").
    Refused {
        status: u16,
        code: ErrorCode,
        message: String,
        /// For `invalid_query`, every mistake in the query; empty otherwise.
        mistakes: Vec<QueryMistake>,
        /// For `name_taken` from a move of several collections, one the name was refused
        /// for; `None` otherwise.
        collection: Option<CollectionId>,
        /// For `name_taken` of a tag's name and for `tags_in_use`, what the library says
        /// of it; `None` otherwise. Boxed, to keep the error small.
        tag: Option<Box<TagRefusal>>,
    },
    /// A success whose body is not what the operation returns.
    Protocol {
        detail: String,
    },
    /// The server speaks a newer API than this client; the app needs updating.
    ServerTooNew {
        server_api: u32,
    },
    /// The server speaks an older API than this client; the server needs updating.
    ServerTooOld {
        server_api: u32,
    },
    /// No token is kept for this server.
    NotPaired,
    /// The text is not a pairing link.
    NotAPairingLink,
    /// The text is a pairing link of a library too old for this client.
    OlderLink,
    SecretStore(SecretStoreError),
    /// The core's own task failed: it panicked, or the core stopped.
    Internal {
        detail: String,
    },
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Http(error) => error.fmt(f),
            ClientError::NoAnswer { detail, .. } => {
                write!(f, "no address of the library answered: {detail}")
            }
            ClientError::Refused {
                status,
                code,
                message,
                mistakes,
                ..
            } => {
                write!(f, "refused with {status} ({code:?}): {message}")?;
                for mistake in mistakes {
                    write!(
                        f,
                        "; {:?} at {}..{}{}",
                        mistake.reason,
                        mistake.start,
                        mistake.end,
                        if mistake.unfinished {
                            " (unfinished)"
                        } else {
                            ""
                        }
                    )?;
                }
                Ok(())
            }
            ClientError::Protocol { detail } => write!(f, "unusable response: {detail}"),
            ClientError::ServerTooNew { server_api } => write!(
                f,
                "the server speaks API {server_api}, newer than this app's {API_VERSION}"
            ),
            ClientError::ServerTooOld { server_api } => write!(
                f,
                "the server speaks API {server_api}, older than this app's {API_VERSION}"
            ),
            ClientError::NotPaired => write!(f, "not paired with this server"),
            ClientError::NotAPairingLink => write!(f, "not a pairing link"),
            ClientError::OlderLink => write!(
                f,
                "the pairing link is an older server's; the server needs updating"
            ),
            ClientError::SecretStore(error) => error.fmt(f),
            ClientError::Internal { detail } => write!(f, "internal error: {detail}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<HttpError> for ClientError {
    fn from(error: HttpError) -> Self {
        ClientError::Http(error)
    }
}

impl From<SecretStoreError> for ClientError {
    fn from(error: SecretStoreError) -> Self {
        ClientError::SecretStore(error)
    }
}

impl From<TaskFailed> for ClientError {
    fn from(failed: TaskFailed) -> Self {
        ClientError::Internal {
            detail: failed.detail,
        }
    }
}

/// Where a client's requests go.
#[derive(Clone)]
enum Server {
    /// One address, asked with the token when there is one.
    Fixed {
        base: String,
        token: Option<DeviceToken>,
    },
    /// The address chosen among a paired library's, which alone gets the token.
    Routed(Arc<Route>),
}

/// A client for one server: the bundled one over its local socket (as the owner), or a
/// library reached over the network as a paired device.
#[derive(Clone)]
pub struct ApiClient {
    http: Arc<dyn HttpClient>,
    server: Server,
    /// Told of every answer but the event stream's own, which the stream follows itself.
    answers: Option<Answers>,
    /// The limit on each request.
    limit: Duration,
}

impl fmt::Debug for ApiClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiClient")
            .field("base", &self.base())
            .field(
                "token",
                &!matches!(self.server, Server::Fixed { token: None, .. }),
            )
            .finish()
    }
}

impl ApiClient {
    fn of(http: Arc<dyn HttpClient>, server: Server) -> ApiClient {
        ApiClient {
            http,
            server,
            answers: None,
            limit: REQUEST_TIMEOUT,
        }
    }

    /// The client for the bundled server; `http` is bound to its local socket, where the
    /// peer is the owner and no token is needed.
    pub fn local(http: Arc<dyn HttpClient>) -> ApiClient {
        ApiClient::of(
            http,
            Server::Fixed {
                base: "http://localhost".to_owned(),
                token: None,
            },
        )
    }

    /// A client for the server at `base` that holds no token, for what needs none:
    /// reading and using a pairing code, and asking for a proof.
    pub(crate) fn anonymous(http: Arc<dyn HttpClient>, base: String) -> ApiClient {
        ApiClient::of(
            http,
            Server::Fixed {
                base: base.trim_end_matches('/').to_owned(),
                token: None,
            },
        )
    }

    /// A client for the server at `base`, as the device `token` belongs to.
    pub fn with_token(http: Arc<dyn HttpClient>, base: String, token: DeviceToken) -> ApiClient {
        ApiClient::of(
            http,
            Server::Fixed {
                base: base.trim_end_matches('/').to_owned(),
                token: Some(token),
            },
        )
    }

    /// A client for the paired library `route` leads to, at whichever of its addresses is
    /// chosen.
    pub(crate) fn routed(http: Arc<dyn HttpClient>, route: Arc<Route>) -> ApiClient {
        ApiClient::of(http, Server::Routed(route))
    }

    /// A client for the server at `base`, with the token `secrets` keeps for the library
    /// `id` names ([`pairing::token_key`]). [`ClientError::NotPaired`] if there is none.
    pub fn paired(
        http: Arc<dyn HttpClient>,
        base: String,
        id: &str,
        secrets: &dyn SecretStore,
    ) -> Result<ApiClient, ClientError> {
        match secrets.get(pairing::token_key(id))? {
            Some(token) => Ok(ApiClient::with_token(http, base, DeviceToken::new(token))),
            None => Err(ClientError::NotPaired),
        }
    }

    /// The client, telling `answers` whenever the server answers it.
    pub(crate) fn telling(self, answers: Answers) -> ApiClient {
        ApiClient {
            answers: Some(answers),
            ..self
        }
    }

    /// The client, giving each request `limit` in place of [`REQUEST_TIMEOUT`].
    pub(crate) fn within(self, limit: Duration) -> ApiClient {
        ApiClient { limit, ..self }
    }

    /// The server's address; of a library with several, the one in use or last used.
    pub fn base(&self) -> String {
        match &self.server {
            Server::Fixed { base, .. } => base.clone(),
            Server::Routed(route) => route.last(),
        }
    }

    /// The route the client's address is chosen by, for a paired library's client.
    pub(crate) fn route(&self) -> Option<&Arc<Route>> {
        match &self.server {
            Server::Fixed { .. } => None,
            Server::Routed(route) => Some(route),
        }
    }

    /// Told as an address is chosen and as it falls out of use, for who holds requests to
    /// [`ApiClient::readdress`]; `None` when there is nothing to choose.
    pub(crate) fn watch_address(&self) -> Option<watch::Receiver<Option<Passed>>> {
        self.route().map(|route| route.watch())
    }

    /// Gives `request`, one of [`ApiClient::file_request`] or
    /// [`ApiClient::thumbnail_request`], the address now in use and the token; whether
    /// that changed it. While no address is in use it keeps its own and loses the token.
    pub(crate) fn readdress(&self, request: &mut HttpRequest) -> bool {
        let Some(route) = self.route() else {
            return false;
        };
        // Its path, which no address has a part of.
        let Some(path) = request.url.rfind("/api/items/") else {
            return false;
        };
        let mut now = HttpRequest {
            url: request.url[path..].to_owned(),
            headers: request
                .headers
                .iter()
                .filter(|header| header.name != "authorization")
                .cloned()
                .collect(),
            ..request.clone()
        };
        match route.peek() {
            Some(passed) => now = route.address(now, &passed),
            None => route::address(&mut now, &request.url[..path], None),
        }
        let changed = *request != now;
        *request = now;
        changed
    }

    /// Reads the server's info and checks that it speaks this client's API version.
    pub async fn check_version(&self) -> Result<ServerInfo, ClientError> {
        let info = self.server_info().await?;
        match info.api_version.cmp(&API_VERSION) {
            std::cmp::Ordering::Equal => Ok(info),
            std::cmp::Ordering::Greater => Err(ClientError::ServerTooNew {
                server_api: info.api_version,
            }),
            std::cmp::Ordering::Less => Err(ClientError::ServerTooOld {
                server_api: info.api_version,
            }),
        }
    }

    /// The request for `path`, which is its URL until it is [sent](Self::send_where_chosen):
    /// only then is it given an address, and the token.
    fn request(
        &self,
        method: HttpMethod,
        path: &str,
        body: Option<Vec<u8>>,
        extra_headers: Vec<HttpHeader>,
    ) -> HttpRequest {
        let mut headers = extra_headers;
        if body.is_some() {
            headers.push(HttpHeader::new("content-type", "application/json"));
        }
        HttpRequest {
            method,
            url: path.to_owned(),
            headers,
            body: body.unwrap_or_default(),
        }
    }

    /// The `GET` of `path` for the platform to send.
    fn media_request(&self, path: &str) -> HttpRequest {
        let mut request = self.request(HttpMethod::Get, path, None, Vec::new());
        match &self.server {
            Server::Fixed { base, token } => {
                route::address(&mut request, base, token.as_ref());
                request
            }
            Server::Routed(route) => route.address_media(request),
        }
    }

    /// Sends `request` with `send` to the server's address, with the token. Of a library
    /// with several it is the one in use, which comes back with the answer. That one is
    /// chosen again when it does not connect, does not answer in time or, over plain HTTP,
    /// answers 401; and the request, which the library did nothing with in the first case
    /// and the last, is sent once more to the address then chosen. What that answers
    /// stands, a 401 included: the address has just passed.
    async fn send_where_chosen<B, F, Fut>(
        &self,
        mut request: HttpRequest,
        send: F,
    ) -> Result<((HttpResponseHead, B), Option<Passed>), ClientError>
    where
        F: Fn(HttpRequest) -> Fut,
        Fut: Future<Output = Result<(HttpResponseHead, B), HttpError>>,
    {
        let route = match &self.server {
            Server::Fixed { base, token } => {
                route::address(&mut request, base, token.as_ref());
                return Ok((send(request).await?, None));
            }
            Server::Routed(route) => route,
        };
        let mut sent_again = false;
        loop {
            let passed = route.current().await?;
            let result = send(route.address(request.clone(), &passed)).await;
            let not_taken = match &result {
                Err(HttpError::Connect { .. }) => true,
                Ok((head, _)) => head.status == 401 && !is_https(&passed.address) && !sent_again,
                Err(_) => false,
            };
            if not_taken || matches!(result, Err(HttpError::Timeout { .. })) {
                route.doubt(passed.epoch);
            }
            if not_taken && !sent_again {
                sent_again = true;
                continue;
            }
            return Ok((result?, Some(passed)));
        }
    }

    /// The failure a non-success response's body describes.
    fn refusal(status: u16, body: &[u8]) -> ClientError {
        let Ok(error) = serde_json::from_slice::<ApiError>(body) else {
            return ClientError::Refused {
                status,
                code: ErrorCode::Unknown,
                message: String::new(),
                mistakes: Vec::new(),
                collection: None,
                tag: None,
            };
        };
        let taken = (error.taken_by.zip(error.refused))
            .map(|(by, refused)| TagRefusal::Taken { by, refused });
        let tag = taken.or(error.in_use.map(TagRefusal::InUse));
        ClientError::Refused {
            status,
            code: error.code,
            message: error.message,
            mistakes: error.mistakes,
            collection: error.collection,
            tag: tag.map(Box::new),
        }
    }

    /// Sends one request and returns the response if its status is a success.
    async fn exchange(
        &self,
        method: HttpMethod,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Result<HttpResponse, ClientError> {
        let request = self.request(method, path, body, Vec::new());
        self.exchange_request(request).await
    }

    /// Sends `request` and returns the response if its status is a success.
    async fn exchange_request(&self, request: HttpRequest) -> Result<HttpResponse, ClientError> {
        let send = |request| async move {
            let response = self.http.send(request, self.limit).await?;
            Ok((response.head, response.body))
        };
        let ((head, body), passed) = self.send_where_chosen(request, send).await?;
        if let Some(answers) = &self.answers {
            let in_use = match (self.route(), passed) {
                (Some(route), Some(passed)) => route.is_at(passed.epoch),
                _ => true,
            };
            answers.note(head.status, in_use);
        }
        if (200..300).contains(&head.status) {
            return Ok(HttpResponse { head, body });
        }
        Err(Self::refusal(head.status, &body))
    }

    /// A call whose success body is a `T`.
    async fn call<T: DeserializeOwned>(
        &self,
        method: HttpMethod,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Result<T, ClientError> {
        let response = self.exchange(method, path, body).await?;
        serde_json::from_slice(&response.body).map_err(|error| ClientError::Protocol {
            detail: format!("the body is not what the call returns: {error}"),
        })
    }

    /// A call whose success has no body.
    async fn call_empty(
        &self,
        method: HttpMethod,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Result<(), ClientError> {
        self.exchange(method, path, body).await.map(|_| ())
    }
}

/// A request body, as JSON.
/// A value the server's API has no form for, such as `Role::Unknown`, is refused before
/// anything is sent.
fn json_body(value: &impl Serialize) -> Result<Option<Vec<u8>>, ClientError> {
    serde_json::to_vec(value)
        .map(Some)
        .map_err(|error| ClientError::Protocol {
            detail: format!("the request has no wire form: {error}"),
        })
}

#[cfg(test)]
mod tests;
