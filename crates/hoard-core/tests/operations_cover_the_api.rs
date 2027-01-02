//! `hoard_core::api::OPERATIONS` and `NOT_HERE` together are exactly the operations of
//! `crates/hoard-api/openapi.json`: an endpoint added to the server without a client
//! call, or an exclusion naming nothing, fails here. And the call listed for each
//! operation sends that operation's method and path, with the ids it was given in their places.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    AddPages, CollectionChange, CollectionId, CollectionItemsChange, CollectionItemsQuery,
    CollectionsDelete, CollectionsMove, CollectionsQuery, CommitRequest, DeviceChange, FieldChange,
    FieldId, FieldType, GridQuery, InviteRequest, ItemFieldsChange, ItemId, ItemStateChange,
    ItemTagsChange, ItemsDeletion, NewCollection, NewField, NewTag, ProveRequest, Role,
    SearchQuery, SearchScope, Selection, SelectionChange, SummaryRequest, TagChange, TagId,
    TagSuggestionsQuery, TagsDelete, TagsMerge, TagsMove, TagsQuery, UseCode, UserChange,
};
use hoard_core::api::{ApiClient, GridPlace, NOT_HERE, OPERATIONS, ThumbnailSize};
use hoard_core::http::{
    HttpClient, HttpError, HttpRequest, HttpResponse, OpenResponse, StreamTimeouts,
};
use hoard_core::uploads::{UploadId, UploadMetadata};

/// The OpenAPI document's operations: each one's id, method and path template.
fn operations() -> Vec<(String, String, String)> {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../hoard-api/openapi.json"
    ))
    .expect("the OpenAPI document is checked in");
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut operations = Vec::new();
    for (path, methods) in document["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            let id = operation["operationId"].as_str().unwrap();
            operations.push((id.to_owned(), method.to_uppercase(), path.clone()));
        }
    }
    operations
}

fn documented() -> BTreeSet<String> {
    operations().into_iter().map(|(id, ..)| id).collect()
}

#[test]
fn every_documented_operation_is_called_or_handed_to_a_slice() {
    let covered: BTreeSet<String> = OPERATIONS
        .iter()
        .copied()
        .chain(NOT_HERE.iter().map(|(id, _)| *id))
        .map(str::to_owned)
        .collect();
    let documented = documented();
    let missing: Vec<_> = documented.difference(&covered).collect();
    let unknown: Vec<_> = covered.difference(&documented).collect();
    assert!(
        missing.is_empty(),
        "in openapi.json but neither in OPERATIONS nor in NOT_HERE: {missing:?}"
    );
    assert!(
        unknown.is_empty(),
        "in OPERATIONS or NOT_HERE but not in openapi.json: {unknown:?}"
    );
}

#[test]
fn no_operation_is_listed_twice() {
    let all: Vec<&str> = OPERATIONS
        .iter()
        .copied()
        .chain(NOT_HERE.iter().map(|(id, _)| *id))
        .collect();
    let distinct: BTreeSet<_> = all.iter().collect();
    assert_eq!(all.len(), distinct.len());
}

/// Records each request as its method and path, and answers none.
#[derive(Default)]
struct Recording(Mutex<Vec<(String, String)>>);

impl Recording {
    fn record(&self, request: &HttpRequest) {
        let url = request.url.split('?').next().unwrap();
        let path = &url[url.find("/api/").expect("a path of the API")..];
        let method = request.method.as_str().to_owned();
        self.0.lock().unwrap().push((method, path.to_owned()));
    }
}

fn refused() -> HttpError {
    HttpError::Connect {
        detail: "refused".into(),
    }
}

#[async_trait::async_trait]
impl HttpClient for Recording {
    async fn send(&self, request: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
        self.record(&request);
        Err(refused())
    }

    async fn open(
        &self,
        request: HttpRequest,
        _: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.record(&request);
        Err(refused())
    }
}

