//! One method per operation of `crates/hoard-api/openapi.json`.

use hoard_api::{
    CodeContents, CodeMade, CodeRequest, CodeState, Collection, CollectionChange, CollectionId,
    CollectionItemsChange, CollectionItemsQuery, CollectionRange, CollectionsQuery, CommitRequest,
    Committed, Device, DeviceChange, Field, FieldChange, FieldId, GridQuery, GridRange,
    InviteRequest, Item, ItemFieldsChange, ItemId, ItemStateChange, ItemTagsChange, Me,
    NewCollection, NewField, NewTag, PairedDevice, SearchQuery, ServerInfo, Sharing, SharingChange,
    Tag, TagChange, TagId, TagRange, TagRef, TagSuggestion, TagSuggestionsQuery, TagsQuery,
    TrashEmptying, UseCode, User, UserChange,
};
use serde::Serialize;

use super::{ApiClient, ClientError, json_body};
use crate::events::{EVENTS_HEAD_TIMEOUT, EVENTS_IDLE_TIMEOUT};
use crate::http::HttpMethod::{Delete, Get, Patch, Post, Put};
use crate::http::{Body, HttpHeader, HttpRequest, StreamTimeouts};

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
    "list_tags",
    "suggest_tags",
    "make_tag",
    "get_tag",
    "change_tag",
    "delete_tag",
    "list_tag_items",
    "change_item_tags",
    "commit_uploads",
    "list_collections",
    "make_collection",
    "get_collection",
    "change_collection",
    "delete_collection",
    "list_collection_items",
    "change_collection_items",
    "list_fields",
    "define_field",
    "change_field",
    "delete_field",
    "change_item_fields",
    "search",
    "item_file",
    "item_thumbnail",
    "empty_trash",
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

/// The size of a thumbnail the server makes: the only two it serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbnailSize {
    /// 256 pixels.
    Small,
    /// 512 pixels.
    Large,
}

impl ThumbnailSize {
    /// The size as the address writes it.
    pub fn pixels(self) -> u32 {
        match self {
            ThumbnailSize::Small => 256,
            ThumbnailSize::Large => 512,
        }
    }
}

