//! Request and response types shared by the Hoard server and core.
//!
//! Every type here derives `ToSchema`, from which the server builds the OpenAPI document
//! checked in beside this file as `openapi.json` (docs/design/server.md).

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
    /// The library's name, for a person to recognise it by: the server's host name
    /// until the library can be renamed.
    pub library_name: String,
}

/// What `GET` and `PUT /api/sharing` return: whether the server's network listener is
/// open, and where it can be reached.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Sharing {
    /// Whether the network listener is open.
    pub on: bool,
    /// The base URLs the listener can be reached at, such as
    /// `http://100.101.102.103:4673`, a Tailscale address first. Empty when it is off.
    pub addresses: Vec<String>,
}

/// What `PUT /api/sharing` asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SharingChange {
    /// Open the network listener, or close it.
    pub on: bool,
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

/// What `POST /api/invites` asks for: an invite for a new user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InviteRequest {
    /// The new user's name, unique in the library ignoring ASCII case.
    pub name: String,
    /// The new user's role.
    pub role: Role,
}

/// A pairing code just made, which `POST /api/invites` and `POST /api/me/codes` return.
/// This is the only time the code is shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CodeMade {
    /// The code's id, for asking its state or withdrawing it.
    pub id: i64,
    /// The code: 32 lowercase hex characters.
    pub code: String,
    /// What a QR code holds and a person opens:
    /// `hoard://pair?at=<server's base URL, percent-encoded>&code=<code>`.
    pub link: String,
    /// Milliseconds since the Unix epoch, UTC.
    pub expires_at: i64,
}

/// What `POST /api/codes/read` and `POST /api/codes/use` take to name a code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeRequest {
    /// The code: 32 hex characters.
    pub code: String,
}

/// What a pairing code is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeKind {
    /// Makes a new user and pairs the device to them.
    Invite,
    /// Pairs the device to the user who made the code.
    Device,
    /// A kind this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// What a pairing code carries, which `POST /api/codes/read` returns without using the
/// code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CodeContents {
    pub kind: CodeKind,
    /// The library's name.
    pub library_name: String,
    /// The user the device will belong to: the invitee's name for an invite, the maker's
    /// for a device code.
    pub user_name: String,
    /// That user's role.
    pub role: Role,
    /// Milliseconds since the Unix epoch, UTC.
    pub expires_at: i64,
}

/// What `POST /api/codes/use` asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UseCode {
    /// The code: 32 hex characters.
    pub code: String,
    /// A name for the new device.
    pub device_name: String,
}

/// What `POST /api/codes/use` returns: the new device and its token, shown once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PairedDevice {
    /// The device's bearer credential.
    pub token: String,
    pub user: User,
    pub device: Device,
    /// The library's name.
    pub library_name: String,
}

/// Where a pairing code stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeStatus {
    /// Not used and not expired.
    Waiting,
    /// Used by a device.
    Used,
    /// Not used in time.
    Expired,
    /// A state this build does not know; a newer server sent it. Never sent by a server.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// What `GET /api/codes/{id}` returns to the code's maker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CodeState {
    pub id: i64,
    pub kind: CodeKind,
    /// Milliseconds since the Unix epoch, UTC.
    pub expires_at: i64,
    pub state: CodeStatus,
    /// When it was used, if it was; milliseconds since the Unix epoch, UTC.
    pub used_at: Option<i64>,
    /// The name the device that used it was given, if it was used.
    pub used_by: Option<String>,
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
    /// The network listener's port is taken by another program.
    PortInUse,
    /// The pairing code was used already.
    CodeUsed,
    /// The pairing code is past its time.
    CodeExpired,
    /// The network listener is closed, so a pairing link would have no address to carry.
    NotSharing,
    /// An upload's offset is not the one the request names.
    OffsetMismatch,
    /// The upload is past its time and is being deleted.
    UploadExpired,
    /// The upload is longer than the free space on the library's disk.
    UploadTooLarge,
    /// The request's content type is not the one the operation takes.
    UnsupportedMediaType,
    /// The request does not name a tus version the server speaks.
    UnsupportedVersion,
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
            library_name: "lounge".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            json!({"api_version": 1, "server_version": "0.1.0", "library_name": "lounge"})
        );
    }

    #[test]
    fn sharing_wire_forms() {
        let sharing = Sharing {
            on: true,
            addresses: vec!["http://100.101.102.103:4673".to_owned()],
        };
        assert_eq!(
            serde_json::to_value(&sharing).unwrap(),
            json!({"on": true, "addresses": ["http://100.101.102.103:4673"]})
        );
        let change: SharingChange = serde_json::from_value(json!({"on": false})).unwrap();
        assert_eq!(change, SharingChange { on: false });
        assert!(serde_json::from_value::<SharingChange>(json!({"on": true, "port": 1})).is_err());
        assert!(serde_json::from_value::<SharingChange>(json!({})).is_err());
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
            ErrorCode::PortInUse,
            ErrorCode::CodeUsed,
            ErrorCode::CodeExpired,
            ErrorCode::NotSharing,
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
    fn pairing_wire_forms() {
        let made = CodeMade {
            id: 1,
            code: "0".repeat(32),
            link: "hoard://pair?at=x&code=y".into(),
            expires_at: 5,
        };
        let value = serde_json::to_value(&made).unwrap();
        assert_eq!(serde_json::from_value::<CodeMade>(value).unwrap(), made);
        assert_eq!(
            serde_json::to_value(CodeKind::Invite).unwrap(),
            json!("invite")
        );
        assert_eq!(
            serde_json::to_value(CodeStatus::Waiting).unwrap(),
            json!("waiting")
        );
        assert!(
            serde_json::from_value::<InviteRequest>(json!({"name": "a", "role": "viewer", "x": 1}))
                .is_err()
        );
        assert!(
            serde_json::from_value::<UseCode>(json!({"code": "a", "device_name": "b", "x": 1}))
                .is_err()
        );
        assert!(serde_json::from_value::<CodeRequest>(json!({"code": "a", "x": 1})).is_err());
    }
}
