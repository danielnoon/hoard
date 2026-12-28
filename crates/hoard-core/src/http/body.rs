//! The streamed body the Rust clients share: how a read waits, times out and is released.
//! What gives the bytes is each client's own.

use std::time::Duration;

use super::release::ReleaseSignal;
use super::{HttpError, ResponseBody};

/// What gives a body's bytes. Dropping it before its end closes the connection.
pub(super) trait Chunks: Send + 'static {
    /// The next chunk, which may be empty; `None` at the end.
    fn next(&mut self) -> impl Future<Output = Result<Option<Vec<u8>>, HttpError>> + Send;
}

/// A streamed body.
pub(super) struct StreamedBody<C> {
    /// `None` once the body has ended, failed or been released.
    chunks: tokio::sync::Mutex<Option<C>>,
    released: ReleaseSignal,
    idle: Duration,
}

impl<C: Chunks> StreamedBody<C> {
    /// A body of `chunks`, each read of which waits up to `idle` for a byte.
    pub(super) fn new(chunks: C, idle: Duration) -> Self {
        StreamedBody {
            chunks: tokio::sync::Mutex::new(Some(chunks)),
            released: ReleaseSignal::new(),
            idle,
        }
    }
}

enum Read {
    Released,
    TimedOut,
    Done(Result<Option<Vec<u8>>, HttpError>),
}

#[async_trait::async_trait]
impl<C: Chunks> ResponseBody for StreamedBody<C> {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        let chunks = tokio::select! {
            chunks = self.chunks.lock() => chunks,
            _ = self.released.raised() => return Err(HttpError::Cancelled),
        };
        let mut chunks = DropIfReleased {
            chunks,
            released: &self.released,
        };
        let chunks = &mut *chunks.chunks;
        loop {
            let read = {
                let Some(reading) = chunks.as_mut() else {
                    return Err(HttpError::Cancelled);
                };
                tokio::select! {
                    biased;
                    _ = self.released.raised() => Read::Released,
                    read = tokio::time::timeout(self.idle, reading.next()) => match read {
                        Ok(read) => Read::Done(read),
                        Err(_) => Read::TimedOut,
                    },
                }
            };
            return match read {
                Read::Done(Ok(Some(chunk))) if chunk.is_empty() => continue,
                Read::Done(Ok(Some(chunk))) => Ok(Some(chunk)),
                Read::Done(Ok(None)) => {
                    *chunks = None;
                    Ok(None)
                }
                Read::Done(Err(error)) => {
                    *chunks = None;
                    Err(error)
                }
                Read::TimedOut => {
                    *chunks = None;
                    Err(timed_out("a read of the body", self.idle))
                }
                Read::Released => {
                    *chunks = None;
                    Err(HttpError::Cancelled)
                }
            };
        }
    }

    fn release(&self) {
        self.released.raise();
        // A read in progress holds the lock; its guard drops the chunks once the read
        // ends, however it ends, its future being dropped included.
        if let Ok(mut chunks) = self.chunks.try_lock() {
            *chunks = None;
        }
    }
}

/// Held by a read: drops the chunks when the read ends if the body was released
/// meanwhile, so a release never depends on the read being polled again.
struct DropIfReleased<'a, C> {
    chunks: tokio::sync::MutexGuard<'a, Option<C>>,
    released: &'a ReleaseSignal,
}

impl<C> Drop for DropIfReleased<'_, C> {
    fn drop(&mut self) {
        if self.released.is_raised() {
            *self.chunks = None;
        }
    }
}

pub(super) fn timed_out(what: &str, limit: Duration) -> HttpError {
    HttpError::Timeout {
        detail: format!("{what} took longer than {limit:?}"),
    }
}

/// The error and its sources, as one line.
pub(super) fn chain(error: &dyn std::error::Error) -> String {
    let mut detail = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        detail.push_str(": ");
        detail.push_str(&cause.to_string());
        source = cause.source();
    }
    detail
}
