//! One method per operation of `crates/hoard-api/openapi.json`.

use hoard_api::{
    AddPages, CodeContents, CodeMade, CodeRequest, CodeState, Collection, CollectionChange,
    CollectionId, CollectionItemsChange, CollectionItemsChanged, CollectionItemsQuery,
    CollectionRange, CollectionsDelete, CollectionsMove, CollectionsMoved, CollectionsQuery,
    CommitRequest, Committed, Device, DeviceChange, Field, FieldChange, FieldId, GridIds, GridOnly,
    GridQuery, GridRange, InviteRequest, Item, ItemFieldsChange, ItemId, ItemStateChange,
    ItemTagsChange, ItemsChanged, ItemsDeletion, Me, NewCollection, NewField, NewTag, PageState,
    PagesAdded, PairedDevice, ProcessingItems, Proof, ProveRequest, SearchQuery, SelectionChange,
    SelectionSummary, ServerInfo, Sharing, SharingChange, SummaryRequest, Tag, TagChange, TagId,
    TagRange, TagRef, TagSuggestion, TagSuggestionsQuery, TagsDelete, TagsMerge, TagsMove,
    TagsMoved, TagsQuery, TrashEmptying, UseCode, User, UserChange,
};
use serde::Serialize;

use super::{ApiClient, ClientError, json_body};
use crate::events::{EVENTS_HEAD_TIMEOUT, EVENTS_IDLE_TIMEOUT};
use crate::http::HttpMethod::{Delete, Get, Head, Options, Patch, Post, Put};
use crate::http::{
    Body, HttpHeader, HttpRequest, HttpResponse, HttpResponseHead, StreamTimeouts, UPLOAD_BYTES,
};
use crate::route::Passed;
use crate::uploads::{TusOptions, UploadId, UploadMetadata, UploadState};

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
    "prove",
    "get",
    "change_item",
    "change_items",
    "summarise_items",
    "all",
    "inbox",
    "trash",
    "events",
    "list_tags",
    "suggest_tags",
    "move_tags",
    "merge_tags",
    "delete_tags",
    "make_tag",
    "get_tag",
    "change_tag",
    "delete_tag",
    "list_tag_items",
    "change_item_tags",
    "commit_uploads",
    "list_collections",
    "make_collection",
    "move_collections",
    "delete_collections",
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
    "upload_options",
    "create_upload",
    "upload_state",
    "upload_bytes",
    "terminate_upload",
    "item_file",
    "item_thumbnail",
    "delete_item",
    "empty_trash",
    "delete_items",
    "processing_items",
    "page_state",
    "add_pages",
];

/// The operations `ApiClient` does not call, each with the slice that owns it.
pub const NOT_HERE: &[(&str, &str)] = &[];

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

/// The version of the tus protocol the client speaks.
const TUS_VERSION: &str = "1.0.0";

/// The header's text, or `Protocol` when the response has none.
fn header_text<'a>(response: &'a HttpResponse, name: &'a str) -> Result<&'a str, ClientError> {
    response
        .head
        .header_values(name)
        .next()
        .ok_or_else(|| ClientError::Protocol {
            detail: format!("the answer has no {name} header"),
        })
}

/// The header's number, or `Protocol` when the response has none or it is not one.
fn header_number(response: &HttpResponse, name: &str) -> Result<u64, ClientError> {
    let text = header_text(response, name)?;
    // Digits only, as the server reads them: no sign, no spaces.
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| text.parse().ok())
        .flatten()
        .ok_or_else(|| ClientError::Protocol {
            detail: format!("the {name} header is not a number"),
        })
}

