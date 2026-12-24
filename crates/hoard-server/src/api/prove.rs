//! `POST /api/prove`: how a device knows its library before it sends its token
//! (docs/design/auth.md, "Proving the library").

use axum::Json;
use axum::extract::State;
use hoard_api::{ApiError, ErrorCode, Proof, ProveRequest};

use super::extract::Body;
use super::{ApiFailure, AppState};
use crate::accounts::devices;
use crate::auth::{self, Challenge};

/// Proves to a paired device that this is its library, by a hash keyed with the hash of
/// the device's token, which is not sent. No credential is needed. A device the library
/// does not know gets an answer of the same shape that matches for no one.
#[utoipa::path(
    post,
    path = "/prove",
    operation_id = "prove",
    tag = "pairing",
    security(()),
    request_body = ProveRequest,
    responses(
        (status = 200, description = "The library's ID and the proof", body = Proof),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn prove(
    State(state): State<AppState>,
    Body(request): Body<ProveRequest>,
) -> Result<Json<Proof>, ApiFailure> {
    let challenge = Challenge::parse(&request.challenge).ok_or_else(|| {
        ApiFailure::new(
            ErrorCode::InvalidRequest,
            "a challenge is 64 hexadecimal characters",
        )
    })?;
    let device = request.device;
    let known = state
        .database
        .read(move |connection| devices::token_hash(connection, device))
        .await?;
    // Nothing else tells the two apart: not the status, the shape or the log.
    let key = known.unwrap_or_else(|| state.strangers.key(device));
    Ok(Json(Proof {
        library_id: state.library_id.to_string(),
        proof: auth::proof(&key, &challenge),
    }))
}