/// Makes the call of the operation `id`, whose answer, a refusal, is left. Returns the ids
/// it was given, in the order its path takes them.
async fn call(id: &str, client: &ApiClient, sent: &Recording) -> Vec<String> {
    let item = ItemId::new_v7(1, [7; 10]);
    let (tag, collection, field) = (TagId(2), CollectionId(3), FieldId(4));
    let (device, user, code) = (5, 6, 7);
    let upload = UploadId::parse(&"a".repeat(32)).expect("an upload's id");
    let blob = format!("b3:{}", "0".repeat(64));
    let grid = GridQuery {
        offset: 0,
        limit: Some(1),
        sort: None,
        until: None,
        only: None,
    };
    let text = || "text".to_owned();
    match id {
        "server_info" => drop(client.server_info().await),
        "me" => drop(client.me().await),
        "change_this_device" => drop(client.change_this_device(DeviceChange::default()).await),
        "my_devices" => drop(client.my_devices().await),
        "revoke_my_device" => drop(client.revoke_my_device(device).await),
        "list" => drop(client.users().await),
        "change" => drop(client.change_user(user, UserChange::default()).await),
        "remove" => drop(client.remove_user(user).await),
        "devices_of" => drop(client.devices_of(user).await),
        "revoke_device" => drop(client.revoke_device(user, device).await),
        "sharing_state" => drop(client.sharing().await),
        "change_sharing" => drop(client.change_sharing(true).await),
        "invite" => drop(
            client
                .invite(InviteRequest {
                    name: text(),
                    role: Role::Viewer,
                })
                .await,
        ),
        "for_device" => drop(client.device_code().await),
        "read" => drop(client.read_code("code").await),
        "use_code" => drop(
            client
                .use_code(UseCode {
                    code: text(),
                    device_name: text(),
                })
                .await,
        ),
        "code_state" => drop(client.code_state(code).await),
        "withdraw" => drop(client.withdraw_code(code).await),
        "prove" => drop(
            client
                .prove(ProveRequest {
                    device,
                    challenge: text(),
                })
                .await,
        ),
        "get" => drop(client.item(item).await),
        "change_item" => drop(client.change_item(item, ItemStateChange::default()).await),
        "change_items" => drop(
            client
                .change_items(SelectionChange {
                    of: Some(Selection::Items(vec![item])),
                    inbox: Some(false),
                    ..SelectionChange::default()
                })
                .await,
        ),
        "summarise_items" => drop(
            client
                .summarise_items(SummaryRequest {
                    of: Selection::Items(vec![item]),
                })
                .await,
        ),
        "all" => drop(client.grid(GridPlace::All, grid).await),
        "inbox" => drop(client.grid(GridPlace::Inbox, grid).await),
        "trash" => drop(client.grid(GridPlace::Trash, grid).await),
        "events" => drop(client.events(None).await),
        "list_tags" => drop(
            client
                .tags(TagsQuery {
                    parent: None,
                    text: None,
                    offset: 0,
                    limit: 1,
                    until: None,
                })
                .await,
        ),
        "suggest_tags" => drop(
            client
                .tag_suggestions(TagSuggestionsQuery {
                    text: text(),
                    limit: 1,
                })
                .await,
        ),
        "make_tag" => drop(
            client
                .make_tag(NewTag {
                    name: text(),
                    parent: None,
                })
                .await,
        ),
        "get_tag" => drop(client.tag(tag).await),
        "change_tag" => drop(client.change_tag(tag, TagChange::default()).await),
        "delete_tag" => drop(client.delete_tag(tag).await),
        "move_tags" => drop(client.move_tags(TagsMove::default()).await),
        "merge_tags" => drop(
            client
                .merge_tags(TagsMerge {
                    tags: vec![],
                    into: tag,
                })
                .await,
        ),
        "delete_tags" => drop(client.delete_tags(TagsDelete::default()).await),
        "list_tag_items" => drop(client.tag_items(tag, grid).await),
        "change_item_tags" => drop(
            client
                .change_item_tags(item, ItemTagsChange::default())
                .await,
        ),
        "commit_uploads" => drop(client.commit(CommitRequest::default()).await),
        "list_collections" => drop(
            client
                .collections(CollectionsQuery {
                    parent: None,
                    offset: 0,
                    limit: 1,
                    until: None,
                })
                .await,
        ),
        "make_collection" => drop(
            client
                .make_collection(NewCollection {
                    name: text(),
                    parent: None,
                    smart: None,
                })
                .await,
        ),
        "move_collections" => drop(client.move_collections(CollectionsMove::default()).await),
        "delete_collections" => drop(
            client
                .delete_collections(CollectionsDelete::default())
                .await,
        ),
        "get_collection" => drop(client.collection(collection).await),
        "change_collection" => drop(
            client
                .change_collection(collection, CollectionChange::default())
                .await,
        ),
        "delete_collection" => drop(client.delete_collection(collection).await),
        "list_collection_items" => drop(
            client
                .collection_items(
                    collection,
                    CollectionItemsQuery {
                        offset: 0,
                        limit: Some(1),
                        sort: None,
                        until: None,
                        utc_offset: 0,
                        only: None,
                    },
                )
                .await,
        ),
        "change_collection_items" => drop(
            client
                .change_collection_items(collection, CollectionItemsChange::default())
                .await,
        ),
        "list_fields" => drop(client.fields().await),
        "define_field" => drop(
            client
                .define_field(NewField {
                    key: text(),
                    name: text(),
                    r#type: FieldType::Text,
                    choices: Vec::new(),
                })
                .await,
        ),
        "change_field" => drop(client.change_field(field, FieldChange::default()).await),
        "delete_field" => drop(client.delete_field(field).await),
        "change_item_fields" => drop(
            client
                .change_item_fields(item, ItemFieldsChange::default())
                .await,
        ),
        "search" => drop(
            client
                .search(SearchQuery {
                    q: text(),
                    scope: SearchScope::All,
                    utc_offset: 0,
                    sort: None,
                    offset: 0,
                    limit: Some(1),
                    until: None,
                    only: None,
                })
                .await,
        ),
        "upload_options" => drop(client.upload_options().await),
        "create_upload" => {
            let metadata = UploadMetadata {
                filename: None,
                filetype: None,
            };
            drop(client.create_upload(1, &metadata).await);
        }
        "upload_state" => drop(client.upload_state(&upload).await),
        "upload_bytes" => drop(client.upload_bytes(&upload, 0, vec![0]).await),
        "terminate_upload" => drop(client.terminate_upload(&upload).await),
        // These two send nothing: the platform's loader sends what they give.
        "item_file" => sent.record(&client.file_request(item, &blob)),
        "item_thumbnail" => {
            sent.record(&client.thumbnail_request(item, &blob, ThumbnailSize::Small));
        }
        "delete_item" => drop(client.delete_item(item).await),
        "empty_trash" => drop(client.empty_trash().await),
        "delete_items" => drop(
            client
                .delete_items(ItemsDeletion {
                    of: Selection::Items(vec![item]),
                })
                .await,
        ),
        "processing_items" => drop(client.processing_items().await),
        "page_state" => drop(client.page_state(item, 8).await),
        "add_pages" => drop(client.add_pages(item, AddPages::default()).await),
        _ => panic!("{id} is in OPERATIONS and has no call here"),
    }
    match id {
        "revoke_my_device" => vec![device.to_string()],
        "change" | "remove" | "devices_of" => vec![user.to_string()],
        "revoke_device" => vec![user.to_string(), device.to_string()],
        "code_state" | "withdraw" => vec![code.to_string()],
        "get" | "change_item" | "change_item_tags" | "change_item_fields" | "delete_item"
        | "add_pages" => vec![item.to_string()],
        "page_state" => vec![item.to_string(), "8".to_owned()],
        "get_tag" | "change_tag" | "delete_tag" | "list_tag_items" => vec![tag.0.to_string()],
        "get_collection"
        | "change_collection"
        | "delete_collection"
        | "list_collection_items"
        | "change_collection_items" => vec![collection.0.to_string()],
        "change_field" | "delete_field" => vec![field.0.to_string()],
        "upload_state" | "upload_bytes" | "terminate_upload" => vec!["a".repeat(32)],
        "item_file" => vec![item.to_string(), blob],
        "item_thumbnail" => vec![item.to_string(), blob, "256".to_owned()],
        _ => Vec::new(),
    }
}

