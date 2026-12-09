//! Request and response types shared by the Hoard server and core.
//!
//! Every type here derives `ToSchema`, from which the server builds the OpenAPI document
//! checked in beside this file as `openapi.json` (docs/design/server.md).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The version of the API this crate describes.
///
/// Raised only by a change that breaks existing clients; an addition does not raise it.
/// A client built for version N that meets a server reporting more than N asks the user
/// to update the app, and one reporting less, to update the server.
pub const API_VERSION: u32 = 1;

/// What `GET /api/server-info` returns: which API and which build a server speaks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ServerInfo {
    /// The server's [`API_VERSION`].
    pub api_version: u32,
    /// The server's own version, for display and bug reports. Clients do not compare
    /// it.
    pub server_version: String,
}

/// A person's role: a bundle of [`Capability`]s. Operations check capabilities, never
/// roles (docs/design/auth.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Browses and views.
    Viewer,
    /// Also adds, tags, files and edits items.
    Editor,
    /// May do everything, including managing users and devices.
    Admin,
    /// A role this build does not know; a newer server sent it. Never sent by a server,
    /// and refused in a request.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// An item's ID: a version-7 UUID, time-ordered to the millisecond. Written as the
/// lowercase hyphenated UUID.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(transparent)]
pub struct ItemId(pub uuid::Uuid);

impl ItemId {
    /// A new ID for an item made at `unix_ms`, with `random` as its random bits (only
    /// the 74 the layout has room for are used).
    pub fn new_v7(unix_ms: u64, random: [u8; 10]) -> ItemId {
        ItemId(uuid::Builder::from_unix_timestamp_millis(unix_ms, &random).into_uuid())
    }

    /// The ID's 16 bytes, which sort in time order.
    pub fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }

    pub fn from_bytes(bytes: [u8; 16]) -> ItemId {
        ItemId(uuid::Uuid::from_bytes(bytes))
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

impl FromStr for ItemId {
    type Err = uuid::Error;

    fn from_str(text: &str) -> Result<ItemId, uuid::Error> {
        text.parse().map(ItemId)
    }
}

/// What a file is, for showing it: the kind of a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Image,
    Animation,
    Video,
    Audio,
    /// Any other file.
    Other,
    /// A kind this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// What an attachment is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentRole {
    Subtitles,
    Cover,
    Lyrics,
    Notes,
    Other,
    /// A role this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// What an operation requires of whoever asks. Every operation of the API declares one
/// (or none, when it is public), and the OpenAPI document lists it as the operation's
/// security requirement.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Browse, search, view, play slideshows.
    View,
    /// Add items; tag; file into collections; edit fields.
    EditItems,
    /// Create tags and collections.
    CreateTagsAndCollections,
    /// Mark triaged; mark sensitive; move to the Trash; restore, which needs seeing it.
    Triage,
    /// Combine and split items; rotate and crop.
    Reshape,
    /// Rename, move, merge or delete tags.
    ManageTags,
    /// Define custom fields.
    DefineFields,
    /// Empty the Trash.
    EmptyTrash,
    /// Export and import.
    ExportImport,
    /// Manage users, invites and devices; server settings.
    Administer,
    /// What everyone may do with their own account: see who they are, list and revoke
    /// their own devices, add a device, and set this device's name and sensitive opt-in.
    OwnAccount,
    /// A capability this build does not know; a newer server sent it. Never sent by a
    /// server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// A person who uses the library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct User {
    pub id: i64,
    /// Unique in the library, ignoring ASCII case.
    pub name: String,
    pub role: Role,
    /// Whether an admin has granted this user the right to see sensitive items. They see
    /// them only on a device where they have also turned them on.
    pub sensitive_granted: bool,
    /// Whether this is the library's owner: the user of the computer the server runs on.
    /// The owner is an admin and cannot be removed or demoted.
    pub owner: bool,
    /// Milliseconds since the Unix epoch, UTC.
    pub created_at: i64,
}

/// One client installation, belonging to a user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Device {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    /// Whether this is the computer the server runs on, reached over its local socket.
    /// It holds no token and cannot be revoked.
    pub local: bool,
    /// Whether its user has turned sensitive items on for this device.
    pub shows_sensitive: bool,
    /// Milliseconds since the Unix epoch, UTC.
    pub created_at: i64,
    /// When the device last made a request, to the minute; milliseconds since the Unix
    /// epoch, UTC. Null if it never has.
    pub last_seen_at: Option<i64>,
}

/// What `GET /api/me` returns: who is asking, from which device, and what they may do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Me {
    pub user: User,
    pub device: Device,
    /// Every capability the user's role carries, so that a client leaves out the
    /// controls for what it may not do.
    pub capabilities: Vec<Capability>,
    /// Whether sensitive items are shown to this device: the user's grant and the
    /// device's opt-in are both on.
    pub sees_sensitive: bool,
}

/// What `PATCH /api/users/{id}` changes. Each field present is one change; the others
/// stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UserChange {
    /// A new name, unique in the library ignoring ASCII case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A new role. The owner's cannot change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Grant or withdraw the right to see sensitive items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitive_granted: Option<bool>,
}

/// What `PATCH /api/me/device` changes on the device making the request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceChange {
    /// A new name for this device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Turn sensitive items on or off for this device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows_sensitive: Option<bool>,
}

/// The body of every response whose status is not a success.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ApiError {
    /// What went wrong, as a stable code. Clients decide what to show from this.
    pub code: ErrorCode,
    /// A description in English for developers and logs. Never shown to users, and not
    /// stable.
    pub message: String,
}

