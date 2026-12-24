//! The core's tus client (docs/design/core.md, "What lives in the core"): the types of
//! the five tus calls on [`ApiClient`](crate::api::ApiClient), and the [`Uploader`] that
//! sends a source in bounded chunks and resumes from the server's offset.

use std::fmt;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::api::{ApiClient, ClientError};
use crate::backoff::{Jitter, LONGEST_WAIT, SHORTEST_FIRST_WAIT};
use crate::http::HttpError;

/// An upload's id on the server: 32 lowercase hex characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UploadId(String);

impl UploadId {
    /// `None` unless 32 lowercase hex characters.
    pub fn parse(text: &str) -> Option<UploadId> {
        let fits = text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        fits.then(|| UploadId(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UploadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What the server's `OPTIONS` says it speaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TusOptions {
    pub resumable: String,
    pub versions: Vec<String>,
    pub extensions: Vec<String>,
}

/// The `Upload-Metadata` the core sends: `filename` and `filetype`, each base64 of its
/// UTF-8, left out when `None`; no header when both are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UploadMetadata {
    pub filename: Option<String>,
    pub filetype: Option<String>,
}

impl UploadMetadata {
    /// The header's value, or `None` when there is nothing to say.
    pub(crate) fn header(&self) -> Option<String> {
        let pairs: Vec<String> = [("filename", &self.filename), ("filetype", &self.filetype)]
            .into_iter()
            .filter_map(|(key, value)| {
                Some(format!("{key} {}", base64(value.as_ref()?.as_bytes())))
            })
            .collect();
        (!pairs.is_empty()).then(|| pairs.join(","))
    }
}

/// What the server holds of an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadState {
    pub offset: u64,
    pub length: u64,
}

/// Base64, standard alphabet, padded (RFC 4648).
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let n = group
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= group.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Where an upload's bytes come from.
#[async_trait::async_trait]
pub trait UploadSource: Send + Sync {
    /// The length the upload is made for.
    fn length(&self) -> u64;
    /// Up to `max` bytes from `offset`; fewer only at the end of the source.
    async fn read(&self, offset: u64, max: usize) -> std::io::Result<Vec<u8>>;
}

/// A file on disk; its length and modification time are read when it is opened, and a
/// read fails when either has changed since.
pub struct FileSource {
    path: PathBuf,
    length: u64,
    modified: Option<SystemTime>,
}

impl FileSource {
    pub fn open(path: impl Into<PathBuf>) -> std::io::Result<FileSource> {
        let path = path.into();
        let meta = std::fs::metadata(&path)?;
        Ok(FileSource {
            path,
            length: meta.len(),
            modified: meta.modified().ok(),
        })
    }

    /// The length and modification time noted when it was opened: what a later open of
    /// the same file is compared with to tell whether it changed.
    pub fn fingerprint(&self) -> (u64, Option<SystemTime>) {
        (self.length, self.modified)
    }

    /// The file's name, for [`UploadMetadata::filename`].
    pub fn file_name(&self) -> Option<String> {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }
}

#[async_trait::async_trait]
impl UploadSource for FileSource {
    fn length(&self) -> u64 {
        self.length
    }

