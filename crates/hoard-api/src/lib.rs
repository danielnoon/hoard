//! Request and response types shared by the Hoard server and core.
//!
//! Every type here derives `ToSchema`, from which the server builds the OpenAPI document
//! checked in beside this file as `openapi.json` (docs/design/server.md).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The version of the API this crate describes.
///
/// Raised only by a change that breaks existing clients; an addition does not raise it.
/// A client built for version N that meets a server reporting more than N asks the user
/// to update the app, and one reporting less, to update the server.
pub const API_VERSION: u32 = 1;

/// What `GET /api/server-info` returns: which API and which build a server speaks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ServerInfo {
    /// The server's [`API_VERSION`].
    pub api_version: u32,
    /// The server's own version, for display and bug reports. Clients do not compare
    /// it.
    pub server_version: String,
}

/// The body of every response whose status is not a success.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ApiError {
    /// What went wrong, as a stable code. Clients decide what to show from this.
    pub code: ErrorCode,
    /// A description in English for developers and logs. Never shown to users, and not
    /// stable.
    pub message: String,
}

/// The stable, machine-readable reason a request failed.
///
/// A code is never renamed or reused. A new one may be added without raising
/// [`API_VERSION`], so a client reads a code it does not know as [`ErrorCode::Unknown`]
/// and falls back on the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Nothing is found at the path.
    NotFound,
    /// The path exists but does not take the request's method.
    MethodNotAllowed,
    /// The server failed in a way the request could not have caused.
    Internal,
    /// A code this build does not know; a newer server sent it. Never sent by a server,
    /// and left out of the OpenAPI document.
    #[serde(other, skip_serializing)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn server_info_wire_form() {
        let info = ServerInfo {
            api_version: 1,
            server_version: "0.1.0".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            json!({"api_version": 1, "server_version": "0.1.0"})
        );
    }

    #[test]
    fn error_wire_form() {
        let error = ApiError {
            code: ErrorCode::MethodNotAllowed,
            message: "no".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({"code": "method_not_allowed", "message": "no"})
        );
    }

    #[test]
    fn codes_read_back_as_written() {
        for code in [
            ErrorCode::NotFound,
            ErrorCode::MethodNotAllowed,
            ErrorCode::Internal,
        ] {
            let text = serde_json::to_string(&code).unwrap();
            assert_eq!(serde_json::from_str::<ErrorCode>(&text).unwrap(), code);
        }
    }

    #[test]
    fn a_code_from_a_newer_server_reads_as_unknown() {
        let error: ApiError =
            serde_json::from_value(json!({"code": "teapot", "message": "short and stout"}))
                .unwrap();
        assert_eq!(error.code, ErrorCode::Unknown);
    }

    #[test]
    fn unknown_is_not_a_code_servers_send() {
        assert!(serde_json::to_string(&ErrorCode::Unknown).is_err());
    }
}
