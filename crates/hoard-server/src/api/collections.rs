//! Collections: the tree, one collection, its items and their order.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{
    ApiError, Capability, Collection, CollectionChange, CollectionId, CollectionItemsChange,
    CollectionItemsChanged, CollectionItemsQuery, CollectionRange, CollectionsDelete,
    CollectionsMove, CollectionsMoved, CollectionsQuery, GridAnswer, NewCollection, SELECTION_IDS,
    SearchScope,
};

use super::extract::{Body, Params, Query};
use super::items::parse_sort;
use super::{ApiFailure, AppState};
use crate::accounts::now;
use crate::auth::Principal;
use crate::collections::{self, ChildrenRequest, Error};
use crate::items::Actor;
use crate::items::grid::{GridRequest, Place as GridPlace, grid};
use crate::items::selection::Changed;
use crate::search::{self, SearchRequest};

/// A range of the top-level collections, or with `parent` of that collection's children,
/// in their manual order, each with its kind and item count. The first range answers
/// `until`, which every later range sends back: collections made after it are left out of
/// the range and the total, so positions hold still while the list is scrolled.
#[utoipa::path(
    get,
    path = "/collections",
    operation_id = "list_collections",
    tag = "collections",
    security(("device" = ["view"])),
    params(CollectionsQuery),
    responses(
        (status = 200, description = "The range", body = CollectionRange),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<CollectionsQuery>,
) -> Result<Json<CollectionRange>, ApiFailure> {
    let actor = Actor::from(&principal);
    let request = ChildrenRequest {
        parent: query.parent,
        offset: query.offset,
        limit: query.limit,
        until: query.until,
    };
    let range = state
        .database
        .read(move |connection| collections::children(connection, &request, actor))
        .await?;
    Ok(Json(range))
}

/// Makes a regular collection, or with `smart` a smart one holding a query and a sort,
/// at the end of those at the top level or inside a regular collection.
#[utoipa::path(
    post,
    path = "/collections",
    operation_id = "make_collection",
    tag = "collections",
    security(("device" = ["create_tags_and_collections"])),
    request_body = NewCollection,
    responses(
        (status = 201, description = "The collection", body = Collection),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn make(
    State(state): State<AppState>,
    principal: Principal,
    Body(new): Body<NewCollection>,
) -> Result<(StatusCode, Json<Collection>), ApiFailure> {
    let actor = Actor::from(&principal);
    let device = Some(principal.device.id);
    let collection = state
        .write_and_publish(
            move |tx| {
                let id = collections::create(tx, &new, now())?;
                collections::find(tx, id, actor)?.ok_or(Error::NotFound)
            },
            move |events, _| events.collections_changed(device),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(collection)))
}

