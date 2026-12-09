//! An [`HttpClient`] that plays a scripted server's routes without a socket.

use std::time::Duration;

use crate::http::{HttpClient, HttpError, HttpRequest, HttpResponse, OpenResponse, StreamTimeouts};

/// Plays the routes of the [`ScriptedServer`](super::ScriptedServer) its URLs name,
/// without opening a connection, and follows the contract by construction.
#[derive(Debug, Default)]
pub struct MemoryHttpClient {}

impl MemoryHttpClient {
    pub fn new() -> Self {
        MemoryHttpClient {}
    }
}

#[async_trait::async_trait]
impl HttpClient for MemoryHttpClient {
    async fn send(
        &self,
        _request: HttpRequest,
        _timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Unexpected {
            detail: "not written yet".into(),
        })
    }

    async fn open(
        &self,
        _request: HttpRequest,
        _timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        Err(HttpError::Unexpected {
            detail: "not written yet".into(),
        })
    }
}
