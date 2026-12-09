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
    pub fn new(code: ErrorCode, message: impl Into<String>) -> ApiFailure {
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
