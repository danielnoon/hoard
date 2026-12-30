//! The Trash: emptying it, deleting a selection of it and deleting one item in it for good
//! (docs/design/server.md, "Trash"). Its grid is in `api::items`.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{
    ApiError, ErrorCode, ItemId, ItemsDeletion, Place, Selection, TrashEmptying, Within,
};
use rusqlite::{Transaction, params_from_iter};

use super::extract::{Body, Params};
use super::{ApiFailure, AppState};
use crate::auth::Principal;
use crate::items::Actor;
use crate::items::selection::{self, Resolved};
use crate::jobs::{self, JobId};
use crate::purge::{self, Purge};
use crate::search::compile::bind;

/// Empties the Trash: every item trashed up to now is deleted for good, with its pages,
/// versions, attachments, tags, collection memberships and field values, and so are the
/// files nothing else refers to. A `purge` job does it, in batches, each announced on the
/// event stream; this enqueues it and answers its ID. An item restored before the job
/// reaches it is kept, and so is one trashed after this request's millisecond (one
/// trashed later in that same millisecond, or under a wall clock stepped back, is purged).
#[utoipa::path(
    post,
    path = "/trash/empty",
    operation_id = "empty_trash",
    tag = "items",
    security(("device" = ["empty_trash"])),
    responses(
        (status = 202, description = "The job that empties the Trash is enqueued", body = TrashEmptying),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn empty(
    State(state): State<AppState>,
    principal: Principal,
) -> Result<(StatusCode, Json<TrashEmptying>), ApiFailure> {
    let device = principal.device.id;
    let job = state
        .database
        .write(move |tx| {
            // Read inside the write, which comes after every write before it: an item
            // trashed by one of those is trashed by this time.
            let job = Purge {
                until: crate::accounts::now(),
                device: Some(device),
                named: false,
            };
            jobs::enqueue(tx, &job)
        })
        .await?;
    Ok((StatusCode::ACCEPTED, Json(TrashEmptying { job })))
}

/// Deletes a selection of the Trash for good, as emptying it does: a `purge` job, which
/// this enqueues and answers the ID of, deletes in batches the items of the selection that
/// are in the Trash now and that the caller sees. `all` is taken of the Trash only. An item
/// restored before the job reaches it is kept, and so is one restored and trashed again
/// after this request. A named item that is not in the Trash, or one the caller does not
/// see, is passed over, and the answer does not say so.
#[utoipa::path(
    post,
    path = "/trash/delete",
    operation_id = "delete_items",
    tag = "items",
    security(("device" = ["empty_trash"])),
    request_body = ItemsDeletion,
    responses(
        (status = 202, description = "The job that deletes the selection is enqueued", body = TrashEmptying),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn delete_items(
    State(state): State<AppState>,
    principal: Principal,
    Body(body): Body<ItemsDeletion>,
) -> Result<(StatusCode, Json<TrashEmptying>), ApiFailure> {
    let trash = Within::Place {
        place: Place::Trash,
    };
    if matches!(&body.of, Selection::All(all) if all.r#in != trash) {
        return Err(ApiFailure::new(
            ErrorCode::InvalidRequest,
            "only items in the Trash are deleted, so everything is everything in the Trash",
        ));
    }
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    let job = state
        .database
        .write(move |tx| {
            let resolved = selection::resolve(tx, &body.of, actor, true)?;
            let job = Purge {
                until: crate::accounts::now(),
                device: Some(device),
                named: true,
            };
            let job = jobs::enqueue(tx, &job)?;
            name(tx, job, resolved)?;
            Ok::<_, selection::Error>(job)
        })
        .await?;
    Ok((StatusCode::ACCEPTED, Json(TrashEmptying { job })))
}

/// Names for `job` the items of the selection that are in the Trash.
fn name(tx: &Transaction, job: JobId, selection: Resolved) -> rusqlite::Result<()> {
    let Resolved {
        condition,
        mut parameters,
    } = selection;
    let job = bind(&mut parameters, job.into());
    let sql = format!(
        "INSERT INTO purge_items (job_id, item_id) \
         SELECT {job}, items.id FROM items WHERE {condition} AND items.trashed_at IS NOT NULL"
    );
    tx.execute(&sql, params_from_iter(&parameters))?;
    Ok(())
}

/// Deletes for good one item that is in the Trash, with its pages, versions, attachments,
/// tags, collection memberships and field values, and the files nothing else refers to,
/// which are gone when this answers. An item that is not in the Trash is `not_trashed`,
/// and nothing is deleted; an ID that is no item, or a sensitive item for a caller who
/// does not see sensitive items, is `not_found`. The deletion is announced on the event
/// stream, and finishes even if the request is dropped.
#[utoipa::path(
    delete,
    path = "/items/{id}",
    operation_id = "delete_item",
    tag = "items",
    security(("device" = ["empty_trash"])),
    params(("id" = ItemId, Path, description = "The item")),
    responses(
        (status = 204, description = "The item is deleted for good"),
        (status = 409, description = "`not_trashed`: the item is not in the Trash", body = ApiError),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<ItemId>,
) -> Result<StatusCode, ApiFailure> {
    let actor = Actor::from(&principal);
    let device = principal.device.id;
    // In a tracked task of its own, so that a request dropped meanwhile still removes the
    // files and announces the item, and shutdown waits for it before closing the database.
    let guard = state.in_flight.enter();
    let task = tokio::spawn(async move {
        let _guard = guard;
        purge::delete_for_good(
            &state.database,
            &state.blobs,
            &state.thumbnails,
            &state.events,
            Some(device),
            move |tx| purge::one(tx, id, actor),
        )
        .await
    });
    match task.await {
        // A file that could not be removed is logged and left to reconcile.
        Ok(deleted) => deleted
            .map(|_| StatusCode::NO_CONTENT)
            .map_err(ApiFailure::from),
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        // Only a runtime that is shutting down cancels the task.
        Err(_) => Err(crate::db::closed().into()),
    }
}
