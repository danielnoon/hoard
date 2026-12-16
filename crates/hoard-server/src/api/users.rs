//! Managing users and any user's devices: an admin's.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{ApiError, Device, User, UserChange};

use super::extract::{Body, Params};
use super::{ApiFailure, AppState};
use crate::accounts::{Error, devices, users};
use crate::auth::Principal;

/// Every user, the owner first and then in the order they were added.
#[utoipa::path(
    get,
    path = "/users",
    tag = "users",
    security(("device" = ["administer"])),
    responses(
        (status = 200, description = "Every user", body = Vec<User>),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<Vec<User>>, ApiFailure> {
    Ok(Json(state.database.read(users::list).await?))
}

/// Renames a user, changes their role, or grants or withdraws the right to see sensitive
/// items. The owner's role cannot change.
#[utoipa::path(
    patch,
    path = "/users/{id}",
    tag = "users",
    security(("device" = ["administer"])),
    params(("id" = i64, Path, description = "The user")),
    request_body = UserChange,
    responses(
        (status = 200, description = "The user as they are now", body = User),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<i64>,
    Body(change): Body<UserChange>,
) -> Result<Json<User>, ApiFailure> {
    let device = Some(principal.device.id);
    let user = state
        .write_and_publish(
            move |tx| users::change(tx, id, &change),
            move |events, _| {
                events.accounts_changed();
                events.me_changed(id, device);
            },
        )
        .await?;
    Ok(Json(user))
}

/// Removes a user and every device of theirs. The owner cannot be removed.
#[utoipa::path(
    delete,
    path = "/users/{id}",
    tag = "users",
    security(("device" = ["administer"])),
    params(("id" = i64, Path, description = "The user")),
    responses(
        (status = 204, description = "The user is removed"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn remove(
    State(state): State<AppState>,
    Params(id): Params<i64>,
) -> Result<StatusCode, ApiFailure> {
    state
        .write_and_publish(
            move |tx| users::remove(tx, id),
            |events, _| events.accounts_changed(),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A user's devices, the local one first and then in the order they were paired.
#[utoipa::path(
    get,
    path = "/users/{id}/devices",
    tag = "users",
    security(("device" = ["administer"])),
    params(("id" = i64, Path, description = "The user")),
    responses(
        (status = 200, description = "The user's devices", body = Vec<Device>),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn devices_of(
    State(state): State<AppState>,
    Params(id): Params<i64>,
) -> Result<Json<Vec<Device>>, ApiFailure> {
    let list = state
        .database
        .read(move |connection| {
            users::find(connection, id)?.ok_or(Error::NotFound)?;
            Ok::<_, Error>(devices::list(connection, id)?)
        })
        .await?;
    Ok(Json(list))
}

/// Revokes any user's device; its token is refused from then on. The local device
/// cannot be revoked.
#[utoipa::path(
    delete,
    path = "/users/{id}/devices/{device}",
    tag = "users",
    security(("device" = ["administer"])),
    params(
        ("id" = i64, Path, description = "The user"),
        ("device" = i64, Path, description = "The user's device"),
    ),
    responses(
        (status = 204, description = "The device is revoked"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn revoke_device(
    State(state): State<AppState>,
    Params((id, device)): Params<(i64, i64)>,
) -> Result<StatusCode, ApiFailure> {
    state
        .write_and_publish(
            move |tx| devices::revoke(tx, id, device),
            |events, _| events.accounts_changed(),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
