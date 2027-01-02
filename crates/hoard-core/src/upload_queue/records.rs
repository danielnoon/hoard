//! What the upload list gives a platform: records and errors of its own, converted from
//! the core's and `hoard-api`'s types (docs/design/core.md, "Bindings").

use std::fmt;

use hoard_api::{CommitOutcome, Committed, ErrorCode, ItemId, TagChoice, TagId};

use crate::api::ClientError;
use crate::http::HttpError;
use crate::uploads::{Failure, UploadError, classify};

/// What is chosen for the files of one `add`.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct AddOptions {
    /// The regular collection shown, and those chosen in Add With Options.
    pub collections: Vec<i64>,
    pub tags: Vec<TagToAdd>,
    /// The client's IANA zone (GLib's identifier on GNOME), sent with each commit.
    pub time_zone: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TagToAdd {
    Existing {
        id: i64,
    },
    /// A name no tag has makes a tag; a name one has is that tag.
    New {
        name: String,
    },
}

impl TagToAdd {
    pub(super) fn choice(&self) -> TagChoice {
        match self {
            TagToAdd::Existing { id } => TagChoice::Id(TagId(*id)),
            TagToAdd::New { name } => TagChoice::Name(name.clone()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum AddError {
    /// There is no active library, or no token is kept for it.
    NoLibrary,
}

impl fmt::Display for AddError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AddError::NoLibrary => write!(f, "there is no library to add to"),
        }
    }
}

impl std::error::Error for AddError {}

/// The upload list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UploadListState {
    pub rows: Vec<UploadRow>,
    pub batch: BatchProgress,
    /// Anything waiting, uploading or being processed; the app asks before a quit.
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UploadRow {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub state: UploadRowState,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum UploadRowState {
    Waiting,
    Uploading {
        sent: u64,
    },
    /// Sent, and being committed or waiting for its item to be ready.
    Processing {
        /// How far the item's video or sound has been converted, from the server's
        /// `converting` events; `None` until one names it.
        conversion: Option<Conversion>,
    },
    Added {
        /// `None`: an item purged before it was ready.
        item: Option<String>,
    },
    AlreadyHeld {
        /// `None`: an item the user cannot see.
        item: Option<String>,
    },
    Failed {
        reason: UploadFailure,
        can_retry: bool,
    },
}

/// How far a processing item's video or sound has been converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Conversion {
    /// Milliseconds converted.
    pub done_ms: u64,
    /// The item's whole length in milliseconds.
    pub total_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum UploadFailure {
    /// The file cannot be read.
    Unreadable,
    /// No answer from the server, after trying again.
    NoAnswer,
    /// The library no longer has the upload.
    Interrupted,
    TooLarge,
    NotAllowed,
    DeviceRevoked,
    /// The library refused the file after its commit: it is not media Hoard takes.
    NotMedia,
    /// The library refused the file after its commit: it could not read or convert it.
    NotConvertible,
    Refused {
        status: u16,
        detail: String,
    },
    Failed {
        detail: String,
    },
}

/// How far the batch has come.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct BatchProgress {
    /// Rows of the batch, cancelled ones not counted.
    pub files: u32,
    /// Added, already held or failed.
    pub finished: u32,
    pub failed: u32,
    /// Their sizes.
    pub bytes: u64,
    /// A processing, finished or failed row counts its size.
    pub sent: u64,
    /// Every byte of the batch is sent and some row of it is still `Processing`.
    pub finishing: bool,
    pub seconds_left: Option<u64>,
    /// Files a folder's walk passed over in this batch, as not pictures, video or sound.
    pub passed_over: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct BatchSummary {
    pub added: u32,
    pub already_held: u32,
    pub failed: u32,
    pub cancelled: u32,
    /// Files a folder's walk passed over in the batch, as not pictures, video or sound:
    /// why a batch may have added nothing.
    pub passed_over: u32,
}

/// What one path given to Add With Options holds, counted by the upload list's own walk.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Measured {
    pub path: String,
    /// The files the path is, or the folder holds (an unreadable path counts as one).
    pub files: u64,
    pub bytes: u64,
    /// The path is a folder (a symlink to one included).
    pub folder: bool,
}

/// A regular collection, for choosing where files go.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CollectionNode {
    pub id: i64,
    pub name: String,
    pub parent: Option<i64>,
    /// The names of the collections above it, from the top.
    pub path: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum CollectionTreeError {
    NoLibrary,
    NoAnswer { detail: String },
    Failed { detail: String },
}

impl fmt::Display for CollectionTreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CollectionTreeError::NoLibrary => write!(f, "there is no library"),
            CollectionTreeError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            CollectionTreeError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for CollectionTreeError {}

impl From<ClientError> for CollectionTreeError {
    fn from(error: ClientError) -> Self {
        match error {
            error @ (ClientError::NoAnswer { .. } | ClientError::Http(_)) => {
                CollectionTreeError::NoAnswer {
                    detail: error.to_string(),
                }
            }
            other => CollectionTreeError::Failed {
                detail: other.to_string(),
            },
        }
    }
}

/// Why a send ended, and whether trying again may help.
pub(super) fn failure_of_upload(error: &UploadError) -> (UploadFailure, bool) {
    match error {
        UploadError::Source { .. } => (UploadFailure::Unreadable, true),
        UploadError::GaveUp(_) => (UploadFailure::NoAnswer, true),
        UploadError::Gone => (UploadFailure::Interrupted, true),
        UploadError::Ended(error) => failure_of_client(error),
    }
}

/// Why a call ended, and whether trying again may help. A commit's failure: a lost answer
/// is [`UploadFailure::NoAnswer`].
pub(super) fn failure_of_client(error: &ClientError) -> (UploadFailure, bool) {
    match error {
        ClientError::NoAnswer { .. } => (UploadFailure::NoAnswer, true),
        ClientError::Http(_) if matches!(classify(error), Failure::Passing) => {
            (UploadFailure::NoAnswer, true)
        }
        // The server or a proxy asked for a later try: nothing was made.
        ClientError::Refused {
            status: 408 | 429, ..
        } => (UploadFailure::NoAnswer, true),
        ClientError::Refused { status: 413, .. } => (UploadFailure::TooLarge, false),
        ClientError::Refused { status: 403, .. } => (UploadFailure::NotAllowed, false),
        ClientError::Refused { status: 401, .. } => (UploadFailure::DeviceRevoked, true),
        ClientError::Refused {
            status, message, ..
        } => (
            UploadFailure::Refused {
                status: *status,
                detail: if message.is_empty() {
                    error.to_string()
                } else {
                    message.clone()
                },
            },
            false,
        ),
        other => (
            UploadFailure::Failed {
                detail: other.to_string(),
            },
            true,
        ),
    }
}

/// Whether a commit that failed with `error` may have reached the server: its answer
/// was lost, or a 5xx (the server may have failed after the claim, and a proxy's 502
/// or 504 may follow a commit that was made).
pub(super) fn commit_may_have_arrived(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Http(
            HttpError::Cancelled | HttpError::ConnectionLost { .. } | HttpError::Timeout { .. }
        )
    ) || matches!(error, ClientError::Refused { status, .. } if (500..600).contains(status))
}

