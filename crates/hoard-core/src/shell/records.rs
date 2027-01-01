//! What the shell view-model gives a platform: records and errors of its own, converted
//! from `hoard-api` types (docs/design/core.md, "What lives in the core").

use std::fmt;

use hoard_api::{Capability, CollectionKind, ErrorCode};
use serde::{Deserialize, Serialize};

use crate::api::ClientError;
use crate::events::{Connection, refused_otherwise};
use crate::http::HttpError;
use crate::libraries::LibraryRole;
use crate::runtime::TaskFailed;

/// What the shell shows of the active library.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShellState {
    /// The active library's `id`, as `LibrariesState` names it; none without a library.
    pub library: Option<String>,
    /// The server's library name; the entry's name until it is read.
    pub name: String,
    pub user_name: String,
    /// The server's version; `None` until read.
    pub server_version: Option<String>,
    /// `None` until read.
    pub role: Option<LibraryRole>,
    /// All false until the user is read.
    pub abilities: Abilities,
    /// The user may see sensitive items, on the devices they turn them on for; false until
    /// the user is read.
    pub sensitive_granted: bool,
    /// This device's switch for them is on; false until the user is read.
    pub shows_sensitive: bool,
    /// The Inbox's item count; `None` until read.
    pub inbox_count: Option<u64>,
    /// The top-level collections in their manual order; `None` until read.
    pub collections: Option<Vec<ShellCollection>>,
    pub connection: ShellConnection,
    /// Whether the Trash is being emptied, whichever device asked for it.
    pub emptying: TrashEmptying,
}

impl ShellState {
    /// A library whose data is not read yet; with none, all empty.
    pub(super) fn unread(library: Option<(String, String, String)>) -> ShellState {
        let (library, name, user_name, connection) = match library {
            Some((id, name, user_name)) => (Some(id), name, user_name, ShellConnection::Connecting),
            None => (
                None,
                String::new(),
                String::new(),
                ShellConnection::NoLibrary,
            ),
        };
        ShellState {
            library,
            name,
            user_name,
            server_version: None,
            role: None,
            abilities: Abilities::none(),
            sensitive_granted: false,
            shows_sensitive: false,
            inbox_count: None,
            collections: None,
            connection,
            emptying: TrashEmptying::No,
        }
    }
}

/// Whether the Trash is being emptied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TrashEmptying {
    No,
    /// `total` is `None` until the library has counted. Both count only what every user
    /// may know of, so they can be fewer than the Trash's grid holds.
    Running {
        done: u64,
        total: Option<u64>,
    },
    /// The last emptying gave up before it was done.
    Failed,
}

/// What the user's role lets the app offer, as the server's capabilities say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Abilities {
    /// Add items: `edit_items`.
    pub add: bool,
    /// Make collections: `create_tags_and_collections`.
    pub make_collection: bool,
    /// See the Trash and triage: `triage`.
    pub see_trash: bool,
    /// Administer the library: `administer`.
    pub administer: bool,
    /// Change an item's tags and fields: `edit_items`.
    pub edit: bool,
    /// Make tags, by typing a name no tag has: `create_tags_and_collections`.
    pub make_tags: bool,
    /// Mark items triaged, move them to the Trash and restore them: `triage`.
    pub triage: bool,
    /// Delete a trashed item for good and empty the Trash: `empty_trash`.
    pub delete_for_good: bool,
    /// Change, move, merge and delete tags: `manage_tags`.
    pub manage_tags: bool,
    /// Rename, move, reorder and delete collections: `arrange_collections`.
    pub arrange_collections: bool,
}

impl Abilities {
    pub(super) fn none() -> Abilities {
        Abilities {
            add: false,
            make_collection: false,
            see_trash: false,
            administer: false,
            edit: false,
            make_tags: false,
            triage: false,
            delete_for_good: false,
            manage_tags: false,
            arrange_collections: false,
        }
    }

