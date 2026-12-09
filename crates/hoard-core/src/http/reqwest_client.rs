//! The desktop's [`HttpClient`], over reqwest.

use std::time::Duration;

use super::{HttpClient, HttpError, HttpRequest, HttpResponse, OpenResponse, StreamTimeouts};

/// The desktop's HTTP client. Must be polled on a tokio runtime: the core's own.
pub struct ReqwestHttpClient {}

impl ReqwestHttpClient {
    pub fn new() -> Self {
        ReqwestHttpClient {}
    }
}

impl Default for ReqwestHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl HttpClient for ReqwestHttpClient {
    async fn send(
        &self,
        _request: HttpRequest,
        _timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        Err(not_written())
    }

    async fn open(
        &self,
        _request: HttpRequest,
        _timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        Err(not_written())
    }
}

fn not_written() -> HttpError {
    HttpError::Unexpected {
        detail: "not written yet".into(),
    }
}
