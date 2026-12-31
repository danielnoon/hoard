//! Tags: the tree, one tag, its aliases, and the grid of the items that carry it.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{
    ApiError, GridAnswer, GridQuery, NewTag, Tag, TagChange, TagId, TagRange, TagSuggestion,
    TagSuggestionsQuery, TagsDelete, TagsMerge, TagsMove, TagsMoved, TagsQuery,
};

use super::extract::{Body, Params, Query};
use super::items::range;
use super::{ApiFailure, AppState};
use crate::accounts::now;
use crate::auth::Principal;
use crate::items::Actor;
use crate::items::grid::Place;
use crate::tags::{self, ChildrenRequest, Error};

/// A range of the top-level tags, with `parent` of that tag's children, or with `text` of
/// the tags anywhere that match it, ordered by lowercase name, each with its aliases and
/// item count; one matched by `text` with its path, and the alias that matched when its
/// name did not. The first range answers `until`,
/// which every later range sends back: tags made after it are left out of the range and
/// the total, so positions hold still while the list is scrolled.
#[utoipa::path(
    get,
    path = "/tags",
    operation_id = "list_tags",
    tag = "tags",
    security(("device" = ["view"])),
    params(TagsQuery),
    responses(
        (status = 200, description = "The range", body = TagRange),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<TagsQuery>,
) -> Result<Json<TagRange>, ApiFailure> {
    let actor = Actor::from(&principal);
    let request = ChildrenRequest {
        parent: query.parent,
        offset: query.offset,
        limit: query.limit,
        until: query.until,
    };
    if query.text.is_some() && query.parent.is_some() {
        return Err(Error::Invalid("`text` and `parent` do not go together".into()).into());
    }
    let text = query.text;
    let range = state
        .database
        .read(move |connection| match &text {
            Some(text) => tags::text_range(
                connection,
                text,
                request.offset,
                request.limit,
                request.until,
                actor,
            ),
            None => tags::children(connection, &request, actor),
        })
        .await?;
    Ok(Json(range))
}

/// Tags that complete the text typed: each tag whose name or an alias, or any word in one,
/// starts with it, ignoring case. Best first: an exact name, then a start of the name
/// before a start of a later word, a name before an alias, then by item count and name.
/// One entry per tag, with its parent, item count and the matched run in the name or alias
/// matched. Blank text answers an empty list.
#[utoipa::path(
    get,
    path = "/tags/suggestions",
    operation_id = "suggest_tags",
    tag = "tags",
    security(("device" = ["view"])),
    params(TagSuggestionsQuery),
    responses(
        (status = 200, description = "The tags, best first", body = Vec<TagSuggestion>),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn suggest(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<TagSuggestionsQuery>,
) -> Result<Json<Vec<TagSuggestion>>, ApiFailure> {
    let actor = Actor::from(&principal);
    let found = state
        .database
        .read(move |connection| tags::suggestions(connection, &query.text, query.limit, actor))
        .await?;
    Ok(Json(found))
}

/// Makes a tag at the root, or under a parent.
#[utoipa::path(
    post,
    path = "/tags",
    operation_id = "make_tag",
    tag = "tags",
    security(("device" = ["create_tags_and_collections"])),
    request_body = NewTag,
    responses(
        (status = 201, description = "The tag", body = Tag),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn make(
    State(state): State<AppState>,
    principal: Principal,
    Body(new): Body<NewTag>,
) -> Result<(StatusCode, Json<Tag>), ApiFailure> {
    let actor = Actor::from(&principal);
    let device = Some(principal.device.id);
    let tag = state
        .write_and_publish(
            move |tx| {
                let id = tags::create(tx, &new.name, new.parent, now())?;
                tags::find(tx, id, actor)?.ok_or(Error::NotFound)
            },
            move |events, _| events.tags_changed(device),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(tag)))
}

/// One tag with its aliases, parent, path from the root and item count.
#[utoipa::path(
    get,
    path = "/tags/{id}",
    operation_id = "get_tag",
    tag = "tags",
    security(("device" = ["view"])),
    params(("id" = TagId, Path, description = "The tag")),
    responses(
        (status = 200, description = "The tag", body = Tag),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<TagId>,
) -> Result<Json<Tag>, ApiFailure> {
    let actor = Actor::from(&principal);
    let tag = state
        .database
        .read(move |connection| tags::find(connection, id, actor))
        .await?
        .ok_or(Error::NotFound)?;
    Ok(Json(tag))
}

/// Renames a tag, moves it, and adds and removes its aliases, all or none. Aliases are
/// removed, then the name changes, then aliases are added, then the tag moves.
#[utoipa::path(
    patch,
    path = "/tags/{id}",
    operation_id = "change_tag",
    tag = "tags",
    security(("device" = ["manage_tags"])),
    params(("id" = TagId, Path, description = "The tag")),
    request_body = TagChange,
    responses(
        (status = 200, description = "The tag", body = Tag),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<TagId>,
    Body(change): Body<TagChange>,
) -> Result<Json<Tag>, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = Some(principal.device.id);
    let (tag, _) = state
        .write_and_publish(
            move |tx| {
                let rewrote = tags::change(tx, id, &change)?;
                let tag = tags::find(tx, id, actor)?.ok_or(Error::NotFound)?;
                Ok::<_, Error>((tag, rewrote))
            },
            move |events, (_, rewrote)| {
                events.tags_changed(device);
                if *rewrote {
                    events.collections_changed(device);
                }
            },
        )
        .await?;
    Ok(Json(tag))
}

