//! The command-line invite: asks a running server, over its local socket and as the
//! library's owner, to make an invite (docs/design/auth.md, Pairing).

use std::fmt;
use std::path::Path;

use hoard_api::{ApiError, CodeMade, InviteRequest, Role};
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

/// How long a code has left, in words, as the command line says it: whole hours to the
/// nearest hour, or whole minutes under an hour.
pub fn lasts(remaining_ms: i64) -> String {
    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;
    let plural = |n: i64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    if remaining_ms < HOUR {
        plural((remaining_ms.max(0) + MINUTE / 2) / MINUTE, "minute")
    } else {
        plural((remaining_ms + HOUR / 2) / HOUR, "hour")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_left_is_rounded_to_the_nearest_hour_or_minute() {
        assert_eq!(lasts(24 * 3_600_000 - 7), "24 hours");
        assert_eq!(lasts(24 * 3_600_000), "24 hours");
        assert_eq!(lasts(3_600_000), "1 hour");
        assert_eq!(lasts(90 * 60_000), "2 hours");
        assert_eq!(lasts(10 * 60_000 - 5), "10 minutes");
        assert_eq!(lasts(60_000), "1 minute");
        assert_eq!(lasts(-5), "0 minutes");
    }
}