/// Why a commit ended, and whether trying again may help. What may have arrived is
/// `NoAnswer`.
pub(super) fn failure_of_commit(error: &ClientError) -> (UploadFailure, bool) {
    if commit_may_have_arrived(error) {
        (UploadFailure::NoAnswer, true)
    } else {
        failure_of_client(error)
    }
}

/// When a committed row settles, and in what state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Settle {
    Now(UploadRowState),
    /// Once `item` is ready.
    WhenReady {
        item: ItemId,
        then: UploadRowState,
    },
}

/// The state a commit's answer leaves a row in, once the item it names is ready. After a
/// commit whose answer was lost, the item `existing` holds is the one that commit made.
pub(super) fn state_of_commit(committed: &Committed, after_lost_commit: bool) -> Settle {
    let Some(item) = committed.item else {
        return Settle::Now(UploadRowState::AlreadyHeld { item: None });
    };
    let text = Some(item.to_string());
    let then = match committed.outcome {
        CommitOutcome::Hidden => return Settle::Now(UploadRowState::AlreadyHeld { item: None }),
        CommitOutcome::Added | CommitOutcome::Unknown => UploadRowState::Added { item: text },
        CommitOutcome::Existing if after_lost_commit => UploadRowState::Added { item: text },
        CommitOutcome::Existing | CommitOutcome::Restored => {
            UploadRowState::AlreadyHeld { item: text }
        }
    };
    Settle::WhenReady { item, then }
}

