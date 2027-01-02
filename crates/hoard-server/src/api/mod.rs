//! The HTTP API: its routes, and the OpenAPI document built from the same declarations.
//!
//! Every endpoint is a handler annotated with `#[utoipa::path]` in its own module and
//! registered once in [`routes`], which is where both the router and the document come
//! from, so the two cannot disagree. Each declares what it requires of whoever asks,
//! which [`boundary`] enforces. docs/design/server.md says how to add one.

mod account;
pub mod boundary;
mod codes;
mod collections;
mod error;
mod events;
pub mod extract;
mod fields;
mod items;
mod media;
mod prove;
mod search;
mod server_info;
mod sharing;
mod tags;
mod trash;
pub mod tus;
mod uploads;
mod users;

use std::sync::Arc;

use crate::auth::StrangerKeys;
use crate::blobs::BlobStore;
use crate::db::Database;
use crate::events::Events;
use crate::network::Sharing;
use crate::thumbnails::Thumbnails;
use crate::uploads::Uploads;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{Method, Uri};
use hoard_api::{ErrorCode, SELECTION_BODY};
use tokio::sync::watch;
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::openapi::{ComponentsBuilder, InfoBuilder, OpenApi, OpenApiBuilder};
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;

use boundary::{Boundary, Requirements};
pub use error::ApiFailure;

/// Every path of the API starts with this.
pub const PREFIX: &str = "/api";

/// An OpenAPI schema marker for raw binary request and response payloads
/// (`{"type": "string", "format": "binary"}`).
pub(super) struct Binary;

impl utoipa::PartialSchema for Binary {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{KnownFormat, ObjectBuilder, SchemaFormat, SchemaType, Type};
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
            .into()
    }
}

impl utoipa::ToSchema for Binary {}

/// Counts detached handler tasks (commits, upload writes, deleting an item for good, and
/// `write_and_publish`) in flight so [`crate::Server::run_draining_for`] can wait for them
/// before closing the database (docs/design/server.md).
#[derive(Clone, Debug)]
pub struct InFlight {
    count: Arc<watch::Sender<usize>>,
    draining: Arc<watch::Sender<bool>>,
}

/// Decrements [`InFlight`] when dropped.
pub struct InFlightGuard {
    count: Arc<watch::Sender<usize>>,
}

impl InFlight {
    pub fn new() -> InFlight {
        InFlight {
            count: Arc::new(watch::Sender::new(0)),
            draining: Arc::new(watch::Sender::new(false)),
        }
    }

    /// Marks one detached task as in flight until the returned guard drops.
    pub fn enter(&self) -> InFlightGuard {
        self.count.send_modify(|count| *count += 1);
        InFlightGuard {
            count: self.count.clone(),
        }
    }

    /// How many detached tasks are currently in flight.
    pub fn count(&self) -> usize {
        *self.count.borrow()
    }

    /// Marks that shutdown has entered the in-flight drain phase.
    pub(crate) fn begin_drain(&self) {
        self.draining.send_replace(true);
    }

    /// Becomes true once shutdown has finished serving and entered the in-flight drain
    /// phase. For tests.
    #[doc(hidden)]
    pub fn draining(&self) -> watch::Receiver<bool> {
        self.draining.subscribe()
    }

    /// Waits until no detached task is in flight.
    pub async fn wait_empty(&self) {
        let mut rx = self.count.subscribe();
        let _ = rx.wait_for(|count| *count == 0).await;
    }
}

impl Default for InFlight {
    fn default() -> Self {
        InFlight::new()
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.count.send_modify(|count| *count -= 1);
    }
}

/// What every handler shares, taken with axum's `State<AppState>`.
#[derive(Clone, Debug)]
pub struct AppState {
    pub database: Database,
    pub blobs: BlobStore,
    /// The thumbnails made.
    pub thumbnails: Thumbnails,
    /// The uploads in progress.
    pub uploads: Uploads,
    /// The network listener.
    pub sharing: Sharing,
    /// The library's name, read when the server opened it.
    pub library_name: Arc<str>,
    /// The library's ID, from its database.
    pub library_id: Arc<str>,
    /// The keys `prove` answers with for devices the library does not know.
    pub strangers: StrangerKeys,
    /// The event hub, which handlers that change something publish to.
    pub events: Events,
    /// Detached tasks still running, drained before the database closes.
    pub in_flight: InFlight,
}

