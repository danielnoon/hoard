//! The HTTP API: its routes, and the OpenAPI document built from the same declarations.
//!
//! Every endpoint is a handler annotated with `#[utoipa::path]` in its own module and
//! registered once in [`routes`], which is where both the router and the document come
//! from, so the two cannot disagree. docs/design/server.md says how to add one.

mod error;
mod server_info;

use crate::blobs::BlobStore;
use crate::db::Database;
use axum::Router;
use axum::http::{Method, Uri};
use hoard_api::ErrorCode;
use utoipa::openapi::{InfoBuilder, OpenApi, OpenApiBuilder};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub use error::ApiFailure;

/// Every path of the API starts with this.
pub const PREFIX: &str = "/api";

/// What every handler shares, taken with axum's `State<AppState>`.
#[derive(Clone, Debug)]
pub struct AppState {
    pub database: Database,
    pub blobs: BlobStore,
}

/// Every endpoint, with its OpenAPI entry, under [`PREFIX`].
fn routes() -> OpenApiRouter<AppState> {
    let api = OpenApiRouter::new().routes(routes!(server_info::server_info));
    OpenApiRouter::with_openapi(document_base()).nest(PREFIX, api)
}

/// The router the server serves. A request no route takes gets the error shape too.
pub fn router(state: AppState) -> Router {
    routes()
        .split_for_parts()
        .0
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .with_state(state)
}

async fn not_found(uri: Uri) -> ApiFailure {
    ApiFailure::new(ErrorCode::NotFound, format!("nothing is at {}", uri.path()))
}

async fn method_not_allowed(method: Method, uri: Uri) -> ApiFailure {
    ApiFailure::new(
        ErrorCode::MethodNotAllowed,
        format!("{} does not take {method}", uri.path()),
    )
}

/// The OpenAPI document, as checked in at `crates/hoard-api/openapi.json`.
pub fn openapi() -> OpenApi {
    routes().split_for_parts().1
}

fn document_base() -> OpenApi {
    OpenApiBuilder::new()
        .info(
            InfoBuilder::new()
                .title("Hoard")
                .version(hoard_api::API_VERSION.to_string())
                .description(Some(
                    "The Hoard server's HTTP API. Generated from the `hoard-api` and \
                     `hoard-server` crates by `cargo xtask openapi`; do not edit.",
                ))
                .build(),
        )
        .build()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn document() -> Value {
        serde_json::to_value(openapi()).unwrap()
    }

    #[test]
    fn every_path_is_under_the_prefix() {
        let document = document();
        let paths = document["paths"].as_object().unwrap();
        assert!(paths.contains_key("/api/server-info"), "{paths:?}");
        for path in paths.keys() {
            assert!(path.starts_with("/api/"), "{path}");
        }
    }

    /// The pattern every endpoint follows: whatever else it answers, its failures are in
    /// the one error shape, declared as the operation's `default` response.
    #[test]
    fn every_operation_declares_the_error_shape_as_its_default_response() {
        let document = document();
        let mut operations = 0;
        for (path, item) in document["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                operations += 1;
                let schema = &operation["responses"]["default"]["content"]["application/json"]["schema"]
                    ["$ref"];
                assert_eq!(
                    schema, "#/components/schemas/ApiError",
                    "{method} {path} declares no default response with the error shape"
                );
            }
        }
        assert!(operations > 0);
    }

    #[test]
    fn unknown_is_not_among_the_documented_codes() {
        let document = document();
        let codes = &document["components"]["schemas"]["ErrorCode"]["enum"];
        assert!(
            codes.as_array().unwrap().contains(&"not_found".into()),
            "{codes}"
        );
        assert!(
            !codes.as_array().unwrap().contains(&"unknown".into()),
            "{codes}"
        );
    }
}
