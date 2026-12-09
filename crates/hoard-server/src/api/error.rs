//! The one error shape, and the one place an error code gets its status.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use hoard_api::{ApiError, ErrorCode};

/// A failed request. A handler returns `Result<_, ApiFailure>`; the response is the
/// status for its code and an [`ApiError`] body.
#[derive(Debug)]
pub struct ApiFailure {
    code: ErrorCode,
    message: String,
}

impl ApiFailure {
    /// `message` is for developers and logs; clients go by the code.
    ///
    /// `ErrorCode::Unknown` is sent as `Internal`: it is the code a client reads when a
    /// newer server sends one it does not know, never one a server means.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> ApiFailure {
        let code = match code {
            ErrorCode::Unknown => ErrorCode::Internal,
            code => code,
        };
        ApiFailure {
            code,
            message: message.into(),
        }
    }

    /// The status every response with this code has.
    fn status(&self) -> StatusCode {
        match self.code {
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            ErrorCode::Internal | ErrorCode::Unknown => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for ApiFailure {
    fn into_response(self) -> Response {
        let status = self.status();
        let body = ApiError {
            code: self.code,
            message: self.message,
        };
        (status, Json(body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn body(response: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn a_failure_is_its_status_and_the_error_shape() {
        let response = ApiFailure::new(ErrorCode::NotFound, "gone").into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            body(response).await,
            serde_json::json!({"code": "not_found", "message": "gone"})
        );
    }

    /// `Unknown` is for clients reading a newer server. A server that used it would send a
    /// code its own document does not list, so it is sent as `internal`.
    #[tokio::test]
    async fn unknown_is_sent_as_internal() {
        let response = ApiFailure::new(ErrorCode::Unknown, "what").into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body(response).await["code"], "internal");
    }
}