/// The stable, machine-readable reason a request failed.
///
/// A code is never renamed or reused. A new one may be added without raising
/// [`API_VERSION`], so a client reads a code it does not know as [`ErrorCode::Unknown`]
/// and falls back on the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Nothing is found at the path.
    NotFound,
    /// The path exists but does not take the request's method.
    MethodNotAllowed,
    /// The server failed in a way the request could not have caused.
    Internal,
    /// The request carries no credential the server accepts: no token, one that is not
    /// a token, or one that matches no device, as when the device was revoked.
    Unauthenticated,
    /// Whoever asked lacks the capability the operation requires.
    Forbidden,
    /// The request's body, path or query does not parse or is not valid.
    InvalidRequest,
    /// The name is taken by another user.
    NameTaken,
    /// The change would remove or demote the library's owner, or revoke the local
    /// device, neither of which can be.
    Permanent,
    /// A code this build does not know; a newer server sent it. Never sent by a server,
    /// and left out of the OpenAPI document.
    #[serde(other, skip_serializing)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn server_info_wire_form() {
        let info = ServerInfo {
            api_version: 1,
            server_version: "0.1.0".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            json!({"api_version": 1, "server_version": "0.1.0"})
        );
    }

    #[test]
    fn error_wire_form() {
        let error = ApiError {
            code: ErrorCode::MethodNotAllowed,
            message: "no".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({"code": "method_not_allowed", "message": "no"})
        );
    }

    #[test]
    fn codes_read_back_as_written() {
        for code in [
            ErrorCode::NotFound,
            ErrorCode::MethodNotAllowed,
            ErrorCode::Internal,
            ErrorCode::Unauthenticated,
            ErrorCode::Forbidden,
            ErrorCode::InvalidRequest,
            ErrorCode::NameTaken,
            ErrorCode::Permanent,
        ] {
            let text = serde_json::to_string(&code).unwrap();
            assert_eq!(serde_json::from_str::<ErrorCode>(&text).unwrap(), code);
        }
    }

    #[test]
    fn a_code_from_a_newer_server_reads_as_unknown() {
        let error: ApiError =
            serde_json::from_value(json!({"code": "teapot", "message": "short and stout"}))
                .unwrap();
        assert_eq!(error.code, ErrorCode::Unknown);
    }

    #[test]
    fn capability_and_role_wire_forms() {
        assert_eq!(
            serde_json::to_value(Capability::CreateTagsAndCollections).unwrap(),
            json!("create_tags_and_collections")
        );
        assert_eq!(serde_json::to_value(Role::Admin).unwrap(), json!("admin"));
        let capability: Capability = serde_json::from_value(json!("time_travel")).unwrap();
        assert_eq!(capability, Capability::Unknown);
        let role: Role = serde_json::from_value(json!("curator")).unwrap();
        assert_eq!(role, Role::Unknown);
        assert!(serde_json::to_string(&Capability::Unknown).is_err());
        assert!(serde_json::to_string(&Role::Unknown).is_err());
    }

    #[test]
    fn a_change_leaves_out_what_it_does_not_change_and_refuses_what_it_does_not_know() {
        let change = UserChange {
            role: Some(Role::Editor),
            ..UserChange::default()
        };
        assert_eq!(
            serde_json::to_value(&change).unwrap(),
            json!({"role": "editor"})
        );
        let empty: UserChange = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty, UserChange::default());
        assert!(serde_json::from_value::<UserChange>(json!({"rol": "editor"})).is_err());
        assert!(serde_json::from_value::<DeviceChange>(json!({"token": "x"})).is_err());
    }

    #[test]
    fn unknown_is_not_a_code_servers_send() {
        assert!(serde_json::to_string(&ErrorCode::Unknown).is_err());
    }

    #[test]
    fn an_item_id_is_a_version_7_uuid_written_hyphenated() {
        let id = ItemId::new_v7(0x0123_4567_89ab, [0xff; 10]);
        assert_eq!(id.0.get_version_num(), 7);
        let text = id.to_string();
        assert!(text.starts_with("01234567-89ab-7"), "{text}");
        assert_eq!(serde_json::to_value(id).unwrap(), json!(text));
        let back: ItemId = serde_json::from_value(json!(text)).unwrap();
        assert_eq!(back, id);
        assert_eq!(text.parse::<ItemId>().unwrap(), id);
        assert_eq!(ItemId::from_bytes(*id.as_bytes()), id);
        assert!(serde_json::from_value::<ItemId>(json!("nope")).is_err());
    }

    #[test]
    fn item_ids_of_later_milliseconds_sort_later() {
        let early = ItemId::new_v7(1_000, [0xff; 10]);
        let late = ItemId::new_v7(1_001, [0; 10]);
        assert!(early < late);
        assert!(early.as_bytes() < late.as_bytes());
    }

    #[test]
    fn kind_and_attachment_role_wire_forms() {
        assert_eq!(
            serde_json::to_value(Kind::Animation).unwrap(),
            json!("animation")
        );
        assert_eq!(
            serde_json::to_value(AttachmentRole::Subtitles).unwrap(),
            json!("subtitles")
        );
        let kind: Kind = serde_json::from_value(json!("hologram")).unwrap();
        assert_eq!(kind, Kind::Unknown);
        let role: AttachmentRole = serde_json::from_value(json!("poster")).unwrap();
        assert_eq!(role, AttachmentRole::Unknown);
        assert!(serde_json::to_string(&Kind::Unknown).is_err());
        assert!(serde_json::to_string(&AttachmentRole::Unknown).is_err());
    }
}
