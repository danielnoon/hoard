//! What the sharing view-model gives a platform (docs/design/core.md, "What lives in the
//! core").

use std::fmt;

use crate::runtime::TaskFailed;

/// Whether the bundled library is open to other devices, and the code that adds one.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SharingState {
    /// Whether the network listener is open.
    pub on: bool,
    /// A change of the switch is under way.
    pub changing: bool,
    /// Where the listener can be reached, as the server reports them.
    pub addresses: Vec<String>,
    /// Why the last change of the switch failed; cleared by the next success, and when
    /// the last listener leaves.
    pub failure: Option<SharingFailure>,
    pub code: CodeView,
}

impl SharingState {
    pub(super) fn off() -> SharingState {
        SharingState {
            on: false,
            changing: false,
            addresses: Vec::new(),
            failure: None,
            code: CodeView::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SharingFailure {
    /// Another program has the listener's port.
    PortInUse,
    Failed {
        detail: String,
    },
}

/// The add-a-device code the view-model keeps ready while sharing is on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CodeView {
    /// None is wanted, or nobody is watching.
    None,
    /// One is being made.
    Making,
    Ready {
        /// What a QR code holds and a person opens.
        link: String,
        /// Milliseconds since the Unix epoch, UTC.
        expires_at: i64,
    },
    /// One could not be made; `new_code` tries again.
    Failed { detail: String },
}

/// Why a command on the sharing view-model failed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum SharingError {
    /// There is no bundled library: only the desktop's own server is shared from here.
    NotBundled,
    Failed {
        detail: String,
    },
}

impl fmt::Display for SharingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SharingError::NotBundled => write!(f, "there is no bundled library to share"),
            SharingError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for SharingError {}

impl From<TaskFailed> for SharingError {
    fn from(failed: TaskFailed) -> Self {
        SharingError::Failed {
            detail: failed.to_string(),
        }
    }
}
