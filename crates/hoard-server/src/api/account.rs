//! What everyone may do with their own account: see who they are, name this device and
//! turn sensitive items on or off for it, list and revoke their own devices.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{ApiError, Device, DeviceChange, Me};

use super::extract::{Body, Params};
use super::{ApiFailure, AppState};
use crate::accounts::devices;
use crate::auth::{Principal, capabilities};

/// Who is asking, from which device, what they may do, and where the server can be
/// reached.
#[utoipa::path(
    get,
    path = "/me",
    tag = "account",
    security(("device" = ["own_account"])),
    responses(
        (status = 200, description = "Who is asking", body = Me),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn me(State(state): State<AppState>, principal: Principal) -> Json<Me> {
    let sees_sensitive = principal.sees_sensitive();
    Json(Me {
        capabilities: capabilities(principal.user.role).to_vec(),
        sees_sensitive,
        addresses: state.sharing.state().addresses,
        user: principal.user,
        device: principal.device,
    })
}

/// Renames the device making the request, or turns sensitive items on or off for it.
/// They show only if an admin has also granted the user the right.
#[utoipa::path(
    patch,
    path = "/me/device",
    tag = "account",
    security(("device" = ["own_account"])),
    request_body = DeviceChange,
    responses(
        (status = 200, description = "The device as it is now", body = Device),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change_this_device(
    State(state): State<AppState>,
    principal: Principal,
    Body(change): Body<DeviceChange>,
) -> Result<Json<Device>, ApiFailure> {
    let device = principal.device.id;
    let user = principal.user.id;
    let device = state
        .write_and_publish(
            move |tx| devices::change(tx, device, &change),
            move |events, _| {
                events.accounts_changed();
                events.me_changed(user, Some(device));
            },
        )
        .await?;
    Ok(Json(device))
}

/// The devices of the user asking, the local one first and then in the order they were
/// paired.
#[utoipa::path(
    get,
    path = "/devices",
    tag = "account",
    security(("device" = ["own_account"])),
    responses(
        (status = 200, description = "The user's devices", body = Vec<Device>),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn my_devices(
    State(state): State<AppState>,
    principal: Principal,
) -> Result<Json<Vec<Device>>, ApiFailure> {
    let user = principal.user.id;
    let list = state
        .database
        .read(move |connection| devices::list(connection, user))
        .await?;
    Ok(Json(list))
}

/// Revokes one of the asking user's devices, the one asking included; its token is
/// refused from then on. Another user's device is not found; the local device cannot be
/// revoked.
#[utoipa::path(
    delete,
    path = "/devices/{id}",
    tag = "account",
    security(("device" = ["own_account"])),
    params(("id" = i64, Path, description = "The device")),
    responses(
        (status = 204, description = "The device is revoked"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn revoke_my_device(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<i64>,
) -> Result<StatusCode, ApiFailure> {
    let user = principal.user.id;
    state
        .write_and_publish(
            move |tx| devices::revoke(tx, user, id),
            |events, _| events.accounts_changed(),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
