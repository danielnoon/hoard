//! What the paired-libraries view-model gives a platform: records and errors of its
//! own, converted from `hoard-api` types (docs/design/core.md, "What lives in the core").

use std::fmt;

use hoard_api::{CodeKind as ApiCodeKind, ErrorCode, Role};

use crate::api::ClientError;
use crate::http::HttpError;
use crate::pairing::{Look, Unpaired};
use crate::runtime::TaskFailed;

/// One library this device knows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LibraryEntry {
    /// What names it in every command: the library's ID, its address for one kept from
    /// before libraries had IDs, or `"bundled"`.
    pub id: String,
    pub name: String,
    /// The address in use, or the last that was; before any was, the one it was paired
    /// over, or after a start the first of `addresses`.
    pub address: String,
    /// Every address kept for it, in the order the library gave them; none for the
    /// bundled one.
    pub addresses: Vec<String>,
    /// The user's name there.
    pub user_name: String,
    /// This device's name there.
    pub device_name: String,
    /// The desktop's own library, reached over the local socket; it needs no pairing.
    pub bundled: bool,
    /// The user's role there, as last read; `None` for a library kept before roles were.
    pub role: Option<LibraryRole>,
    /// A paired library whose token this device no longer holds: pair again.
    pub needs_pairing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LibrariesState {
    pub libraries: Vec<LibraryEntry>,
    /// The `id` of the active library.
    pub active: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LibraryRole {
    Viewer,
    Editor,
    Admin,
    /// A role this build does not know.
    Other,
}

impl LibraryRole {
    /// The name the libraries file keeps.
    pub(super) fn stored(self) -> &'static str {
        match self {
            LibraryRole::Viewer => "viewer",
            LibraryRole::Editor => "editor",
            LibraryRole::Admin => "admin",
            LibraryRole::Other => "other",
        }
    }

    /// The role a kept name stands for; a name this build does not know is `Other`.
    pub(super) fn from_stored(name: &str) -> LibraryRole {
        match name {
            "viewer" => LibraryRole::Viewer,
            "editor" => LibraryRole::Editor,
            "admin" => LibraryRole::Admin,
            _ => LibraryRole::Other,
        }
    }
}

impl From<Role> for LibraryRole {
    fn from(role: Role) -> Self {
        match role {
            Role::Viewer => LibraryRole::Viewer,
            Role::Editor => LibraryRole::Editor,
            Role::Admin => LibraryRole::Admin,
            Role::Unknown => LibraryRole::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CodeKind {
    Invite,
    Device,
    /// A kind this build does not know.
    Other,
}

impl From<ApiCodeKind> for CodeKind {
    fn from(kind: ApiCodeKind) -> Self {
        match kind {
            ApiCodeKind::Invite => CodeKind::Invite,
            ApiCodeKind::Device => CodeKind::Device,
            ApiCodeKind::Unknown => CodeKind::Other,
        }
    }
}

/// What a pairing link carries, read without using it up.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CodeLook {
    pub library_name: String,
    pub library_id: String,
    /// The address that answered.
    pub address: String,
    /// The `id` of the listed library that pairing would replace: the first of them.
    pub replaces: Option<String>,
    pub user_name: String,
    pub role: LibraryRole,
    pub kind: CodeKind,
    /// Milliseconds since the Unix epoch, UTC.
    pub expires_at: i64,
}

impl CodeLook {
    pub(super) fn new(look: Look, replaces: Option<String>) -> CodeLook {
        let code = look.code;
        CodeLook {
            library_name: code.library_name,
            library_id: look.server.library_id,
            address: look.address,
            replaces,
            user_name: code.user_name,
            role: code.role.into(),
            kind: code.kind.into(),
            expires_at: code.expires_at,
        }
    }
}

/// Why looking at a link or pairing from it failed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum PairingError {
    Used,
    Expired,
    NotAHoardCode,
    /// No address of the library answered, or one that was held back might have.
    NoAnswer {
        detail: String,
        /// The addresses that were asked, in the link's order.
        asked: Vec<String>,
        /// The addresses the platform's gate held back, in the link's order.
        held_back: Vec<String>,
    },
    /// The server speaks a newer API than this app.
    UpdateApp,
    /// The server speaks an older API than this app.
    UpdateServer,
    NameTaken,
    InvalidDeviceName,
    /// The library's answer was one the core could not read.
    Unreadable {
        detail: String,
    },
    /// This device could not keep the pairing: its secret store failed, or the libraries
    /// file could not be saved.
    Storage {
        detail: String,
    },
    /// An internal error, and any other refusal.
    Failed {
        detail: String,
    },
}

impl fmt::Display for PairingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PairingError::Used => write!(f, "the code was used already"),
            PairingError::Expired => write!(f, "the code has expired"),
            PairingError::NotAHoardCode => write!(f, "not a Hoard code"),
            PairingError::NoAnswer { detail, .. } => write!(f, "no answer: {detail}"),
            PairingError::UpdateApp => write!(f, "the app is older than the server"),
            PairingError::UpdateServer => write!(f, "the server is older than the app"),
            PairingError::NameTaken => write!(f, "the name is taken"),
            PairingError::InvalidDeviceName => write!(f, "not a valid device name"),
            PairingError::Unreadable { detail } => {
                write!(f, "the library's answer could not be read: {detail}")
            }
            PairingError::Storage { detail } => {
                write!(f, "this device could not keep the pairing: {detail}")
            }
            PairingError::Failed { detail } => write!(f, "pairing failed: {detail}"),
        }
    }
}

