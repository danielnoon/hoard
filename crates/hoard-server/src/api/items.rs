//! Items: the grids of All, the Inbox and the Trash, one item, and its state.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{
    ApiError, Capability, ErrorCode, GridQuery, GridRange, Item, ItemFieldsChange, ItemId,
    ItemStateChange, ItemTagsChange, Sort, TagRef,
};

use super::extract::{Body, Params, Query};
use super::{ApiFailure, AppState};
use crate::auth::Principal;
use crate::collections;
use crate::events::ItemsChange;
use crate::fields;
use crate::items::grid::{GridRequest, Place, grid};
use crate::items::{self, Actor, Error, State as ItemState};
use crate::tags;

/// A request's `sort` read as a `Sort`; one that does not parse is `invalid_request`.
pub(super) fn parse_sort(text: Option<String>) -> Result<Option<Sort>, ApiFailure> {
    text.map(|text| text.parse::<Sort>())
        .transpose()
        .map_err(|why| ApiFailure::new(ErrorCode::InvalidRequest, why))
}

/// A range of the place's grid, in the sort asked for or the place's default.
pub(super) async fn range(
    state: AppState,
    principal: Principal,
    place: Place,
    query: GridQuery,
) -> Result<Json<GridRange>, ApiFailure> {
    let request = GridRequest {
        place,
        sort: parse_sort(query.sort)?,
        offset: query.offset,
        limit: query.limit,
        until: query.until,
    };
    let actor = Actor::from(&principal);
    let range = state
        .database
        .read(move |connection| grid(connection, &request, actor))
        .await?;
    Ok(Json(range))
}

