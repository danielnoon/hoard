//! `GET /api/server-info`: which API and which build this server speaks.

use axum::Json;
use hoard_api::{API_VERSION, ApiError, ServerInfo};

/// Which API version and server build this is.
///
/// A client compares `api_version` with its own to tell the user whether the app or the
/// server needs updating. Anyone may ask, before pairing too.
#[utoipa::path(
    get,
    path = "/server-info",
    tag = "server",
    security(()),
    responses(
        (status = 200, description = "The server's versions", body = ServerInfo),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn server_info() -> Json<ServerInfo> {
    Json(ServerInfo {
        api_version: API_VERSION,
        server_version: env!("CARGO_PKG_VERSION").to_owned(),
    })
}