impl AppState {
    /// Runs `write`, then, if it committed, `publish` with what it returned, in a task of
    /// their own: a request dropped meanwhile (its client gone, or the drain's deadline
    /// passed) still has its committed change announced. A handler whose change is told
    /// to event streams writes with this.
    pub async fn write_and_publish<T, E, F, P>(&self, write: F, publish: P) -> Result<T, E>
    where
        F: FnOnce(&rusqlite::Transaction) -> Result<T, E> + Send + 'static,
        T: Send + 'static,
        E: From<crate::db::Error> + Send + 'static,
        P: FnOnce(&Events, &T) + Send + 'static,
    {
        let (database, events) = (self.database.clone(), self.events.clone());
        let guard = self.in_flight.enter();
        let task = tokio::spawn(async move {
            let _guard = guard;
            let value = database.write(write).await?;
            publish(&events, &value);
            Ok(value)
        });
        match task.await {
            Ok(result) => result,
            Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
            // Only a runtime that is shutting down cancels the task.
            Err(_) => Err(crate::db::closed().into()),
        }
    }
}

/// Every endpoint, with its OpenAPI entry, under [`PREFIX`].
fn routes() -> OpenApiRouter<AppState> {
    let api = OpenApiRouter::new()
        .routes(routes!(server_info::server_info))
        .routes(routes!(account::me))
        .routes(routes!(account::change_this_device))
        .routes(routes!(account::my_devices))
        .routes(routes!(account::revoke_my_device))
        .routes(routes!(users::list))
        .routes(routes!(users::change, users::remove))
        .routes(routes!(items::all))
        .routes(routes!(items::inbox))
        .routes(routes!(items::trash))
        .routes(routes!(items::commit))
        // The bodies that name a selection, or as many items, alone are larger than the
        // others.
        .routes(routes!(items::change_items).layer(DefaultBodyLimit::max(SELECTION_BODY)))
        .routes(routes!(items::summarise_items).layer(DefaultBodyLimit::max(SELECTION_BODY)))
        .routes(routes!(items::processing))
        .routes(routes!(items::get, items::change, trash::delete))
        .routes(routes!(items::add_pages))
        .routes(routes!(items::page_state))
        .routes(routes!(items::change_tags))
        .routes(routes!(items::change_fields))
        .routes(routes!(trash::empty))
        .routes(routes!(trash::delete_items).layer(DefaultBodyLimit::max(SELECTION_BODY)))
        .routes(routes!(media::file))
        .routes(routes!(media::thumbnail))
        .routes(routes!(fields::list, fields::define))
        .routes(routes!(fields::change, fields::remove))
        .routes(routes!(tags::list, tags::make))
        .routes(routes!(tags::move_tags).layer(DefaultBodyLimit::max(SELECTION_BODY)))
        .routes(routes!(tags::merge_tags))
        .routes(routes!(tags::delete_tags))
        .routes(routes!(tags::suggest))
        .routes(routes!(tags::get, tags::change, tags::remove))
        .routes(routes!(tags::items))
        .routes(routes!(search::search))
        .routes(routes!(collections::list, collections::make))
        .routes(routes!(collections::move_collections).layer(DefaultBodyLimit::max(SELECTION_BODY)))
        .routes(routes!(collections::delete_collections))
        .routes(routes!(
            collections::get,
            collections::change,
            collections::remove
        ))
        .routes(routes!(collections::items))
        .routes(routes!(collections::change_items).layer(DefaultBodyLimit::max(SELECTION_BODY)))
        .routes(routes!(users::devices_of))
        .routes(routes!(users::revoke_device))
        .routes(routes!(sharing::state, sharing::change))
        .routes(routes!(codes::invite))
        .routes(routes!(codes::for_device))
        .routes(routes!(codes::read))
        .routes(routes!(codes::use_code))
        .routes(routes!(codes::state, codes::withdraw))
        .routes(routes!(prove::prove))
        .routes(routes!(uploads::options, uploads::create))
        .routes(routes!(uploads::head, uploads::patch, uploads::remove))
        .routes(routes!(events::events));
    OpenApiRouter::with_openapi(document_base()).nest(PREFIX, api)
}

/// The router the server serves. Every operation passes the [`boundary`]; a request no route
/// takes gets the error shape too.
pub fn router(state: AppState) -> Router {
    serve(routes(), state)
}