/// Whether `path` is one `template` names, segment by segment.
fn matches(template: &str, path: &str) -> bool {
    template.split('/').count() == path.split('/').count()
        && template
            .split('/')
            .zip(path.split('/'))
            .all(|(named, segment)| {
                named == segment || named.starts_with('{') && !segment.is_empty()
            })
}

#[tokio::test]
async fn each_call_sends_its_operations_method_and_path() {
    let sent = Arc::new(Recording::default());
    let client = ApiClient::local(sent.clone());
    let operations = operations();
    for id in OPERATIONS {
        let given = call(id, &client, &sent).await;
        let requests = std::mem::take(&mut *sent.0.lock().unwrap());
        let [(method, path)] = &requests[..] else {
            panic!("{id} sent {requests:?}");
        };
        // Of the operations a request fits, the one that names the most of its path is
        // the one the server takes it for: `/api/items/processing` is not an item.
        let taken = operations
            .iter()
            .filter(|(_, m, template)| m == method && matches(template, path))
            .min_by_key(|(.., template)| template.matches('{').count());
        assert_eq!(
            taken.map(|(id, ..)| id.as_str()),
            Some(*id),
            "{id} sent {method} {path}"
        );
        let template = &taken.expect("asserted above").2;
        let filled: Vec<&str> = template
            .split('/')
            .zip(path.split('/'))
            .filter_map(|(named, segment)| named.starts_with('{').then_some(segment))
            .collect();
        assert_eq!(filled, given, "{id} sent {method} {path}");
    }
}
