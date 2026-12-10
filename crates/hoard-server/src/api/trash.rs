//! The Trash: emptying it (docs/design/server.md, "Trash"). Its grid is in `api::items`.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{ApiError, TrashEmptying};

use super::{ApiFailure, AppState};
use crate::auth::Principal;
use crate::jobs;
use crate::purge::Purge;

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
            };
            jobs::enqueue(tx, &job)
        })
        .await?;
    Ok((StatusCode::ACCEPTED, Json(TrashEmptying { job })))
}
