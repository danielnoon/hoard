//! The one error shape, and the one place an error code gets its status.

use axum::Json;
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use hoard_api::{ApiError, CollectionId, ErrorCode, QueryMistake, TagsInUse, TakenBy};

/// A failed request. A handler returns `Result<_, ApiFailure>`; the response is the
/// status for its code and an [`ApiError`] body.
#[derive(Debug)]
pub struct ApiFailure {
    code: ErrorCode,
    message: String,
    mistakes: Vec<QueryMistake>,
    collection: Option<CollectionId>,
    /// Who has a refused name, and the text refused.
    taken: Option<Box<(TakenBy, String)>>,
    in_use: Option<Box<TagsInUse>>,
    /// Headers the response carries besides those its status brings.
    headers: Vec<(HeaderName, HeaderValue)>,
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
            mistakes: Vec::new(),
            collection: None,
            taken: None,
            in_use: None,
            headers: Vec::new(),
        }
    }

    /// The error names this collection, one a move of several was refused for.
    pub fn with_collection(mut self, collection: CollectionId) -> ApiFailure {
        self.collection = Some(collection);
        self
    }

    /// The error names the tag that has the name `refused`.
    pub fn with_taken(mut self, taken_by: TakenBy, refused: String) -> ApiFailure {
        self.taken = Some(Box::new((taken_by, refused)));
        self
    }

    /// The error says what uses the tags.
    pub fn with_in_use(mut self, in_use: TagsInUse) -> ApiFailure {
        self.in_use = Some(Box::new(in_use));
        self
    }

    /// The response also carries this header.
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> ApiFailure {
        self.headers.push((name, value));
        self
    }

    /// `invalid_query`, carrying the query's mistakes in order of position.
    pub fn invalid_query(mistakes: Vec<QueryMistake>) -> ApiFailure {
        ApiFailure {
            code: ErrorCode::InvalidQuery,
            message: "the query has mistakes".into(),
            mistakes,
            collection: None,
            taken: None,
            in_use: None,
            headers: Vec::new(),
        }
    }

    /// The status every response with this code has.
    fn status(&self) -> StatusCode {
        match self.code {
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            ErrorCode::Unauthenticated => StatusCode::UNAUTHORIZED,
            ErrorCode::Forbidden => StatusCode::FORBIDDEN,
            ErrorCode::InvalidRequest | ErrorCode::InvalidQuery => StatusCode::BAD_REQUEST,
            ErrorCode::NameTaken
            | ErrorCode::Permanent
            | ErrorCode::PortInUse
            | ErrorCode::NotSharing
            | ErrorCode::InUse
            | ErrorCode::NotTrashed
            | ErrorCode::ResultChanged
            | ErrorCode::TooManyPages
            | ErrorCode::TagsInUse
            | ErrorCode::UploadIncomplete => StatusCode::CONFLICT,
            ErrorCode::OffsetMismatch => StatusCode::CONFLICT,
            ErrorCode::CodeUsed
            | ErrorCode::CodeExpired
            | ErrorCode::UploadExpired
            | ErrorCode::NotMedia
            | ErrorCode::NotConvertible => StatusCode::GONE,
            ErrorCode::UploadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ErrorCode::UnsupportedVersion => StatusCode::PRECONDITION_FAILED,
            ErrorCode::RangeNotSatisfiable => StatusCode::RANGE_NOT_SATISFIABLE,
            ErrorCode::Stopping => StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Internal | ErrorCode::Unknown => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

/// A database error is the server's failure, never the request's: the response says
/// `internal` and the cause goes to the log, not to the client.
impl From<crate::db::Error> for ApiFailure {
    fn from(error: crate::db::Error) -> Self {
        tracing::error!("a database operation failed: {error}");
        ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
    }
}

/// A port in use is the request's to know about, and a server stopping is no failure:
/// it is logged as information. Any other refusal is the server's, and goes to the log.
impl From<crate::network::OpenError> for ApiFailure {
    fn from(error: crate::network::OpenError) -> Self {
        use crate::network::OpenError;
        match error {
            OpenError::PortInUse(port) => ApiFailure::new(
                ErrorCode::PortInUse,
                format!("port {port} is in use by another program"),
            ),
            OpenError::Stopping => {
                tracing::info!("the network listener was not opened: the server is stopping");
                ApiFailure::new(ErrorCode::Stopping, "the server is stopping")
            }
            error @ OpenError::Io { .. } => {
                tracing::error!("could not open the network listener: {error}");
                ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
            }
        }
    }
}

impl IntoResponse for ApiFailure {
    fn into_response(self) -> Response {
        let status = self.status();
        let (taken_by, refused) = self.taken.map(|taken| *taken).unzip();
        let body = ApiError {
            code: self.code,
            message: self.message,
            mistakes: self.mistakes,
            collection: self.collection,
            taken_by,
            refused,
            in_use: self.in_use.map(|in_use| *in_use),
        };
        let mut response = (status, Json(body)).into_response();
        response.headers_mut().extend(self.headers);
        if status == StatusCode::UNAUTHORIZED {
            // RFC 9110: a 401 names the scheme it takes.
            response.headers_mut().insert(
                axum::http::header::WWW_AUTHENTICATE,
                axum::http::HeaderValue::from_static("Bearer"),
            );
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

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

    #[tokio::test]
    async fn each_new_code_has_its_status() {
        for (code, status) in [
            (ErrorCode::Unauthenticated, StatusCode::UNAUTHORIZED),
            (ErrorCode::Forbidden, StatusCode::FORBIDDEN),
            (ErrorCode::InvalidRequest, StatusCode::BAD_REQUEST),
            (ErrorCode::InvalidQuery, StatusCode::BAD_REQUEST),
            (ErrorCode::NameTaken, StatusCode::CONFLICT),
            (ErrorCode::Permanent, StatusCode::CONFLICT),
            (ErrorCode::PortInUse, StatusCode::CONFLICT),
            (ErrorCode::NotSharing, StatusCode::CONFLICT),
            (ErrorCode::InUse, StatusCode::CONFLICT),
            (ErrorCode::TagsInUse, StatusCode::CONFLICT),
            (ErrorCode::CodeUsed, StatusCode::GONE),
            (ErrorCode::CodeExpired, StatusCode::GONE),
            (ErrorCode::OffsetMismatch, StatusCode::CONFLICT),
            (ErrorCode::UploadExpired, StatusCode::GONE),
            (ErrorCode::NotMedia, StatusCode::GONE),
            (ErrorCode::NotConvertible, StatusCode::GONE),
            (ErrorCode::NotTrashed, StatusCode::CONFLICT),
            (ErrorCode::ResultChanged, StatusCode::CONFLICT),
            (ErrorCode::TooManyPages, StatusCode::CONFLICT),
            (ErrorCode::UploadIncomplete, StatusCode::CONFLICT),
            (ErrorCode::UploadTooLarge, StatusCode::PAYLOAD_TOO_LARGE),
            (
                ErrorCode::UnsupportedMediaType,
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ),
            (
                ErrorCode::UnsupportedVersion,
                StatusCode::PRECONDITION_FAILED,
            ),
            (
                ErrorCode::RangeNotSatisfiable,
                StatusCode::RANGE_NOT_SATISFIABLE,
            ),
            (ErrorCode::Stopping, StatusCode::SERVICE_UNAVAILABLE),
        ] {
            assert_eq!(ApiFailure::new(code, "").into_response().status(), status);
        }
    }

    #[tokio::test]
    async fn an_invalid_query_carries_its_mistakes() {
        let mistake = QueryMistake {
            start: 0,
            end: 3,
            reason: hoard_api::MistakeReason::NoSuchTag,
            unfinished: false,
        };
        let response = ApiFailure::invalid_query(vec![mistake]).into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = body(response).await;
        assert_eq!(body["code"], "invalid_query");
        assert_eq!(
            body["mistakes"],
            serde_json::json!([{"start": 0, "end": 3, "reason": "no_such_tag", "unfinished": false}])
        );
    }

    #[tokio::test]
    async fn unauthenticated_names_the_bearer_scheme() {
        let response = ApiFailure::new(ErrorCode::Unauthenticated, "who?").into_response();
        assert_eq!(response.headers()["www-authenticate"], "Bearer");
        let response = ApiFailure::new(ErrorCode::Forbidden, "no").into_response();
        assert!(response.headers().get("www-authenticate").is_none());
    }

    #[tokio::test]
    async fn a_database_error_is_internal_and_its_cause_goes_to_the_log() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::fmt()
            .with_writer({
                let log = log.clone();
                move || Log(log.clone())
            })
            .with_ansi(false)
            .finish();
        let cause = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            Some("the disk image is malformed".into()),
        );
        let failure = tracing::subscriber::with_default(subscriber, || ApiFailure::from(cause));
        let response = failure.into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = body(response).await;
        assert_eq!(body["code"], "internal");
        assert!(
            !body["message"].as_str().unwrap().contains("malformed"),
            "the cause reached the client: {body}"
        );
        let log = String::from_utf8(log.lock().unwrap().clone()).unwrap();
        assert!(
            log.contains("malformed"),
            "the cause is not in the log: {log:?}"
        );
    }

    /// What `failure` logs, and the response it becomes.
    async fn logged(failure: impl FnOnce() -> ApiFailure) -> (String, Response) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::fmt()
            .with_writer({
                let log = log.clone();
                move || Log(log.clone())
            })
            .with_ansi(false)
            .finish();
        let failure = tracing::subscriber::with_default(subscriber, failure);
        let log = String::from_utf8(log.lock().unwrap().clone()).unwrap();
        (log, failure.into_response())
    }

    #[tokio::test]
    async fn opening_while_stopping_is_unavailable_and_logged_as_information() {
        let (log, response) = logged(|| crate::network::OpenError::Stopping.into()).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body(response).await["code"], "stopping");
        assert!(log.contains("INFO"), "{log:?}");
        assert!(!log.contains("ERROR"), "{log:?}");
    }

    #[tokio::test]
    async fn any_other_refusal_to_open_is_internal_and_logged_as_an_error() {
        let (log, response) = logged(|| {
            crate::network::OpenError::Io {
                port: 4673,
                error: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
            }
            .into()
        })
        .await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body(response).await["code"], "internal");
        assert!(log.contains("ERROR") && log.contains("4673"), "{log:?}");
    }

    /// A writer for the log that a test reads back.
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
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