    pub(super) fn of(capabilities: &[Capability]) -> Abilities {
        let has = |capability| capabilities.contains(&capability);
        Abilities {
            add: has(Capability::EditItems),
            make_collection: has(Capability::CreateTagsAndCollections),
            see_trash: has(Capability::Triage),
            administer: has(Capability::Administer),
            edit: has(Capability::EditItems),
            make_tags: has(Capability::CreateTagsAndCollections),
            triage: has(Capability::Triage),
            delete_for_good: has(Capability::EmptyTrash),
            manage_tags: has(Capability::ManageTags),
            arrange_collections: has(Capability::ArrangeCollections),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShellCollection {
    pub id: i64,
    pub name: String,
    pub kind: ShellCollectionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ShellCollectionKind {
    Regular,
    Smart,
    /// A kind this build does not know.
    Other,
}

impl From<CollectionKind> for ShellCollectionKind {
    fn from(kind: CollectionKind) -> Self {
        match kind {
            CollectionKind::Regular => ShellCollectionKind::Regular,
            CollectionKind::Smart => ShellCollectionKind::Smart,
            CollectionKind::Unknown => ShellCollectionKind::Other,
        }
    }
}

/// The state of the connection to the active library.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ShellConnection {
    NoLibrary,
    /// The first attempt is under way, or the library answers and its event stream is not
    /// open again yet.
    Connecting,
    Connected,
    /// Lost or not opened; another attempt comes after the wait.
    Retrying {
        next_attempt_in_ms: u64,
        /// The addresses the platform's gate held back when the library's were last asked,
        /// in the library's order.
        held_back: Vec<String>,
    },
    /// The server refused the connection. For a device it no longer knows no further attempt
    /// is made, but for a paired library when the network changes. After any other refusal
    /// the core goes on trying, and this becomes `Connected` once the server takes the
    /// stream.
    Ended {
        reason: ConnectionEnd,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectionEnd {
    /// The server no longer knows this device (a 401).
    DeviceRevoked,
    /// Any other refusal with a 4xx, a 408 and a 429 apart, which are `Retrying`. Another
    /// attempt is made after a wait.
    Refused { status: u16, detail: String },
}

impl From<Connection> for ShellConnection {
    fn from(connection: Connection) -> Self {
        match connection {
            Connection::Connecting => ShellConnection::Connecting,
            Connection::Connected => ShellConnection::Connected,
            Connection::Retrying { error, .. } if refused_otherwise(&error) => {
                ShellConnection::Ended {
                    reason: end_of(error),
                }
            }
            Connection::Retrying {
                error,
                next_attempt_in,
            } => ShellConnection::Retrying {
                next_attempt_in_ms: next_attempt_in.as_millis() as u64,
                held_back: match error {
                    ClientError::NoAnswer { held_back, .. } => held_back,
                    _ => Vec::new(),
                },
            },
            Connection::Unpaired { .. } => ShellConnection::Ended {
                reason: ConnectionEnd::DeviceRevoked,
            },
            Connection::Ended { error } => ShellConnection::Ended {
                reason: end_of(error),
            },
        }
    }
}

/// The reason to show for a stream refused with `error`.
fn end_of(error: ClientError) -> ConnectionEnd {
    match error {
        ClientError::Refused { status: 401, .. } => ConnectionEnd::DeviceRevoked,
        ClientError::Refused { status, .. } => ConnectionEnd::Refused {
            status,
            detail: error.to_string(),
        },
        other => ConnectionEnd::Refused {
            status: 0,
            detail: other.to_string(),
        },
    }
}

/// A place the app can be in, for keeping where it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum Place {
    All,
    Inbox,
    Trash,
    /// The top level of the collections.
    Collections,
    /// The top level of the tags.
    Tags,
    Collection {
        id: i64,
    },
    Tag {
        id: i64,
    },
}

/// The place and scroll position last shown in a library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct LastShown {
    pub place: Place,
    /// The first tile shown, as the app counts its grid.
    pub position: u64,
}

/// Why a collection was not made.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum MakeCollectionError {
    NoLibrary,
    /// The name is refused as the server would refuse it; nothing was sent.
    InvalidName {
        problem: NameProblem,
    },
    /// A collection in the same parent has the name, ignoring case.
    NameTaken,
    /// The parent is no collection, or no longer.
    ParentGone,
    NotAllowed,
    NoAnswer {
        detail: String,
    },
    Failed {
        detail: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NameProblem {
    Empty,
    TooLong,
    ControlCharacter,
    Slash,
}

impl fmt::Display for MakeCollectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MakeCollectionError::NoLibrary => write!(f, "there is no library"),
            MakeCollectionError::InvalidName { problem } => {
                write!(f, "not a valid name: {problem:?}")
            }
            MakeCollectionError::NameTaken => write!(f, "the name is taken"),
            MakeCollectionError::ParentGone => write!(f, "the parent is gone"),
            MakeCollectionError::NotAllowed => write!(f, "not allowed"),
            MakeCollectionError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            MakeCollectionError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for MakeCollectionError {}

impl From<ClientError> for MakeCollectionError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Refused {
                code: ErrorCode::NameTaken,
                ..
            } => MakeCollectionError::NameTaken,
            // The name was checked before it was sent, but for its length, so this is
            // taken for the parent. `make_collection` tells apart a name over 128
            // characters as sent; one that only grows past 128 in NFC (U+0958, 100
            // times) is refused for its length and lands here all the same.
            ClientError::Refused {
                code: ErrorCode::InvalidRequest,
                ..
            } => MakeCollectionError::ParentGone,
            ClientError::Refused {
                code: ErrorCode::Forbidden,
                ..
            } => MakeCollectionError::NotAllowed,
            error @ (ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            )) => MakeCollectionError::NoAnswer {
                detail: error.to_string(),
            },
            other => MakeCollectionError::Failed {
                detail: other.to_string(),
            },
        }
    }
}