/// Whether a commit's refusal says the upload is gone from the server: not found, or
/// expired.
pub(super) fn upload_is_gone(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Refused {
            status: 404,
            code: ErrorCode::NotFound | ErrorCode::Unknown,
            ..
        } | ClientError::Refused {
            status: 410,
            code: ErrorCode::UploadExpired,
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(status: u16) -> ClientError {
        ClientError::Refused {
            status,
            code: ErrorCode::Unknown,
            message: "no".into(),
            mistakes: Vec::new(),
            collection: None,
            tag: None,
        }
    }

    #[test]
    fn every_upload_error_has_a_failure_and_a_retry() {
        let lost = || ClientError::Http(HttpError::ConnectionLost { detail: "x".into() });
        let cases = [
            (
                UploadError::Source {
                    detail: "gone".into(),
                },
                UploadFailure::Unreadable,
                true,
            ),
            (UploadError::GaveUp(lost()), UploadFailure::NoAnswer, true),
            (UploadError::Gone, UploadFailure::Interrupted, true),
            (
                UploadError::Ended(refused(413)),
                UploadFailure::TooLarge,
                false,
            ),
            (
                UploadError::Ended(refused(403)),
                UploadFailure::NotAllowed,
                false,
            ),
            (
                UploadError::Ended(refused(401)),
                UploadFailure::DeviceRevoked,
                true,
            ),
            (
                UploadError::Ended(refused(400)),
                UploadFailure::Refused {
                    status: 400,
                    detail: "no".into(),
                },
                false,
            ),
            // A refusal cannot be retried, a 5xx included: the uploader tries one again
            // itself and gives up as `GaveUp`.
            (
                UploadError::Ended(refused(500)),
                UploadFailure::Refused {
                    status: 500,
                    detail: "no".into(),
                },
                false,
            ),
            (
                UploadError::Ended(ClientError::Protocol {
                    detail: "odd".into(),
                }),
                UploadFailure::Failed {
                    detail: ClientError::Protocol {
                        detail: "odd".into(),
                    }
                    .to_string(),
                },
                true,
            ),
        ];
        for (error, failure, retry) in cases {
            assert_eq!(failure_of_upload(&error), (failure, retry), "{error:?}");
        }
    }

    #[test]
    fn a_commits_failures_may_be_tried_again_when_they_may_pass() {
        let lost = ClientError::Http(HttpError::Timeout { detail: "x".into() });
        assert_eq!(failure_of_client(&lost), (UploadFailure::NoAnswer, true));
        assert!(commit_may_have_arrived(&lost));
        let refused_to_connect = ClientError::Http(HttpError::Connect { detail: "x".into() });
        assert!(!commit_may_have_arrived(&refused_to_connect));
        // A 5xx may have followed a commit that was made.
        assert_eq!(
            failure_of_commit(&refused(503)),
            (UploadFailure::NoAnswer, true)
        );
        assert!(commit_may_have_arrived(&refused(502)));
        assert!(!commit_may_have_arrived(&refused(409)));
        assert_eq!(failure_of_commit(&lost), (UploadFailure::NoAnswer, true));
        assert_eq!(
            failure_of_commit(&refused(403)),
            (UploadFailure::NotAllowed, false)
        );
        // The library may be at another address, or this network another machine's.
        assert_eq!(
            failure_of_client(&refused(401)),
            (UploadFailure::DeviceRevoked, true)
        );
        assert_eq!(
            failure_of_client(&refused(409)),
            (
                UploadFailure::Refused {
                    status: 409,
                    detail: "no".into()
                },
                false
            )
        );
    }

    #[test]
    fn a_commit_told_to_wait_may_be_tried_again_and_did_not_arrive() {
        for status in [408, 429] {
            let error = refused(status);
            assert!(!commit_may_have_arrived(&error), "{status}");
            assert_eq!(
                failure_of_commit(&error),
                (UploadFailure::NoAnswer, true),
                "{status}"
            );
        }
    }

    #[test]
    fn a_commits_upload_is_gone_when_not_found_or_expired() {
        let with = |status, code| ClientError::Refused {
            status,
            code,
            message: String::new(),
            mistakes: Vec::new(),
            collection: None,
            tag: None,
        };
        assert!(upload_is_gone(&with(404, ErrorCode::NotFound)));
        assert!(upload_is_gone(&with(404, ErrorCode::Unknown)));
        assert!(upload_is_gone(&with(410, ErrorCode::UploadExpired)));
        assert!(!upload_is_gone(&with(410, ErrorCode::Unknown)));
        assert!(!upload_is_gone(&with(409, ErrorCode::OffsetMismatch)));
    }

    #[test]
    fn every_commit_outcome_is_a_row_state_once_its_item_is_ready() {
        let item = ItemId::new_v7(1, [0; 10]);
        let text = item.to_string();
        let committed = |outcome, item| Committed {
            outcome,
            item,
            pages: vec![],
        };
        let when_ready = |then| Settle::WhenReady { item, then };
        let cases = [
            (
                committed(CommitOutcome::Added, Some(item)),
                false,
                when_ready(UploadRowState::Added {
                    item: Some(text.clone()),
                }),
            ),
            (
                committed(CommitOutcome::Existing, Some(item)),
                false,
                when_ready(UploadRowState::AlreadyHeld {
                    item: Some(text.clone()),
                }),
            ),
            (
                committed(CommitOutcome::Existing, Some(item)),
                true,
                when_ready(UploadRowState::Added {
                    item: Some(text.clone()),
                }),
            ),
            (
                committed(CommitOutcome::Restored, Some(item)),
                false,
                when_ready(UploadRowState::AlreadyHeld {
                    item: Some(text.clone()),
                }),
            ),
            (
                committed(CommitOutcome::Hidden, None),
                false,
                Settle::Now(UploadRowState::AlreadyHeld { item: None }),
            ),
            (
                committed(CommitOutcome::Hidden, Some(item)),
                false,
                Settle::Now(UploadRowState::AlreadyHeld { item: None }),
            ),
            (
                committed(CommitOutcome::Unknown, Some(item)),
                false,
                when_ready(UploadRowState::Added {
                    item: Some(text.clone()),
                }),
            ),
            (
                committed(CommitOutcome::Unknown, None),
                false,
                Settle::Now(UploadRowState::AlreadyHeld { item: None }),
            ),
        ];
        for (answer, lost, settle) in cases {
            assert_eq!(state_of_commit(&answer, lost), settle, "{answer:?}");
        }
    }
}