/// Moves several collections into `parent`, or to the top level with null, in the order
/// given, before the sibling `before` or at the end; with `keep` in the order they have, and
/// then `to` may step them among their siblings. Or with `restore` alone puts collections
/// back where an earlier answer says they were. All or none. Answers `was`: where each
/// collection whose parent or position changed was.
#[utoipa::path(
    patch,
    path = "/collections",
    operation_id = "move_collections",
    tag = "collections",
    security(("device" = ["arrange_collections"])),
    request_body = CollectionsMove,
    responses(
        (status = 200, description = "Where the changed collections were", body = CollectionsMoved),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn move_collections(
    State(state): State<AppState>,
    principal: Principal,
    Body(request): Body<CollectionsMove>,
) -> Result<Json<CollectionsMoved>, ApiFailure> {
    let device = Some(principal.device.id);
    let moved = state
        .write_and_publish(
            move |tx| collections::arrange(tx, &request).map(|was| CollectionsMoved { was }),
            move |events, moved: &CollectionsMoved| {
                if !moved.was.is_empty() {
                    events.collections_changed(device);
                }
            },
        )
        .await
        .map_err(|error: Error| ApiFailure::from(error))?;
    Ok(Json(moved))
}

/// Deletes several collections, each with every collection beneath it, in one write. Their
/// items stay in the library and in any other collection. An ID that is no collection is
/// passed over.
#[utoipa::path(
    post,
    path = "/collections/delete",
    operation_id = "delete_collections",
    tag = "collections",
    security(("device" = ["arrange_collections"])),
    request_body = CollectionsDelete,
    responses(
        (status = 204, description = "The collections are deleted"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn delete_collections(
    State(state): State<AppState>,
    principal: Principal,
    Body(request): Body<CollectionsDelete>,
) -> Result<StatusCode, ApiFailure> {
    let device = Some(principal.device.id);
    state
        .write_and_publish(
            move |tx| collections::delete_many(tx, &request.collections),
            move |events, deleted| {
                if *deleted {
                    events.collections_changed(device);
                }
            },
        )
        .await
        .map_err(|error: Error| ApiFailure::from(error))?;
    Ok(StatusCode::NO_CONTENT)
}

/// One collection with its kind, parent, path from the top level and item count, and for a
/// smart one its query and sort.
#[utoipa::path(
    get,
    path = "/collections/{id}",
    operation_id = "get_collection",
    tag = "collections",
    security(("device" = ["view"])),
    params(("id" = CollectionId, Path, description = "The collection")),
    responses(
        (status = 200, description = "The collection", body = Collection),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<CollectionId>,
) -> Result<Json<Collection>, ApiFailure> {
    let actor = Actor::from(&principal);
    let collection = state
        .database
        .read(move |connection| collections::find(connection, id, actor))
        .await?
        .ok_or(Error::NotFound)?;
    Ok(Json(collection))
}

/// Renames a collection, moves it, reorders it among its siblings, and changes a smart
/// collection's query and sort, all or none. The name changes, then the collection moves
/// (to the end of its new siblings unless `before` says where), then the query and sort
/// change.
#[utoipa::path(
    patch,
    path = "/collections/{id}",
    operation_id = "change_collection",
    tag = "collections",
    security(("device" = ["arrange_collections"])),
    params(("id" = CollectionId, Path, description = "The collection")),
    request_body = CollectionChange,
    responses(
        (status = 200, description = "The collection", body = Collection),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<CollectionId>,
    Body(change): Body<CollectionChange>,
) -> Result<Json<Collection>, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = Some(principal.device.id);
    let collection = state
        .write_and_publish(
            move |tx| {
                collections::change(tx, id, &change)?;
                collections::find(tx, id, actor)?.ok_or(Error::NotFound)
            },
            move |events, _| events.collections_changed(device),
        )
        .await?;
    Ok(Json(collection))
}

/// Deletes a collection and every collection beneath it. Their items stay in the library
/// and in any other collection.
#[utoipa::path(
    delete,
    path = "/collections/{id}",
    operation_id = "delete_collection",
    tag = "collections",
    security(("device" = ["arrange_collections"])),
    params(("id" = CollectionId, Path, description = "The collection")),
    responses(
        (status = 204, description = "The collection is deleted"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn remove(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<CollectionId>,
) -> Result<StatusCode, ApiFailure> {
    let device = Some(principal.device.id);
    state
        .write_and_publish(
            move |tx| collections::delete(tx, id),
            move |events, _| events.collections_changed(device),
        )
        .await
        .map_err(|error: Error| ApiFailure::from(error))?;
    Ok(StatusCode::NO_CONTENT)
}

/// A range of a collection's items. For a regular collection, the untrashed items in it
/// itself, not the collections beneath it, in its own order (`collection`, the default)
/// or any field sort or random; in its own order the snapshot `until` is a position:
/// items filed after the first range are left out of the range and the total. For a
/// smart collection, its query's matches, as `/search` answers them over the whole
/// library, in its saved sort by default (`added:desc` when it has none or its field was
/// deleted) or any field sort or random, with its dates read at `utc_offset`; a query
/// that has mistakes now is `invalid_query`. See `/places/all/items` for the snapshot.
#[utoipa::path(
    get,
    path = "/collections/{id}/items",
    operation_id = "list_collection_items",
    tag = "collections",
    security(("device" = ["view"])),
    params(("id" = CollectionId, Path, description = "The collection"), CollectionItemsQuery),
    responses(
        (status = 200, description = "The range", body = GridAnswer),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn items(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<CollectionId>,
    Query(query): Query<CollectionItemsQuery>,
) -> Result<Json<GridAnswer>, ApiFailure> {
    let actor = Actor::from(&principal);
    let sort = parse_sort(query.sort)?;
    let range = state
        .database
        .read(move |connection| {
            if let Some((stored, saved_sort)) = collections::smart_query(connection, id)? {
                let request = SearchRequest {
                    query: stored.clone(),
                    scope: SearchScope::All,
                    utc_offset: query.utc_offset,
                    sort,
                    saved_sort,
                    offset: query.offset,
                    limit: query.limit,
                    until: query.until,
                    only: query.only,
                };
                let mut answer = search::search(connection, &request, actor)?;
                if let GridAnswer::Range(range) = &mut answer {
                    range.query = Some(stored);
                }
                return Ok::<_, ApiFailure>(answer);
            }
            let request = GridRequest {
                place: GridPlace::Collection(id),
                sort,
                offset: query.offset,
                limit: query.limit,
                until: query.until,
                only: query.only,
            };
            Ok(grid(connection, &request, actor)?)
        })
        .await?;
    Ok(Json(range))
}

/// Puts items in a regular collection and takes them out, and moves items within it, all
/// or none: `remove` first, then `add` at the end in the order given, then `move` before
/// another item or to the end, or with `keep` side by side in the order they have, there or
/// a step along. Adding an item already there or removing one that is not changes nothing.
/// An item the caller does not see is as no item. Adding and removing set the item's changed
/// date; moving does not. Answers what it did, each item with the position it had, which
/// `refile` of `PATCH /items` puts back; an item the caller does not see is not named. A
/// change is told to every event stream that may see the items.
#[utoipa::path(
    patch,
    path = "/collections/{id}/items",
    operation_id = "change_collection_items",
    tag = "collections",
    security(("device" = ["edit_items"])),
    params(("id" = CollectionId, Path, description = "The collection")),
    request_body = CollectionItemsChange,
    responses(
        (status = 200, description = "What was changed", body = CollectionItemsChanged),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change_items(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<CollectionId>,
    Body(change): Body<CollectionItemsChange>,
) -> Result<Json<CollectionItemsChanged>, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    let may_triage = principal.can(Capability::Triage);
    let changed = state
        .write_and_publish(
            move |tx| collections::change_items(tx, id, &change, actor, may_triage),
            move |events, changed| {
                let mut told = Changed::new(0);
                for (item, state) in &changed.touched {
                    told.add(*item, state, state);
                }
                for notice in told.notices(device) {
                    events.items_changed(notice);
                }
            },
        )
        .await
        .map_err(|error: Error| ApiFailure::from(error))?;
    Ok(Json(changed.answer(SELECTION_IDS)))
}
