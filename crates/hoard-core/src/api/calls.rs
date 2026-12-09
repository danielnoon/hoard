//! One method per operation of `crates/hoard-api/openapi.json`.

use hoard_api::{
    CodeContents, CodeMade, CodeRequest, CodeState, Device, DeviceChange, GridQuery, GridRange,
    InviteRequest, Item, ItemId, ItemStateChange, Me, PairedDevice, ServerInfo, Sharing,
    SharingChange, UseCode, User, UserChange,
};

use super::{ApiClient, ClientError, json_body};
use crate::events::{EVENTS_HEAD_TIMEOUT, EVENTS_IDLE_TIMEOUT};
use crate::http::HttpMethod::{Delete, Get, Patch, Post, Put};
use crate::http::{Body, HttpHeader, StreamTimeouts};

/// The most of a failed `events` answer that is read for its `ApiError`.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// The `operationId`s `ApiClient` calls.
pub const OPERATIONS: &[&str] = &[
    "server_info",
    "me",
    "change_this_device",
    "my_devices",
    "revoke_my_device",
    "list",
    "change",
    "remove",
    "devices_of",
    "revoke_device",
    "sharing_state",
    "change_sharing",
    "invite",
    "for_device",
    "read",
    "use_code",
    "code_state",
    "withdraw",
    "get",
    "change_item",
    "all",
    "inbox",
    "trash",
    "events",
];

/// The operations `ApiClient` does not call, each with the slice that owns it.
pub const NOT_HERE: &[(&str, &str)] = &[
    ("create_upload", "core-uploads"),
    ("upload_options", "core-uploads"),
    ("terminate_upload", "core-uploads"),
    ("upload_state", "core-uploads"),
    ("upload_bytes", "core-uploads"),
];

/// A place whose items a grid shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridPlace {
    All,
    Inbox,
    Trash,
}

impl GridPlace {
    fn segment(self) -> &'static str {
        match self {
            GridPlace::All => "all",
            GridPlace::Inbox => "inbox",
            GridPlace::Trash => "trash",
        }
    }
}

impl ApiClient {
    /// `server_info`
    pub async fn server_info(&self) -> Result<ServerInfo, ClientError> {
        self.call(Get, "/api/server-info", None).await
    }

    /// `me`
    pub async fn me(&self) -> Result<Me, ClientError> {
        self.call(Get, "/api/me", None).await
    }

    /// `change_this_device`
    pub async fn change_this_device(&self, change: DeviceChange) -> Result<Device, ClientError> {
        self.call(Patch, "/api/me/device", json_body(&change)?)
            .await
    }

    /// `my_devices`
    pub async fn my_devices(&self) -> Result<Vec<Device>, ClientError> {
        self.call(Get, "/api/devices", None).await
    }

    /// `revoke_my_device`
    pub async fn revoke_my_device(&self, device: i64) -> Result<(), ClientError> {
        self.call_empty(Delete, &format!("/api/devices/{device}"), None)
            .await
    }

    /// `list`
    pub async fn users(&self) -> Result<Vec<User>, ClientError> {
        self.call(Get, "/api/users", None).await
    }

    /// `change`
    pub async fn change_user(&self, user: i64, change: UserChange) -> Result<User, ClientError> {
        self.call(Patch, &format!("/api/users/{user}"), json_body(&change)?)
            .await
    }

    /// `remove`
    pub async fn remove_user(&self, user: i64) -> Result<(), ClientError> {
        self.call_empty(Delete, &format!("/api/users/{user}"), None)
            .await
    }

    /// `devices_of`
    pub async fn devices_of(&self, user: i64) -> Result<Vec<Device>, ClientError> {
        self.call(Get, &format!("/api/users/{user}/devices"), None)
            .await
    }

    /// `revoke_device`
    pub async fn revoke_device(&self, user: i64, device: i64) -> Result<(), ClientError> {
        self.call_empty(Delete, &format!("/api/users/{user}/devices/{device}"), None)
            .await
    }

    /// `sharing_state`
    pub async fn sharing(&self) -> Result<Sharing, ClientError> {
        self.call(Get, "/api/sharing", None).await
    }

