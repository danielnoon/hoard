//! `GET` and `PUT /api/sharing`: the network listener, opened and closed by an admin.

use axum::Json;
use axum::extract::State;
use hoard_api::{ApiError, Sharing, SharingChange};

use super::extract::Body;
use super::{ApiFailure, AppState};
use crate::auth::Principal;

/// Whether the network listener is open, and the addresses it can be reached at,
/// Tailscale's first.
#[utoipa::path(
    get,
    path = "/sharing",
    operation_id = "sharing_state",
    tag = "server",
    security(("device" = ["administer"])),
    responses(
        (status = 200, description = "The network listener", body = Sharing),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn state(State(state): State<AppState>) -> Json<Sharing> {
    Json(state.sharing.state())
}

/// Opens or closes the network listener. Asking for the state it is in changes nothing.
/// Closing it answers over a connection to it too; the event streams it carried end at
/// once, its other connections finish, and new ones are refused. A change is announced to
/// every event stream as `sharing_changed`, once the listener has opened or closed.
#[utoipa::path(
    put,
    path = "/sharing",
    operation_id = "change_sharing",
    tag = "server",
    security(("device" = ["administer"])),
    request_body = SharingChange,
    responses(
        (status = 200, description = "The network listener as it is now", body = Sharing),
        (status = "default", description = "The request failed; `port_in_use` when another program has the port, `stopping` when the server is stopping", body = ApiError),
    ),
)]
pub async fn change(
    State(state): State<AppState>,
    principal: Principal,
    Body(change): Body<SharingChange>,
) -> Result<Json<Sharing>, ApiFailure> {
    let before = state.sharing.state().on;
    let sharing = if change.on {
        state.sharing.open().await?
    } else {
        state.sharing.close().await
    };
    if sharing.on != before {
        state.events.sharing_changed(Some(principal.device.id));
    }
    Ok(Json(sharing))
}
