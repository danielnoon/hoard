//! Search: a query run within a scope.

use axum::Json;
use axum::extract::State;
use hoard_api::{ApiError, GridAnswer, SearchQuery};

use super::extract::Query;
use super::items::parse_sort;
use super::{ApiFailure, AppState};
use crate::auth::Principal;
use crate::items::Actor;
use crate::search::{self, SearchRequest};

/// A range of the untrashed items in the scope that match the query `q`, in any field
/// sort or random, `added:desc` by default. An empty query matches every item in the scope. A query with mistakes is
/// `invalid_query`, whose error lists every one with its span and reason, in order of
/// position. The first range answers `until`, the newest added date among the matches,
/// which every later range sends back; see `/places/all/items`.
#[utoipa::path(
    get,
    path = "/search",
    tag = "search",
    security(("device" = ["view"])),
    params(SearchQuery),
    responses(
        (status = 200, description = "The range", body = GridAnswer),
        (status = "default", description = "The request failed; `invalid_query` lists the query's mistakes", body = ApiError),
    ),
)]
pub async fn search(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<SearchQuery>,
) -> Result<Json<GridAnswer>, ApiFailure> {
    let request = SearchRequest {
        query: query.q,
        scope: query.scope,
        utc_offset: query.utc_offset,
        sort: parse_sort(query.sort)?,
        saved_sort: None,
        offset: query.offset,
        limit: query.limit,
        until: query.until,
        only: query.only,
    };
    let actor = Actor::from(&principal);
    let range = state
        .database
        .read(move |connection| search::search(connection, &request, actor))
        .await?;
    Ok(Json(range))
}