impl From<TaskFailed> for MakeCollectionError {
    fn from(failed: TaskFailed) -> Self {
        MakeCollectionError::Failed {
            detail: failed.to_string(),
        }
    }
}

/// Why a command on the shell failed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum ShellError {
    NoLibrary,
    Failed { detail: String },
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShellError::NoLibrary => write!(f, "there is no library"),
            ShellError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for ShellError {}

impl From<TaskFailed> for ShellError {
    fn from(failed: TaskFailed) -> Self {
        ShellError::Failed {
            detail: failed.to_string(),
        }
    }
}

/// The longest a collection's name is, in characters in NFC, as the server keeps it.
pub(super) const MAX_NAME_CHARS: usize = 128;

/// Checks a collection's name as the server does, but for its length, and answers it as
/// it is sent: trimmed.
pub(super) fn checked_name(text: &str) -> Result<String, NameProblem> {
    let name = text.trim();
    if name.is_empty() {
        return Err(NameProblem::Empty);
    }
    if name.chars().any(char::is_control) {
        return Err(NameProblem::ControlCharacter);
    }
    if name.contains('/') {
        return Err(NameProblem::Slash);
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_trimmed_and_checked_in_the_servers_order() {
        assert_eq!(checked_name("  Hands "), Ok("Hands".to_owned()));
        assert_eq!(checked_name("   "), Err(NameProblem::Empty));
        // A name's length is the server's to refuse.
        assert_eq!(checked_name(&"x".repeat(129)), Ok("x".repeat(129)));
        assert_eq!(checked_name("a\tb"), Err(NameProblem::ControlCharacter));
        assert_eq!(checked_name("a/b"), Err(NameProblem::Slash));
    }

    #[test]
    fn capabilities_make_the_abilities() {
        assert_eq!(Abilities::of(&[Capability::View]), Abilities::none());
        assert_eq!(
            Abilities::of(&[Capability::EditItems, Capability::Administer]),
            Abilities {
                add: true,
                make_collection: false,
                see_trash: false,
                administer: true,
                edit: true,
                make_tags: false,
                triage: false,
                delete_for_good: false,
                manage_tags: false,
                arrange_collections: false,
            }
        );
        let tags = Abilities::of(&[Capability::ManageTags]);
        assert!(tags.manage_tags && !tags.arrange_collections);
        let arranges = Abilities::of(&[Capability::ArrangeCollections]);
        assert!(arranges.arrange_collections && !arranges.manage_tags);
        let triages = Abilities::of(&[Capability::Triage]);
        assert!(triages.triage && triages.see_trash && !triages.delete_for_good);
        let deletes = Abilities::of(&[Capability::EmptyTrash]);
        assert!(deletes.delete_for_good && !deletes.triage);
        assert!(Abilities::of(&[Capability::CreateTagsAndCollections]).make_tags);
    }
}