    async fn read(&self, offset: u64, max: usize) -> std::io::Result<Vec<u8>> {
        let path = self.path.clone();
        let (length, modified) = (self.length, self.modified);
        tokio::task::spawn_blocking(move || {
            let mut file = std::fs::File::open(path)?;
            let meta = file.metadata()?;
            if meta.len() != length || meta.modified().ok() != modified {
                return Err(std::io::Error::other(
                    "the file changed while it was uploaded",
                ));
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut bytes = Vec::new();
            file.by_ref().take(max as u64).read_to_end(&mut bytes)?;
            // A write during the read tears the chunk: look again once it is read.
            let after = file.metadata()?;
            if after.len() != length || after.modified().ok() != modified {
                return Err(std::io::Error::other(
                    "the file changed while it was uploaded",
                ));
            }
            Ok(bytes)
        })
        .await
        .map_err(std::io::Error::other)?
    }
}

/// How an upload is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadSettings {
    /// The most bytes one PATCH carries.
    pub chunk: usize,
    /// The wait after the first failure in a row; each further one doubles it.
    pub first_wait: Duration,
    pub longest_wait: Duration,
    /// Failures in a row that end the send.
    pub tries: u32,
}

impl Default for UploadSettings {
    fn default() -> Self {
        UploadSettings {
            chunk: 4 * 1024 * 1024,
            first_wait: Duration::from_secs(1),
            longest_wait: Duration::from_secs(30),
            tries: 5,
        }
    }
}

impl UploadSettings {
    /// The settings a send runs with: a chunk and a count of tries of at least one, the
    /// first wait within 10 ms..1 h and the longest from the first to 1 h, as
    /// [`EventSettings::clamped`](crate::events::EventSettings).
    pub(crate) fn clamped(self) -> UploadSettings {
        let first_wait = self.first_wait.clamp(SHORTEST_FIRST_WAIT, LONGEST_WAIT);
        UploadSettings {
            chunk: self.chunk.max(1),
            first_wait,
            longest_wait: self.longest_wait.clamp(first_wait, LONGEST_WAIT),
            tries: self.tries.max(1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub sent: u64,
    pub length: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadError {
    /// The source could not be read, or is not the length the upload was made for.
    Source { detail: String },
    /// The server no longer has the upload (`not_found` or `upload_expired`): a new one
    /// is needed.
    Gone,
    /// `tries` failures in a row of a kind that may pass; the last one. Sending the same
    /// upload again may succeed.
    GaveUp(ClientError),
    /// A failure trying again does not change, or an unusable answer.
    Ended(ClientError),
}

impl fmt::Display for UploadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UploadError::Source { detail } => write!(f, "the source failed: {detail}"),
            UploadError::Gone => write!(f, "the server no longer has the upload"),
            UploadError::GaveUp(error) => write!(f, "gave up after repeated failures: {error}"),
            UploadError::Ended(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for UploadError {}

/// What a failed call means for the send.
pub(crate) enum Failure {
    /// May pass: wait, and try again.
    Passing,
    Gone,
    Ending,
}

pub(crate) fn classify(error: &ClientError) -> Failure {
    match error {
        ClientError::NoAnswer { .. }
        | ClientError::Http(
            HttpError::Connect { .. }
            | HttpError::Timeout { .. }
            | HttpError::ConnectionLost { .. }
            | HttpError::Cancelled,
        ) => Failure::Passing,
        ClientError::Refused { status, .. } if (500..600).contains(status) => Failure::Passing,
        ClientError::Refused {
            status: 408 | 429, ..
        } => Failure::Passing,
        ClientError::Refused {
            status: 409,
            code: hoard_api::ErrorCode::OffsetMismatch,
            ..
        } => Failure::Passing,
        ClientError::Refused {
            status: 404 | 410, ..
        } => Failure::Gone,
        _ => Failure::Ending,
    }
}

/// The count of failures in a row, and the wait they earn.
struct Retries {
    settings: UploadSettings,
    jitter: Jitter,
    failures: u32,
    wait: Duration,
}

impl Retries {
    fn new(settings: UploadSettings) -> Retries {
        Retries {
            settings,
            jitter: Jitter::new(),
            failures: 0,
            wait: settings.first_wait,
        }
    }

    fn reset(&mut self) {
        self.failures = 0;
        self.wait = self.settings.first_wait;
    }

    /// Counts the failure and waits for the next try, or says why the send ends.
    async fn fail(&mut self, error: ClientError) -> Result<(), UploadError> {
        match classify(&error) {
            Failure::Gone => Err(UploadError::Gone),
            Failure::Ending => Err(UploadError::Ended(error)),
            Failure::Passing => {
                self.failures += 1;
                if self.failures >= self.settings.tries {
                    return Err(UploadError::GaveUp(error));
                }
                #[allow(
                    clippy::disallowed_methods,
                    reason = "an upload's backoff before it retries"
                )]
                tokio::time::sleep(self.jitter.apply(self.wait)).await;
                self.wait = (self.wait * 2).min(self.settings.longest_wait);
                Ok(())
            }
        }
    }
}

fn source_error(detail: impl Into<String>) -> UploadError {
    UploadError::Source {
        detail: detail.into(),
    }
}

/// Sends sources to the server in bounded chunks and resumes what was interrupted
/// (docs/design/core.md, "What lives in the core"). Dropping a future stops it at once;
/// nothing is cleaned up on the server.
pub struct Uploader {
    client: ApiClient,
    settings: UploadSettings,
}

impl Uploader {
    pub fn new(client: ApiClient) -> Uploader {
        Uploader::with_settings(client, UploadSettings::default())
    }

    pub fn with_settings(client: ApiClient, settings: UploadSettings) -> Uploader {
        Uploader {
            client,
            settings: settings.clamped(),
        }
    }

    /// Makes the upload for `source.length()` bytes. A try that may pass is retried as
    /// in [`Uploader::send`]; an upload a lost answer leaves behind expires on the server.
    pub async fn create(
        &self,
        source: &dyn UploadSource,
        metadata: &UploadMetadata,
    ) -> Result<UploadId, UploadError> {
        let mut retries = Retries::new(self.settings);
        loop {
            match self.client.create_upload(source.length(), metadata).await {
                Ok(id) => return Ok(id),
                Err(error) => match retries.fail(error.clone()).await {
                    Err(UploadError::Gone) => return Err(UploadError::Ended(error)),
                    other => other?,
                },
            }
        }
    }

    /// Sends what the server does not have yet, until its offset is the length. Starts by
    /// asking the server's offset, so it both starts and resumes.
    pub async fn send(
        &self,
        id: &UploadId,
        source: &dyn UploadSource,
        progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<(), UploadError> {
        let length = source.length();
        let mut retries = Retries::new(self.settings);
        // The server's offset at the last reset of the count, and its offset now when known.
        let mut high: Option<u64> = None;
        let mut offset: Option<u64> = None;
        // The largest offset reported as progress.
        let mut reported: Option<u64> = None;
        loop {
            let current = match offset {
                Some(current) => current,
                None => match self.client.upload_state(id).await {
                    Ok(state) => {
                        if state.length != length {
                            return Err(source_error(format!(
                                "the upload was made for {} bytes, the source has {length}",
                                state.length
                            )));
                        }
                        if state.offset > state.length {
                            return Err(UploadError::Ended(ClientError::Protocol {
                                detail: format!(
                                    "the offset {} is past the length {}",
                                    state.offset, state.length
                                ),
                            }));
                        }
                        if reported.is_none_or(|reported| state.offset > reported) {
                            reported = Some(state.offset);
                            progress(Progress {
                                sent: state.offset,
                                length,
                            });
                        }
                        // The first answer does not end the failures before it; a later
                        // one that shows bytes arrived does.
                        match high {
                            None => high = Some(state.offset),
                            Some(old) if state.offset > old => {
                                high = Some(state.offset);
                                retries.reset();
                            }
                            Some(_) => {}
                        }
                        offset = Some(state.offset);
                        continue;
                    }
                    Err(error) => {
                        retries.fail(error).await?;
                        continue;
                    }
                },
            };
            if current >= length {
                return Ok(());
            }
            let want = (length - current).min(self.settings.chunk as u64) as usize;
            let bytes = source
                .read(current, want)
                .await
                .map_err(|error| source_error(error.to_string()))?;
            if bytes.len() != want {
                return Err(source_error(format!(
                    "{} bytes at {current}, where {want} were expected",
                    bytes.len()
                )));
            }
            match self.client.upload_bytes(id, current, bytes).await {
                Ok(new) => {
                    if new <= current || new > length {
                        return Err(UploadError::Ended(ClientError::Protocol {
                            detail: format!("the offset went from {current} to {new}"),
                        }));
                    }
                    if high.is_none_or(|high| new > high) {
                        high = Some(new);
                        retries.reset();
                    }
                    offset = Some(new);
                    reported = Some(new);
                    progress(Progress { sent: new, length });
                }
                Err(error) => {
                    retries.fail(error).await?;
                    offset = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