/// The values of a comma-separated header, none when it is absent.
fn header_list(response: &HttpResponse, name: &str) -> Vec<String> {
    response
        .head
        .header_values(name)
        .flat_map(|value| value.split(','))
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect()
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

    /// `prove`: asks the server at this address to prove it is the library of a device,
    /// before the device's token is sent there. It goes out as a client without a token
    /// would send it, whatever this one holds.
    pub async fn prove(&self, request: ProveRequest) -> Result<Proof, ClientError> {
        ApiClient::anonymous(self.http.clone(), self.base())
            .within(self.limit)
            .call(Post, "/api/prove", json_body(&request)?)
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
        let query = GridQuery {
            only: None,
            ..query
        };
        let path = with_query(&format!("/api/places/{}/items", place.segment()), &query)?;
        self.call(Get, &path, None).await
    }

    /// `all`, `inbox` or `trash`, the range's item IDs alone.
    pub async fn grid_ids(
        &self,
        place: GridPlace,
        query: GridQuery,
    ) -> Result<GridIds, ClientError> {
        let query = GridQuery {
            only: Some(GridOnly::Ids),
            ..query
        };
        let path = with_query(&format!("/api/places/{}/items", place.segment()), &query)?;
        self.call(Get, &path, None).await
    }

    /// `list_tags`: a range of the top-level tags, of one tag's children, or of the tags a
    /// text matches.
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

    /// `move_tags`: moves several tags in one write, or puts back those of an earlier
    /// answer with `restore`.
    pub async fn move_tags(&self, request: TagsMove) -> Result<TagsMoved, ClientError> {
        self.call(Patch, "/api/tags", json_body(&request)?).await
    }

    /// `merge_tags`: merges tags into another, which it answers.
    pub async fn merge_tags(&self, request: TagsMerge) -> Result<Tag, ClientError> {
        self.call(Post, "/api/tags/merge", json_body(&request)?)
            .await
    }

    /// `delete_tags`: deletes several tags.
    pub async fn delete_tags(&self, request: TagsDelete) -> Result<(), ClientError> {
        self.call_empty(Post, "/api/tags/delete", json_body(&request)?)
            .await
    }

    /// `list_tag_items`: a range of the items carrying the tag itself, not the tags beneath it.
    pub async fn tag_items(&self, id: TagId, query: GridQuery) -> Result<GridRange, ClientError> {
        let query = GridQuery {
            only: None,
            ..query
        };
        let path = with_query(&format!("/api/tags/{id}/items"), &query)?;
        self.call(Get, &path, None).await
    }

    /// `list_tag_items`, the range's item IDs alone.
    pub async fn tag_item_ids(&self, id: TagId, query: GridQuery) -> Result<GridIds, ClientError> {
        let query = GridQuery {
            only: Some(GridOnly::Ids),
            ..query
        };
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

    /// `add_pages`: adds finished uploads to an item that exists, as pages at its end;
    /// answers their IDs, in order. Each is pending until it joins the item or is refused.
    pub async fn add_pages(
        &self,
        item: ItemId,
        request: AddPages,
    ) -> Result<PagesAdded, ClientError> {
        let path = format!("/api/items/{item}/pages");
        self.call(Post, &path, json_body(&request)?).await
    }

    /// `page_state`: what became of a page of an item. One that was refused is `Refused`
    /// with 410 and the reason as its code.
    pub async fn page_state(&self, item: ItemId, page: i64) -> Result<PageState, ClientError> {
        self.call(Get, &format!("/api/items/{item}/pages/{page}"), None)
            .await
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

    /// `move_collections`: moves several collections in one write, or puts back those of
    /// an earlier answer with `restore`.
    pub async fn move_collections(
        &self,
        request: CollectionsMove,
    ) -> Result<CollectionsMoved, ClientError> {
        self.call(Patch, "/api/collections", json_body(&request)?)
            .await
    }

    /// `delete_collections`: deletes several collections with everything beneath them.
    pub async fn delete_collections(&self, request: CollectionsDelete) -> Result<(), ClientError> {
        self.call_empty(Post, "/api/collections/delete", json_body(&request)?)
            .await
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
        let query = CollectionItemsQuery {
            only: None,
            ..query
        };
        let path = with_query(&format!("/api/collections/{id}/items"), &query)?;
        self.call(Get, &path, None).await
    }

    /// `list_collection_items`, the range's item IDs alone.
    pub async fn collection_item_ids(
        &self,
        id: CollectionId,
        query: CollectionItemsQuery,
    ) -> Result<GridIds, ClientError> {
        let query = CollectionItemsQuery {
            only: Some(GridOnly::Ids),
            ..query
        };
        let path = with_query(&format!("/api/collections/{id}/items"), &query)?;
        self.call(Get, &path, None).await
    }

    /// `change_collection_items`: answers what it did, to be undone by `refile` of
    /// [`Self::change_items`].
    pub async fn change_collection_items(
        &self,
        id: CollectionId,
        change: CollectionItemsChange,
    ) -> Result<CollectionItemsChanged, ClientError> {
        self.call(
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
        let query = SearchQuery {
            only: None,
            ..query
        };
        self.call(Get, &with_query("/api/search", &query)?, None)
            .await
    }

    /// `search`, the range's item IDs alone.
    pub async fn search_ids(&self, query: SearchQuery) -> Result<GridIds, ClientError> {
        let query = SearchQuery {
            only: Some(GridOnly::Ids),
            ..query
        };
        self.call(Get, &with_query("/api/search", &query)?, None)
            .await
    }

    /// `change_items`: changes one thing for every item of a selection in one write;
    /// answers what it changed. A smart collection whose query is another by now is
    /// refused `result_changed`.
    pub async fn change_items(&self, change: SelectionChange) -> Result<ItemsChanged, ClientError> {
        self.call(Patch, "/api/items", json_body(&change)?).await
    }

    /// `summarise_items`: what the items of a selection have in common, those the caller
    /// sees; refused as `change_items` refuses a selection.
    pub async fn summarise_items(
        &self,
        request: SummaryRequest,
    ) -> Result<SelectionSummary, ClientError> {
        self.call(Post, "/api/items/summary", json_body(&request)?)
            .await
    }

    /// `delete_item`: deletes for good an item that is in the Trash; one that is not is
    /// refused `not_trashed`.
    pub async fn delete_item(&self, id: ItemId) -> Result<(), ClientError> {
        self.call_empty(Delete, &format!("/api/items/{id}"), None)
            .await
    }

    /// `empty_trash`: starts the `purge` job that empties the Trash; answers its ID, whose
    /// progress the event stream carries.
    pub async fn empty_trash(&self) -> Result<TrashEmptying, ClientError> {
        self.call(Post, "/api/trash/empty", None).await
    }

    /// `delete_items`: starts the `purge` job that deletes a selection of the Trash for
    /// good; answers its ID, as `empty_trash` does.
    pub async fn delete_items(
        &self,
        deletion: ItemsDeletion,
    ) -> Result<TrashEmptying, ClientError> {
        self.call(Post, "/api/trash/delete", json_body(&deletion)?)
            .await
    }

    /// `processing_items`: how many items are still processing, in every place and
    /// whether the caller may see them or not; needs the capability to empty the Trash.
    pub async fn processing_items(&self) -> Result<ProcessingItems, ClientError> {
        self.call(Get, "/api/items/processing", None).await
    }

    /// `item_file`: the request for the bytes of the item's file `blob`, which sends
    /// nothing. Media bytes do not pass through the core: the platform's loader sends
    /// this request, adding a `Range` header if it wants part of the file.
    pub fn file_request(&self, item: ItemId, blob: &str) -> HttpRequest {
        self.media_request(&format!("/api/items/{item}/files/{blob}"))
    }

    /// `item_thumbnail`: the request for a thumbnail of the item's file `blob`, which
    /// sends nothing; the answer is `image/avif`.
    pub fn thumbnail_request(&self, item: ItemId, blob: &str, size: ThumbnailSize) -> HttpRequest {
        self.media_request(&format!(
            "/api/items/{item}/files/{blob}/thumbnails/{}",
            size.pixels()
        ))
    }

    /// `events`: opens the event stream, resuming after `last_event_id` when given, and
    /// returns its body for the caller to read. Any other answer than a stream is an
    /// error, and its body is released.
    pub async fn events(&self, last_event_id: Option<&str>) -> Result<Body, ClientError> {
        self.open_events(last_event_id).await.0
    }

    /// [`ApiClient::events`], with the address that answered when the client chooses among
    /// a library's and one did, whether with a stream or a refusal.
    pub(crate) async fn open_events(
        &self,
        last_event_id: Option<&str>,
    ) -> (Result<Body, ClientError>, Option<Passed>) {
        let mut headers = vec![HttpHeader::new("accept", "text/event-stream")];
        if let Some(id) = last_event_id {
            headers.push(HttpHeader::new("last-event-id", id));
        }
        let request = self.request(Get, "/api/events", None, headers);
        let timeouts = StreamTimeouts {
            head: EVENTS_HEAD_TIMEOUT,
            idle: EVENTS_IDLE_TIMEOUT,
        };
        let open = |request| async move {
            let opened = self.http.open(request, timeouts).await?;
            Ok((opened.head, Body::new(opened.body)))
        };
        match self.send_where_chosen(request, open).await {
            Ok(((head, body), passed)) => (Self::stream_of(head, body).await, passed),
            Err(error) => (Err(error), None),
        }
    }

    /// The event stream `body` is, if `head` says so; else the failure, `body` released.
    async fn stream_of(head: HttpResponseHead, mut body: Body) -> Result<Body, ClientError> {
        let status = head.status;
        if (200..300).contains(&status) {
            let is_stream = head.header_values("content-type").next().is_some_and(|v| {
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

    /// A tus request: `Tus-Resumable` and `headers`, the token, and `body` as given.
    async fn tus(
        &self,
        method: crate::http::HttpMethod,
        path: &str,
        headers: Vec<HttpHeader>,
        body: Option<Vec<u8>>,
    ) -> Result<HttpResponse, ClientError> {
        let mut all = vec![HttpHeader::new("tus-resumable", TUS_VERSION)];
        all.extend(headers);
        let mut request = self.request(method, path, body, all);
        if request.method == Patch {
            for header in &mut request.headers {
                if header.name == "content-type" {
                    header.value = UPLOAD_BYTES.to_owned();
                }
            }
        }
        self.exchange_request(request).await
    }

    /// `upload_options`: the tus version and extensions the server speaks.
    pub async fn upload_options(&self) -> Result<TusOptions, ClientError> {
        let response = self.tus(Options, "/api/uploads", Vec::new(), None).await?;
        Ok(TusOptions {
            resumable: header_text(&response, "tus-resumable")?.to_owned(),
            versions: header_list(&response, "tus-version"),
            extensions: header_list(&response, "tus-extension"),
        })
    }

    /// `create_upload`: makes an upload of `length` bytes.
    pub async fn create_upload(
        &self,
        length: u64,
        metadata: &UploadMetadata,
    ) -> Result<UploadId, ClientError> {
        let mut headers = vec![HttpHeader::new("upload-length", length.to_string())];
        if let Some(metadata) = metadata.header() {
            headers.push(HttpHeader::new("upload-metadata", metadata));
        }
        let response = self.tus(Post, "/api/uploads", headers, None).await?;
        let location = header_text(&response, "location")?;
        location
            .rsplit('/')
            .next()
            .and_then(UploadId::parse)
            .ok_or_else(|| ClientError::Protocol {
                detail: "the Location header does not name an upload".to_owned(),
            })
    }

    /// `upload_state`: what the server holds of an upload.
    pub async fn upload_state(&self, id: &UploadId) -> Result<UploadState, ClientError> {
        let response = self
            .tus(Head, &format!("/api/uploads/{id}"), Vec::new(), None)
            .await?;
        Ok(UploadState {
            offset: header_number(&response, "upload-offset")?,
            length: header_number(&response, "upload-length")?,
        })
    }

    /// `upload_bytes`: appends `bytes` at `offset`; answers the new offset.
    pub async fn upload_bytes(
        &self,
        id: &UploadId,
        offset: u64,
        bytes: Vec<u8>,
    ) -> Result<u64, ClientError> {
        let headers = vec![HttpHeader::new("upload-offset", offset.to_string())];
        let response = self
            .tus(Patch, &format!("/api/uploads/{id}"), headers, Some(bytes))
            .await?;
        header_number(&response, "upload-offset")
    }

    /// `terminate_upload`: deletes the upload and what it holds.
    pub async fn terminate_upload(&self, id: &UploadId) -> Result<(), ClientError> {
        self.tus(Delete, &format!("/api/uploads/{id}"), Vec::new(), None)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpHeader;

    fn response(value: &str) -> HttpResponse {
        HttpResponse {
            head: HttpResponseHead {
                status: 200,
                headers: vec![HttpHeader::new("upload-offset", value)],
            },
            body: Vec::new(),
        }
    }

    #[test]
    fn a_header_number_is_digits_only() {
        assert_eq!(header_number(&response("5"), "upload-offset").unwrap(), 5);
        assert_eq!(header_number(&response("0"), "upload-offset").unwrap(), 0);
        for bad in ["+5", " 5", "5 ", "-1", "", "5x", "99999999999999999999999"] {
            assert!(
                matches!(
                    header_number(&response(bad), "upload-offset"),
                    Err(ClientError::Protocol { .. })
                ),
                "{bad:?}"
            );
        }
    }
}