/// `routes` behind the boundary, with the fallbacks.
fn serve(routes: OpenApiRouter<AppState>, state: AppState) -> Router {
    let (router, document) = routes.split_for_parts();
    let boundary = Boundary {
        requirements: Arc::new(Requirements::from_document(&document)),
        database: state.database.clone(),
    };
    router
        .route_layer(axum::middleware::from_fn_with_state(
            boundary,
            boundary::authenticate,
        ))
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(axum::middleware::from_fn(uploads::tus_resumable))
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
        .components(Some(
            ComponentsBuilder::new()
                .security_scheme(
                    boundary::SCHEME,
                    SecurityScheme::Http(
                        HttpBuilder::new()
                            .scheme(HttpAuthScheme::Bearer)
                            .description(Some(
                                "A paired device's token. Each operation's requirement names \
                                 the one capability it needs, or alternatives, of which \
                                 what is asked needs one; an empty requirement means \
                                 anyone may ask. A request over the local socket carries \
                                 no token: it is the library's owner on the local device.",
                            ))
                            .build(),
                    ),
                )
                .build(),
        ))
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
    fn every_operation_id_is_unique() {
        let document = document();
        let mut seen = std::collections::HashSet::new();
        for (path, item) in document["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                let id = operation["operationId"].as_str().unwrap_or_default();
                assert!(
                    seen.insert(id.to_owned()),
                    "{id} (at {method} {path}) is used twice"
                );
            }
        }
    }

    /// A handler whose annotation leaves out its requirement.
    #[utoipa::path(get, path = "/forgotten", responses((status = 200)))]
    async fn forgotten() -> &'static str {
        "served"
    }

    #[tokio::test]
    async fn an_operation_that_declares_no_requirement_is_refused_for_everyone() {
        use crate::auth::Peer;
        use axum::extract::ConnectInfo;
        use tower::ServiceExt;

        let scratch = crate::scratch::Scratch::new();
        let database = Database::open(&scratch.path().join("hoard.db")).unwrap();
        let routes = OpenApiRouter::new().routes(routes!(forgotten));
        let router = serve(
            OpenApiRouter::new().nest(PREFIX, routes),
            AppState {
                database: database.clone(),
                blobs: crate::blobs::BlobStore::open(scratch.path()).unwrap(),
                thumbnails: Thumbnails::open(scratch.path()).unwrap(),
                uploads: Uploads::open(scratch.path()).unwrap(),
                sharing: Sharing::new(0),
                library_name: "Test".into(),
                library_id: "00".repeat(16).into(),
                strangers: StrangerKeys::generate().unwrap(),
                events: Events::new(),
                in_flight: InFlight::new(),
            },
        );
        for peer in [Peer::Local, Peer::Network] {
            let mut request = axum::http::Request::get("/api/forgotten")
                .body(axum::body::Body::empty())
                .unwrap();
            request.extensions_mut().insert(ConnectInfo(peer));
            let response = router.clone().oneshot(request).await.unwrap();
            assert_eq!(
                response.status(),
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "{peer:?}"
            );
        }
        database.close().await;
    }

    #[tokio::test]
    async fn a_write_that_commits_is_published_even_if_its_request_is_dropped() {
        let scratch = crate::scratch::Scratch::new();
        let database = Database::open(&scratch.path().join("hoard.db")).unwrap();
        let state = AppState {
            database: database.clone(),
            blobs: crate::blobs::BlobStore::open(scratch.path()).unwrap(),
            thumbnails: Thumbnails::open(scratch.path()).unwrap(),
            events: Events::new(),
            uploads: Uploads::open(scratch.path()).unwrap(),
            sharing: Sharing::new(0),
            library_name: "Test".into(),
            library_id: "00".repeat(16).into(),
            strangers: StrangerKeys::generate().unwrap(),
            in_flight: InFlight::new(),
        };
        let mut subscription = state.events.subscribe(None);
        let (started, has_started) = std::sync::mpsc::channel();
        let (finish, may_finish) = std::sync::mpsc::channel::<()>();
        let mut request = Box::pin(state.write_and_publish(
            move |_| {
                started.send(()).unwrap();
                may_finish.recv().unwrap();
                Ok::<_, crate::db::Error>(())
            },
            |events, ()| events.accounts_changed(),
        ));
        let has_started = tokio::task::spawn_blocking(move || has_started.recv().unwrap());
        tokio::select! {
            _ = &mut request => panic!("the write finished before it could be dropped"),
            started = has_started => started.unwrap(),
        }
        // The client goes away while the write runs, which goes on once it is let.
        drop(request);
        finish.send(()).unwrap();
        let next = tokio::time::timeout(crate::scratch::HANG, subscription.next())
            .await
            .expect("the committed write was published");
        assert_eq!(next, Some(crate::events::Next::AccountsChanged));
        database.close().await;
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

    #[test]
    fn binary_bodies_use_string_format_binary_schema() {
        let document = document();
        let expected = serde_json::json!({"type": "string", "format": "binary"});
        let file = &document["paths"]["/api/items/{id}/files/{blob}"]["get"]["responses"];
        assert_eq!(
            file["200"]["content"]["application/octet-stream"]["schema"],
            expected
        );
        assert_eq!(
            file["206"]["content"]["application/octet-stream"]["schema"],
            expected
        );
        let thumbnail = &document["paths"]["/api/items/{id}/files/{blob}/thumbnails/{size}"]["get"]
            ["responses"];
        assert_eq!(
            thumbnail["200"]["content"]["image/avif"]["schema"],
            expected
        );
        assert_eq!(
            thumbnail["206"]["content"]["image/avif"]["schema"],
            expected
        );
        let upload = &document["paths"]["/api/uploads/{id}"]["patch"]["requestBody"];
        assert_eq!(
            upload["content"]["application/offset+octet-stream"]["schema"],
            expected
        );
    }
}
