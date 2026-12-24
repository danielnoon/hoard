//! The API client: one typed call per endpoint, over the platform's [`HttpClient`]
//! (docs/design/core.md, "What lives in the core"; docs/design/server.md, "HTTP API").
//!
//! A call sends its request through the trait, decodes a success as the operation's
//! `hoard-api` type, and reads any other status as [`ClientError::Refused`] with the
//! server's [`ErrorCode`]. The client does no retrying and no logging.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use hoard_api::{API_VERSION, ApiError, ErrorCode, QueryMistake, ServerInfo};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::events::shared::Answers;
use crate::http::{HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse};
use crate::pairing;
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

/// Why a call did not give its result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The exchange failed; see [`HttpError`] for whether anything reached the server.
    Http(HttpError),
    /// The server answered with a failure status. `code` is `Unknown`, and `message`
    /// empty, when the body was not an [`ApiError`]; `status` is then all there is
    /// (docs/design/server.md, "Errors").
    Refused {
        status: u16,
        code: ErrorCode,
        message: String,
        /// For `invalid_query`, every mistake in the query; empty otherwise.
        mistakes: Vec<QueryMistake>,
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
            ClientError::Refused {
                status,
                code,
                message,
                mistakes,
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

/// A client for one server: the bundled one over its local socket (as the owner), or a
/// library reached over the network as a paired device.
#[derive(Clone)]
pub struct ApiClient {
    http: Arc<dyn HttpClient>,
    base: String,
    token: Option<DeviceToken>,
    /// Told of every answer but the event stream's own, which the stream follows itself.
    answers: Option<Answers>,
    /// The limit on each request.
    limit: Duration,
}

impl fmt::Debug for ApiClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiClient")
            .field("base", &self.base)
            .field("token", &self.token.is_some())
            .finish()
    }
}

impl ApiClient {
    /// The client for the bundled server; `http` is bound to its local socket, where the
    /// peer is the owner and no token is needed.
    pub fn local(http: Arc<dyn HttpClient>) -> ApiClient {
        ApiClient {
            http,
            base: "http://localhost".to_owned(),
            token: None,
            answers: None,
            limit: REQUEST_TIMEOUT,
        }
    }

    /// A client for the server at `base` that holds no token, for what needs none:
    /// reading and using a pairing code, and asking for a proof.
    pub(crate) fn anonymous(http: Arc<dyn HttpClient>, base: String) -> ApiClient {
        ApiClient {
            http,
            base: base.trim_end_matches('/').to_owned(),
            token: None,
            answers: None,
            limit: REQUEST_TIMEOUT,
        }
    }

    /// A client for the server at `base`, as the device `token` belongs to.
    pub fn with_token(http: Arc<dyn HttpClient>, base: String, token: DeviceToken) -> ApiClient {
        ApiClient {
            http,
            base: base.trim_end_matches('/').to_owned(),
            token: Some(token),
            answers: None,
            limit: REQUEST_TIMEOUT,
        }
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

    pub fn base(&self) -> &str {
        &self.base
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

    /// The request for `path`, with the token when the client has one.
    fn request(
        &self,
        method: HttpMethod,
        path: &str,
        body: Option<Vec<u8>>,
        extra_headers: Vec<HttpHeader>,
    ) -> HttpRequest {
        let mut headers = extra_headers;
        if let Some(token) = &self.token {
            headers.push(HttpHeader::new(
                "authorization",
                format!("Bearer {}", token.as_str()),
            ));
        }
        if body.is_some() {
            headers.push(HttpHeader::new("content-type", "application/json"));
        }
        HttpRequest {
            method,
            url: format!("{}{path}", self.base),
            headers,
            body: body.unwrap_or_default(),
        }
    }

    /// The failure a non-success response's body describes.
    fn refusal(status: u16, body: &[u8]) -> ClientError {
        let (code, message, mistakes) = match serde_json::from_slice::<ApiError>(body) {
            Ok(error) => (error.code, error.message, error.mistakes),
            Err(_) => (ErrorCode::Unknown, String::new(), Vec::new()),
        };
        ClientError::Refused {
            status,
            code,
            message,
            mistakes,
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
        let response = self.http.send(request, self.limit).await?;
        if let Some(answers) = &self.answers {
            answers.note(response.head.status);
        }
        if (200..300).contains(&response.head.status) {
            return Ok(response);
        }
        Err(Self::refusal(response.head.status, &response.body))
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
