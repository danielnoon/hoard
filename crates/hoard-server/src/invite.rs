//! The command-line invite: asks a running server, over its local socket and as the
//! library's owner, to make an invite (docs/design/auth.md, Pairing).

use std::fmt;
use std::path::Path;

use hoard_api::{ApiError, CodeMade, ErrorCode, InviteRequest, Role};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;

/// Why an invite was not made.
#[derive(Debug)]
pub enum InviteError {
    /// Nothing answers on the socket: no server runs on the library.
    NotRunning,
    /// The server refused, in the API's error shape.
    Refused(ApiError),
    /// The conversation failed in some other way.
    Failed(String),
}

impl fmt::Display for InviteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InviteError::NotRunning => f.write_str("no server is running on that library"),
            InviteError::Refused(error) if error.code == ErrorCode::NotSharing => f.write_str(
                "sharing is off, so an invite's link would have no address: \
                 start the server without --local-only, or turn sharing on",
            ),
            InviteError::Refused(error) => f.write_str(&error.message),
            InviteError::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for InviteError {}

/// Asks the server listening on `socket` for an invite for a new user `name` with `role`.
pub async fn make(socket: &Path, name: &str, role: Role) -> Result<CodeMade, InviteError> {
    let stream = UnixStream::connect(socket)
        .await
        .map_err(|_| InviteError::NotRunning)?;
    let failed = |error: &dyn fmt::Display| InviteError::Failed(error.to_string());
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|error| failed(&error))?;
    tokio::spawn(connection);
    let body = serde_json::to_vec(&InviteRequest {
        name: name.to_owned(),
        role,
    })
    .map_err(|error| failed(&error))?;
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/invites")
        .header(hyper::header::HOST, "localhost")
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body)))
        .map_err(|error| failed(&error))?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|error| failed(&error))?;
    let success = response.status().is_success();
    let bytes = response
        .into_body()
        .collect()
        .await
        .map_err(|error| failed(&error))?
        .to_bytes();
    if success {
        serde_json::from_slice(&bytes).map_err(|error| failed(&error))
    } else {
        match serde_json::from_slice::<ApiError>(&bytes) {
            Ok(error) => Err(InviteError::Refused(error)),
            Err(error) => Err(failed(&error)),
        }
    }
}
