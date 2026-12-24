//! `GET /api/server-info`: which API and which build this server speaks.

use axum::Json;
use axum::extract::State;
use hoard_api::{API_VERSION, ApiError, ServerInfo};

use super::AppState;

/// Which API version and server build this is, and the library's name and ID.
///
/// A client compares `api_version` with its own to tell the user whether the app or the
/// server needs updating. Anyone may ask, before pairing too.
#[utoipa::path(
    get,
    path = "/server-info",
    tag = "server",
    security(()),
    responses(
        (status = 200, description = "The server's versions and its library", body = ServerInfo),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn server_info(State(state): State<AppState>) -> Json<ServerInfo> {
    Json(ServerInfo {
        api_version: API_VERSION,
        server_version: env!("CARGO_PKG_VERSION").to_owned(),
        library_name: state.library_name.to_string(),
        library_id: state.library_id.to_string(),
    })
}