/// `path` with `query` as its query string.
fn with_query(path: &str, query: &impl Serialize) -> Result<String, ClientError> {
    let query = serde_urlencoded::to_string(query).map_err(|error| ClientError::Protocol {
        detail: format!("the query has no wire form: {error}"),
    })?;
    Ok(format!("{path}?{query}"))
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
        let path = with_query(&format!("/api/places/{}/items", place.segment()), &query)?;
        self.call(Get, &path, None).await
    }

    /// `list_tags`: a range of the top-level tags, or of one tag's children.
    pub async fn tags(&self, query: TagsQuery) -> Result<TagRange, ClientError> {
        self.call(Get, &with_query("/api/tags", &query)?, None)
            .await
    }

    /// `suggest_tags`: the tags whose name or alias, or a word in one, starts with the text.
    pub async fn tag_suggestions(
        &self,
        query: TagSuggestionsQuery,
    ) -> Result<Vec<TagSuggestion>, ClientError> {
        self.call(Get, &with_query("/api/tags/suggestions", &query)?, None)
            .await
    }

    /// `make_tag`
    pub async fn make_tag(&self, new: NewTag) -> Result<Tag, ClientError> {
        self.call(Post, "/api/tags", json_body(&new)?).await
    }

    /// `get_tag`
    pub async fn tag(&self, id: TagId) -> Result<Tag, ClientError> {
        self.call(Get, &format!("/api/tags/{id}"), None).await
    }

    /// `change_tag`
    pub async fn change_tag(&self, id: TagId, change: TagChange) -> Result<Tag, ClientError> {
        self.call(Patch, &format!("/api/tags/{id}"), json_body(&change)?)
            .await
    }

    /// `delete_tag`
    pub async fn delete_tag(&self, id: TagId) -> Result<(), ClientError> {
        self.call_empty(Delete, &format!("/api/tags/{id}"), None)
            .await
    }

    /// `list_tag_items`: a range of the items carrying the tag itself, not the tags beneath it.
    pub async fn tag_items(&self, id: TagId, query: GridQuery) -> Result<GridRange, ClientError> {
        let path = with_query(&format!("/api/tags/{id}/items"), &query)?;
        self.call(Get, &path, None).await
    }

    /// `change_item_tags`: answers the item's tags after the change.
    pub async fn change_item_tags(
        &self,
        id: ItemId,
        change: ItemTagsChange,
    ) -> Result<Vec<TagRef>, ClientError> {
        self.call(Patch, &format!("/api/items/{id}/tags"), json_body(&change)?)
            .await
    }

    /// `commit_uploads`: makes an item of finished uploads, or applies them to the item that
    /// holds the file already; answers which, and the item.
    pub async fn commit(&self, request: CommitRequest) -> Result<Committed, ClientError> {
        self.call(Post, "/api/items", json_body(&request)?).await
    }

    /// `list_collections`: a range of the top-level collections, or of one's children.
    pub async fn collections(
        &self,
        query: CollectionsQuery,
    ) -> Result<CollectionRange, ClientError> {
        self.call(Get, &with_query("/api/collections", &query)?, None)
            .await
    }

    /// `make_collection`
    pub async fn make_collection(&self, new: NewCollection) -> Result<Collection, ClientError> {
        self.call(Post, "/api/collections", json_body(&new)?).await
    }

    /// `get_collection`
    pub async fn collection(&self, id: CollectionId) -> Result<Collection, ClientError> {
        self.call(Get, &format!("/api/collections/{id}"), None)
            .await
    }

    /// `change_collection`
    pub async fn change_collection(
        &self,
        id: CollectionId,
        change: CollectionChange,
    ) -> Result<Collection, ClientError> {
        self.call(
            Patch,
            &format!("/api/collections/{id}"),
            json_body(&change)?,
        )
        .await
    }

    /// `delete_collection`
    pub async fn delete_collection(&self, id: CollectionId) -> Result<(), ClientError> {
        self.call_empty(Delete, &format!("/api/collections/{id}"), None)
            .await
    }

    /// `list_collection_items`
    pub async fn collection_items(
        &self,
        id: CollectionId,
        query: CollectionItemsQuery,
    ) -> Result<GridRange, ClientError> {
        let path = with_query(&format!("/api/collections/{id}/items"), &query)?;
        self.call(Get, &path, None).await
    }

    /// `change_collection_items`
    pub async fn change_collection_items(
        &self,
        id: CollectionId,
        change: CollectionItemsChange,
    ) -> Result<(), ClientError> {
        self.call_empty(
            Patch,
            &format!("/api/collections/{id}/items"),
            json_body(&change)?,
        )
        .await
    }

    /// `list_fields`
    pub async fn fields(&self) -> Result<Vec<Field>, ClientError> {
        self.call(Get, "/api/fields", None).await
    }

    /// `define_field`
    pub async fn define_field(&self, new: NewField) -> Result<Field, ClientError> {
        self.call(Post, "/api/fields", json_body(&new)?).await
    }

    /// `change_field`
    pub async fn change_field(
        &self,
        id: FieldId,
        change: FieldChange,
    ) -> Result<Field, ClientError> {
        self.call(Patch, &format!("/api/fields/{}", id.0), json_body(&change)?)
            .await
    }

    /// `delete_field`
    pub async fn delete_field(&self, id: FieldId) -> Result<(), ClientError> {
        self.call_empty(Delete, &format!("/api/fields/{}", id.0), None)
            .await
    }

    /// `change_item_fields`: the server answers with no body; read the item again.
    pub async fn change_item_fields(
        &self,
        id: ItemId,
        change: ItemFieldsChange,
    ) -> Result<(), ClientError> {
        self.call_empty(
            Patch,
            &format!("/api/items/{id}/fields"),
            json_body(&change)?,
        )
        .await
    }

    /// `search`: a range of the items a query matches. A query with mistakes is refused
    /// as `invalid_query`, with its `mistakes`.
    pub async fn search(&self, query: SearchQuery) -> Result<GridRange, ClientError> {
        self.call(Get, &with_query("/api/search", &query)?, None)
            .await
    }

    /// `empty_trash`: starts the `purge` job that empties the Trash; answers its ID, whose
    /// progress the event stream carries.
    pub async fn empty_trash(&self) -> Result<TrashEmptying, ClientError> {
        self.call(Post, "/api/trash/empty", None).await
    }

    /// `item_file`: the request for the bytes of the item's file `blob`, which sends
    /// nothing. Media bytes do not pass through the core: the platform's loader sends
    /// this request, adding a `Range` header if it wants part of the file.
    pub fn file_request(&self, item: ItemId, blob: &str) -> HttpRequest {
        self.request(
            Get,
            &format!("/api/items/{item}/files/{blob}"),
            None,
            Vec::new(),
        )
    }

    /// `item_thumbnail`: the request for a thumbnail of the item's file `blob`, which
    /// sends nothing; the answer is `image/avif`.
    pub fn thumbnail_request(&self, item: ItemId, blob: &str, size: ThumbnailSize) -> HttpRequest {
        self.request(
            Get,
            &format!(
                "/api/items/{item}/files/{blob}/thumbnails/{}",
                size.pixels()
            ),
            None,
            Vec::new(),
        )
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