impl std::error::Error for PairingError {}

impl From<ClientError> for PairingError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::NotAPairingLink => PairingError::NotAHoardCode,
            ClientError::Refused { status: 404, .. } => PairingError::NotAHoardCode,
            ClientError::Refused {
                code: ErrorCode::CodeUsed,
                ..
            } => PairingError::Used,
            ClientError::Refused {
                code: ErrorCode::CodeExpired,
                ..
            } => PairingError::Expired,
            ClientError::Refused {
                code: ErrorCode::NameTaken,
                ..
            } => PairingError::NameTaken,
            ClientError::Refused {
                code: ErrorCode::InvalidRequest,
                ..
            } => PairingError::InvalidDeviceName,
            ClientError::Http(
                error @ (HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. }),
            ) => PairingError::NoAnswer {
                detail: error.to_string(),
                asked: Vec::new(),
                held_back: Vec::new(),
            },
            ClientError::NoAnswer {
                detail,
                asked,
                held_back,
            } => PairingError::NoAnswer {
                detail,
                asked,
                held_back,
            },
            ClientError::ServerTooNew { .. } => PairingError::UpdateApp,
            ClientError::ServerTooOld { .. } | ClientError::OlderLink => PairingError::UpdateServer,
            error @ ClientError::Protocol { .. } => PairingError::Unreadable {
                detail: error.to_string(),
            },
            error @ ClientError::SecretStore(_) => PairingError::Storage {
                detail: error.to_string(),
            },
            other => PairingError::Failed {
                detail: other.to_string(),
            },
        }
    }
}

impl From<Unpaired> for PairingError {
    fn from(unpaired: Unpaired) -> Self {
        match PairingError::from(unpaired.error) {
            PairingError::NoAnswer { detail, .. } => PairingError::NoAnswer {
                detail,
                asked: unpaired.asked,
                held_back: unpaired.held_back,
            },
            other => other,
        }
    }
}

impl From<TaskFailed> for PairingError {
    fn from(failed: TaskFailed) -> Self {
        PairingError::Failed {
            detail: failed.to_string(),
        }
    }
}

/// Why a command on a listed library failed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum LibraryError {
    NotFound,
    /// The bundled library is not paired, so there is nothing to forget.
    CannotForget,
    /// The library refused the name given to this device.
    NameRefused,
    NoAnswer {
        detail: String,
    },
    Failed {
        detail: String,
    },
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibraryError::NotFound => write!(f, "no such library"),
            LibraryError::CannotForget => write!(f, "the bundled library cannot be forgotten"),
            LibraryError::NameRefused => write!(f, "the library refused the name"),
            LibraryError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            LibraryError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for LibraryError {}

impl From<ClientError> for LibraryError {
    fn from(error: ClientError) -> Self {
        match error {
            error @ (ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            )) => LibraryError::NoAnswer {
                detail: error.to_string(),
            },
            other => LibraryError::Failed {
                detail: other.to_string(),
            },
        }
    }
}

impl From<TaskFailed> for LibraryError {
    fn from(failed: TaskFailed) -> Self {
        LibraryError::Failed {
            detail: failed.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::secrets::SecretStoreError;

    use super::*;

    #[test]
    fn an_unreadable_answer_and_a_failing_store_are_told_apart_from_the_rest() {
        let unreadable = PairingError::from(ClientError::Protocol {
            detail: "not json".into(),
        });
        assert!(matches!(unreadable, PairingError::Unreadable { .. }));
        let storage = PairingError::from(ClientError::SecretStore(SecretStoreError::Failed {
            detail: "locked".into(),
        }));
        assert!(matches!(storage, PairingError::Storage { .. }));
        let internal = PairingError::from(ClientError::Internal {
            detail: "panic".into(),
        });
        assert!(matches!(internal, PairingError::Failed { .. }));
        assert_eq!(
            unreadable.to_string(),
            "the library's answer could not be read: unusable response: not json"
        );
        assert!(
            storage
                .to_string()
                .starts_with("this device could not keep the pairing: ")
        );
    }
}