/// Moves several tags under a tag, or to the root, all or none, or puts back with
/// `restore` those an earlier answer named.
#[utoipa::path(
    patch,
    path = "/tags",
    operation_id = "move_tags",
    tag = "tags",
    security(("device" = ["manage_tags"])),
    request_body = TagsMove,
    responses(
        (status = 200, description = "Where the tags moved were", body = TagsMoved),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn move_tags(
    State(state): State<AppState>,
    principal: Principal,
    Body(request): Body<TagsMove>,
) -> Result<Json<TagsMoved>, ApiFailure> {
    let device = Some(principal.device.id);
    let moved = state
        .write_and_publish(
            move |tx| tags::arrange(tx, &request).map(|was| TagsMoved { was }),
            move |events, moved: &TagsMoved| {
                if !moved.was.is_empty() {
                    events.tags_changed(device);
                }
            },
        )
        .await
        .map_err(|error: Error| ApiFailure::from(error))?;
    Ok(Json(moved))
}

/// Merges tags into another in one write. The items that carry one carry `into` instead,
/// its name and aliases become aliases of `into`, its children go under `into`, and it is
/// gone. There is no undo.
#[utoipa::path(
    post,
    path = "/tags/merge",
    operation_id = "merge_tags",
    tag = "tags",
    security(("device" = ["manage_tags"])),
    request_body = TagsMerge,
    responses(
        (status = 200, description = "The tag merged into", body = Tag),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn merge_tags(
    State(state): State<AppState>,
    principal: Principal,
    Body(request): Body<TagsMerge>,
) -> Result<Json<Tag>, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    let (tag, _) = state
        .write_and_publish(
            move |tx| {
                let merged = tags::merge(tx, &request, actor)?;
                let tag = tags::find(tx, request.into, actor)?.ok_or(Error::NotFound)?;
                Ok::<_, Error>((tag, merged))
            },
            move |events, (_, merged)| {
                if let Some(changed) = merged {
                    events.tags_changed(Some(device));
                    for notice in changed.notices(device) {
                        events.items_changed(notice);
                    }
                }
            },
        )
        .await?;
    Ok(Json(tag))
}

/// Deletes several tags in one write. Each is removed from every item, and its children
/// move to its nearest ancestor that is not deleted, or the root. An ID that is no tag is
/// passed over. With `if_unused`, nothing is deleted when one is in use.
#[utoipa::path(
    post,
    path = "/tags/delete",
    operation_id = "delete_tags",
    tag = "tags",
    security(("device" = ["manage_tags"])),
    request_body = TagsDelete,
    responses(
        (status = 204, description = "The tags are deleted"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn delete_tags(
    State(state): State<AppState>,
    principal: Principal,
    Body(request): Body<TagsDelete>,
) -> Result<StatusCode, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    state
        .write_and_publish(
            move |tx| tags::delete_many(tx, &request, actor),
            move |events, deleted| {
                if let Some(changed) = deleted {
                    events.tags_changed(Some(device));
                    for notice in changed.notices(device) {
                        events.items_changed(notice);
                    }
                }
            },
        )
        .await
        .map_err(|error: Error| ApiFailure::from(error))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a tag: it is removed from every item and its children move to its parent, or
/// to the root.
#[utoipa::path(
    delete,
    path = "/tags/{id}",
    operation_id = "delete_tag",
    tag = "tags",
    security(("device" = ["manage_tags"])),
    params(("id" = TagId, Path, description = "The tag")),
    responses(
        (status = 204, description = "The tag is deleted"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn remove(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<TagId>,
) -> Result<StatusCode, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    state
        .write_and_publish(
            move |tx| tags::delete(tx, id, actor),
            move |events, changed| {
                events.tags_changed(Some(device));
                for notice in changed.notices(device) {
                    events.items_changed(notice);
                }
            },
        )
        .await
        .map_err(|error: Error| ApiFailure::from(error))?;
    Ok(StatusCode::NO_CONTENT)
}

/// A range of the untrashed items carrying this tag itself, not the tags beneath it, in
/// any field sort or random, `added:desc` by default. See `/places/all/items` for the
/// snapshot.
#[utoipa::path(
    get,
    path = "/tags/{id}/items",
    operation_id = "list_tag_items",
    tag = "tags",
    security(("device" = ["view"])),
    params(("id" = TagId, Path, description = "The tag"), GridQuery),
    responses(
        (status = 200, description = "The range", body = GridAnswer),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn items(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<TagId>,
    Query(query): Query<GridQuery>,
) -> Result<Json<GridAnswer>, ApiFailure> {
    range(state, principal, Place::Tag(id), query).await
}