/// A range of every item that is not in the Trash. Items arrive in the Inbox, so this is
/// the library as it is browsed. In the `sort` asked for, any field sort or random,
/// `added:desc` by default; items with no value for the key come last either way.
///
/// The first range of a grid answers `until`, which every later range sends back: the
/// items that arrived in the place after it are left out of the range and the total, so
/// positions hold still while the grid is scrolled. Items that leave the place still
/// shift the positions after them.
#[utoipa::path(
    get,
    path = "/places/all/items",
    tag = "items",
    security(("device" = ["view"])),
    params(GridQuery),
    responses(
        (status = 200, description = "The range", body = GridRange),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn all(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<GridQuery>,
) -> Result<Json<GridRange>, ApiFailure> {
    range(state, principal, Place::All, query).await
}

/// A range of the Inbox: every untrashed item not yet triaged. See `/places/all/items`
/// for the snapshot.
#[utoipa::path(
    get,
    path = "/places/inbox/items",
    tag = "items",
    security(("device" = ["view"])),
    params(GridQuery),
    responses(
        (status = 200, description = "The range", body = GridRange),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn inbox(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<GridQuery>,
) -> Result<Json<GridRange>, ApiFailure> {
    range(state, principal, Place::Inbox, query).await
}

/// A range of the Trash: every trashed item, by default the most recently trashed first
/// (`trashed:desc`), or in any field sort or random. See `/places/all/items` for the
/// snapshot.
#[utoipa::path(
    get,
    path = "/places/trash/items",
    tag = "items",
    security(("device" = ["triage"])),
    params(GridQuery),
    responses(
        (status = 200, description = "The range", body = GridRange),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn trash(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<GridQuery>,
) -> Result<Json<GridRange>, ApiFailure> {
    range(state, principal, Place::Trash, query).await
}

/// One item with its pages, versions, attachments, custom field values and state. An item that is
/// sensitive, for a caller who does not see sensitive items, or trashed, for one who may
/// not triage, is not found.
#[utoipa::path(
    get,
    path = "/items/{id}",
    tag = "items",
    security(("device" = ["view"])),
    params(("id" = ItemId, Path, description = "The item")),
    responses(
        (status = 200, description = "The item", body = Item),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
) -> Result<Json<Item>, ApiFailure> {
    let actor = Actor::from(&principal);
    let (item, tags, collections, fields) = state
        .database
        .read(move |connection| {
            let Some(item) = items::find(connection, id, actor)? else {
                return Ok::<_, rusqlite::Error>(None);
            };
            Ok(Some((
                item,
                tags::of_item(connection, id)?,
                collections::of_item(connection, id)?,
                fields::of_item(connection, id)?,
            )))
        })
        .await?
        .filter(|(item, ..)| item.trashed_at.is_none() || principal.can(Capability::Triage))
        .ok_or(Error::NotFound)?;
    let mut item = Item::from(item);
    item.tags = tags;
    item.collections = collections;
    item.fields = fields;
    Ok(Json(item))
}

/// Adds tags to an item and removes tags from it, all or none: `add` first, then
/// `remove`. A tag is named by ID or by a name or alias, ignoring case; a name no tag has
/// makes a tag at the root, which needs `create_tags_and_collections` as well. Adding a
/// tag the item carries, or removing one it does not, changes nothing. A change that
/// changes the item's tags sets its changed date and is told to every event stream that
/// may see the item. Answers the item's tags.
#[utoipa::path(
    patch,
    path = "/items/{id}/tags",
    operation_id = "change_item_tags",
    tag = "items",
    security(("device" = ["edit_items"])),
    params(("id" = ItemId, Path, description = "The item")),
    request_body = ItemTagsChange,
    responses(
        (status = 200, description = "The item's tags", body = Vec<TagRef>),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change_tags(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
    Body(change): Body<ItemTagsChange>,
) -> Result<Json<Vec<TagRef>>, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    let may_triage = principal.can(Capability::Triage);
    let may_create = principal.can(Capability::CreateTagsAndCollections);
    let (_, _, tags) = state
        .write_and_publish(
            move |tx| {
                let item_state = items::state(tx, id, actor)?
                    .filter(|item| item.trashed_at.is_none() || may_triage)
                    .ok_or(tags::Error::NoSuchItem)?;
                let changed = tags::change_item(tx, id, &change, actor, may_create)?;
                Ok::<_, tags::Error>((item_state, changed, tags::of_item(tx, id)?))
            },
            move |events, (item_state, changed, _)| {
                if *changed {
                    events.items_changed(ItemsChange {
                        items: vec![id],
                        places: item_state.places(),
                        device: Some(device),
                        hidden: item_state.sensitive,
                    });
                }
            },
        )
        .await?;
    Ok(Json(tags))
}

/// Sets and clears fields of an item, built-in and custom, each named by its key, all or
/// none: `clear` first, then `set`. The built-in keys that may be edited are `title`,
/// `description`, `artist`, `source`, `rating` and `date`. A key may appear once. An empty
/// string clears a text, title, description or artist value. A change that changes
/// something sets the item's changed date and is told to every event stream that may see
/// the item.
#[utoipa::path(
    patch,
    path = "/items/{id}/fields",
    operation_id = "change_item_fields",
    tag = "items",
    security(("device" = ["edit_items"])),
    params(("id" = ItemId, Path, description = "The item")),
    request_body = ItemFieldsChange,
    responses(
        (status = 204, description = "The item's fields are changed"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change_fields(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
    Body(change): Body<ItemFieldsChange>,
) -> Result<StatusCode, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    let may_triage = principal.can(Capability::Triage);
    state
        .write_and_publish(
            move |tx| {
                let item_state = items::state(tx, id, actor)?
                    .filter(|item| item.trashed_at.is_none() || may_triage)
                    .ok_or(fields::Error::NoSuchItem)?;
                let changed = fields::change_item(tx, id, &change, actor, may_triage)?;
                Ok::<_, fields::Error>((item_state, changed))
            },
            move |events, (item_state, changed)| {
                if *changed {
                    events.items_changed(ItemsChange {
                        items: vec![id],
                        places: item_state.places(),
                        device: Some(device),
                        hidden: item_state.sensitive,
                    });
                }
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes an item's state: puts it in the Inbox or takes it out, marks it sensitive or
/// not, moves it to the Trash or restores it. Every change given is made, or none. A
/// change that changes something is told to every event stream that may see the item.
#[utoipa::path(
    patch,
    path = "/items/{id}",
    operation_id = "change_item",
    tag = "items",
    security(("device" = ["triage"])),
    params(("id" = ItemId, Path, description = "The item")),
    request_body = ItemStateChange,
    responses(
        (status = 204, description = "The item is changed"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
    Body(change): Body<ItemStateChange>,
) -> Result<StatusCode, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    state
        .write_and_publish(
            move |tx| {
                // An item the actor does not see is not found, even when no change is asked.
                let before = items::state(tx, id, actor)?.ok_or(Error::NotFound)?;
                // Visibility is decided once, here: an item the caller marks sensitive stops
                // being visible to them, and the rest of their request still applies.
                let actor = Actor {
                    sees_sensitive: true,
                    ..actor
                };
                if let Some(inbox) = change.inbox {
                    items::set_inbox(tx, id, inbox, actor)?;
                }
                if let Some(sensitive) = change.sensitive {
                    items::set_sensitive(tx, id, sensitive, actor)?;
                }
                match change.trashed {
                    Some(true) => items::trash(tx, id, actor)?,
                    Some(false) => items::restore(tx, id, actor)?,
                    None => {}
                }
                let after = items::state(tx, id, actor)?.expect("the item was there at the start");
                Ok::<_, Error>((before, after))
            },
            move |events, (before, after)| {
                if before != after {
                    events.items_changed(ItemsChange {
                        items: vec![id],
                        places: places_of(before, after),
                        device: Some(device),
                        hidden: before.sensitive && after.sensitive,
                    });
                }
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The places an item was in before a change or is in after it, each once, in the order
/// All, the Inbox, the Trash.
fn places_of(before: &ItemState, after: &ItemState) -> Vec<hoard_api::Place> {
    use hoard_api::Place::{All, Inbox, Trash};
    let (before, after) = (before.places(), after.places());
    [All, Inbox, Trash]
        .into_iter()
        .filter(|place| before.contains(place) || after.contains(place))
        .collect()
}

impl From<items::Item> for Item {
    fn from(item: items::Item) -> Self {
        Item {
            id: item.id,
            kind: item.kind,
            page_count: item.page_count,
            title: item.title,
            description: item.description,
            artist: item.artist,
            source_url: item.source_url,
            rating: item.rating,
            content_at: item.content_at,
            inbox: item.inbox,
            sensitive: item.sensitive,
            trashed_at: item.trashed_at,
            added_at: item.added_at,
            added_by: item.added_by,
            changed_at: item.changed_at,
            changed_by: item.changed_by,
            tags: Vec::new(),
            collections: Vec::new(),
            fields: Vec::new(),
            pages: item
                .pages
                .into_iter()
                .map(|page| hoard_api::Page {
                    position: page.position,
                    versions: page
                        .versions
                        .into_iter()
                        .map(|version| hoard_api::Version {
                            id: version.id,
                            blob: version.blob.to_string(),
                            size: version.size,
                            is_default: version.is_default,
                            file_name: version.file_name,
                            media_type: version.media_type,
                            kind: version.kind,
                            width: version.width,
                            height: version.height,
                            duration_ms: version.duration_ms,
                        })
                        .collect(),
                })
                .collect(),
            attachments: item
                .attachments
                .into_iter()
                .map(|attachment| hoard_api::Attachment {
                    id: attachment.id,
                    role: attachment.role,
                    blob: attachment.blob.to_string(),
                    size: attachment.size,
                    file_name: attachment.file_name,
                    media_type: attachment.media_type,
                })
                .collect(),
        }
    }
}