    /// `change_sharing`
    pub async fn change_sharing(&self, on: bool) -> Result<Sharing, ClientError> {
        self.call(Put, "/api/sharing", json_body(&SharingChange { on })?)
            .await
    }

    /// `invite`
    pub async fn invite(&self, request: InviteRequest) -> Result<CodeMade, ClientError> {
        self.call(Post, "/api/invites", json_body(&request)?).await
    }

    /// `for_device`
    pub async fn device_code(&self) -> Result<CodeMade, ClientError> {
        self.call(Post, "/api/me/codes", None).await
    }

    /// `read`: what a code would do, using nothing up.
    pub async fn read_code(&self, code: &str) -> Result<CodeContents, ClientError> {
        let request = CodeRequest {
            code: code.to_owned(),
        };
        self.call(Post, "/api/codes/read", json_body(&request)?)
            .await
    }

    /// `use_code`
    pub async fn use_code(&self, request: UseCode) -> Result<PairedDevice, ClientError> {
        self.call(Post, "/api/codes/use", json_body(&request)?)
            .await
    }

    /// `code_state`
    pub async fn code_state(&self, code: i64) -> Result<CodeState, ClientError> {
        self.call(Get, &format!("/api/codes/{code}"), None).await
    }

    /// `withdraw`
    pub async fn withdraw_code(&self, code: i64) -> Result<(), ClientError> {
        self.call_empty(Delete, &format!("/api/codes/{code}"), None)
            .await
    }

    /// `get`
    pub async fn item(&self, id: ItemId) -> Result<Item, ClientError> {
        self.call(Get, &format!("/api/items/{id}"), None).await
    }

    /// `change_item`: the server answers with no body; read the item again for its new
    /// state.
    pub async fn change_item(
        &self,
        id: ItemId,
        change: ItemStateChange,
    ) -> Result<(), ClientError> {
        self.call_empty(Patch, &format!("/api/items/{id}"), json_body(&change)?)
            .await
    }

    /// `all`, `inbox` or `trash`
    pub async fn grid(&self, place: GridPlace, query: GridQuery) -> Result<GridRange, ClientError> {
        let query = serde_urlencoded::to_string(&query).map_err(|error| ClientError::Protocol {
            detail: format!("the grid query has no wire form: {error}"),
        })?;
        let path = format!("/api/places/{}/items?{query}", place.segment());
        self.call(Get, &path, None).await
    }

    /// `events`: opens the event stream, resuming after `last_event_id` when given, and
    /// returns its body for the caller to read. Any other answer than a stream is an
    /// error, and its body is released.
    pub async fn events(&self, last_event_id: Option<&str>) -> Result<Body, ClientError> {
        let mut headers = vec![HttpHeader::new("accept", "text/event-stream")];
        if let Some(id) = last_event_id {
            headers.push(HttpHeader::new("last-event-id", id));
        }
        let request = self.request(Get, "/api/events", None, headers);
        let timeouts = StreamTimeouts {
            head: EVENTS_HEAD_TIMEOUT,
            idle: EVENTS_IDLE_TIMEOUT,
        };
        let opened = self.http.open(request, timeouts).await?;
        let status = opened.head.status;
        let mut body = Body::new(opened.body);
        if (200..300).contains(&status) {
            let is_stream = opened
                .head
                .header_values("content-type")
                .next()
                .is_some_and(|v| {
                    v.split(';')
                        .next()
                        .is_some_and(|media| media.trim().eq_ignore_ascii_case("text/event-stream"))
                });
            if !is_stream {
                return Err(ClientError::Protocol {
                    detail: "the answer is not a text/event-stream".to_owned(),
                });
            }
            return Ok(body);
        }
        // What was read before a failure still says what the refusal was.
        let mut read = Vec::new();
        while read.len() < ERROR_BODY_LIMIT {
            match body.next_chunk().await {
                Ok(Some(chunk)) => read.extend(chunk),
                Ok(None) | Err(_) => break,
            }
        }
        body.release();
        read.truncate(ERROR_BODY_LIMIT);
        Err(Self::refusal(status, &read))
    }
}
