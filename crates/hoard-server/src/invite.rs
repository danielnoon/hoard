//! The command-line invite: asks a running server, over its local socket and as the
//! library's owner, to make an invite (docs/design/auth.md, Pairing).

use std::fmt;
use std::io;
use std::path::Path;
use std::time::Duration;

use hoard_api::{ApiError, CodeMade, InviteRequest, Role};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;

use crate::local_endpoint;

/// How long [`make`] waits for the server to answer before giving up.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// Why an invite was not made.
#[derive(Debug)]
pub enum InviteError {
    /// Nothing answers on the socket: no server runs on the library.
    NotRunning,
    /// The server refused, in the API's error shape.
    Refused(Box<ApiError>),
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

/// Asks the server listening on `socket` for an invite for a new user `name` with `role`,
/// giving up after [`TIMEOUT`].
pub async fn make(socket: &Path, name: &str, role: Role) -> Result<CodeMade, InviteError> {
    make_with_timeout(socket, name, role, TIMEOUT).await
}

/// [`make`] with an explicit timeout for the socket connection and HTTP exchange.
pub async fn make_with_timeout(
    socket: &Path,
    name: &str,
    role: Role,
    timeout: Duration,
) -> Result<CodeMade, InviteError> {
    tokio::time::timeout(timeout, exchange(socket, name, role))
        .await
        .unwrap_or_else(|_| {
            Err(InviteError::Failed(format!(
                "the server did not answer within {}s",
                timeout.as_secs()
            )))
        })
}

async fn exchange(socket: &Path, name: &str, role: Role) -> Result<CodeMade, InviteError> {
    let stream = local_endpoint::connect(socket)
        .await
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => InviteError::NotRunning,
            _ => InviteError::Failed(format!(
                "could not connect to {}: {error}",
                socket.display()
            )),
        })?;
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
            Ok(error) => Err(InviteError::Refused(Box::new(error))),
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
    use axum::serve::Listener as _;

    use super::*;
    use crate::local_endpoint::{LocalListener, default_path};
    use crate::scratch::Scratch;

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

    #[tokio::test]
    async fn missing_or_stale_socket_reports_not_running() {
        let scratch = Scratch::new();
        let socket = default_path(scratch.path()).unwrap();
        assert!(matches!(
            make(&socket, "Sam", Role::Editor).await,
            Err(InviteError::NotRunning)
        ));

        // On Unix its file is left behind.
        drop(LocalListener::bind(&socket).await.unwrap());
        assert!(matches!(
            make(&socket, "Sam", Role::Editor).await,
            Err(InviteError::NotRunning)
        ));
    }

    #[tokio::test]
    async fn a_socket_path_no_server_can_have_reports_failed() {
        let scratch = Scratch::new();
        // Longer than a Unix socket's may be, and not the name of a pipe.
        let path = scratch.path().join("s".repeat(120));
        let error = make(&path, "Sam", Role::Editor).await.unwrap_err();
        assert!(matches!(error, InviteError::Failed(_)), "{error:?}");
    }

    #[cfg(unix)] // The refusal is by the socket file's mode.
    #[tokio::test]
    async fn a_socket_that_cannot_be_opened_reports_failed() {
        use std::os::unix::fs::PermissionsExt;
        use tokio::net::UnixListener;
        let scratch = Scratch::new();
        let unreadable = scratch.path().join("unreadable.sock");
        let _listener = UnixListener::bind(&unreadable).unwrap();
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
        let error = make(&unreadable, "Sam", Role::Editor).await.unwrap_err();
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(matches!(error, InviteError::Failed(_)), "{error:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_server_times_out_with_failed() {
        let scratch = Scratch::new();
        let socket = default_path(scratch.path()).unwrap();
        let mut listener = LocalListener::bind(&socket).await.unwrap();
        let _accept = tokio::spawn(async move {
            let _stream = listener.accept().await;
            std::future::pending::<()>().await;
        });

        let started = tokio::time::Instant::now();
        let error = make(&socket, "Sam", Role::Editor).await.unwrap_err();
        assert_eq!(started.elapsed(), TIMEOUT);
        match error {
            InviteError::Failed(why) => assert!(why.contains("10s"), "{why}"),
            other => panic!("expected Failed timeout, got {other:?}"),
        }
    }
}
