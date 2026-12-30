//! The boundary: each request becomes a [`Principal`] here, and is checked here against
//! the capability its operation declares (docs/design/auth.md, server.md).
//!
//! An operation declares what it requires in its `#[utoipa::path]` annotation, as its
//! OpenAPI security requirement, which is the one place it is written:
//!
//! - `security(("device" = ["edit_items"]))`: whoever asks needs that capability;
//! - `security(("device" = ["triage"]), ("device" = ["edit_items"]))`: whoever asks needs
//!   one of them, and the handler checks the one that what was asked needs;
//! - `security(())`: anyone may ask, with no credential, and no principal is made.
//!
//! The requirements are read from the same route list that builds the router and the
//! document, so what is enforced is what is documented. An operation that declares
//! none of these, or declares something else, is refused for everyone, and a test fails for it.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{ConnectInfo, FromRequestParts, MatchedPath, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hoard_api::{Capability, ErrorCode};
use serde_json::Value;
use utoipa::openapi::OpenApi;

use super::ApiFailure;
use crate::accounts::{self, devices};
use crate::auth::{Peer, Principal, Token};
use crate::db::Database;

/// The name of the security scheme operations name in their requirement.
pub const SCHEME: &str = "device";

/// The methods an OpenAPI path item names operations by.
const OPERATION_METHODS: [Method; 8] = [
    Method::GET,
    Method::PUT,
    Method::POST,
    Method::DELETE,
    Method::OPTIONS,
    Method::HEAD,
    Method::PATCH,
    Method::TRACE,
];

/// What an operation requires of whoever asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Requirement {
    /// Anyone may ask.
    Public,
    /// Whoever asks needs this capability.
    Capability(Capability),
    /// Whoever asks needs at least one of these capabilities, and the handler checks which.
    AnyOf(Vec<Capability>),
}

/// Every operation's requirement, by method and path as the document writes them. An
/// operation whose declaration is missing or not understood maps to why.
#[derive(Debug)]
pub struct Requirements {
    operations: HashMap<(Method, String), Result<Requirement, String>>,
}

impl Requirements {
    /// Reads each operation's security requirement from the API's document.
    pub fn from_document(document: &OpenApi) -> Requirements {
        let document = serde_json::to_value(document).expect("the document serializes");
        let mut operations = HashMap::new();
        let paths = document["paths"].as_object().cloned().unwrap_or_default();
        for (path, item) in paths {
            for (method, operation) in item.as_object().into_iter().flatten() {
                // A path item also holds keys that are not methods, such as `parameters`.
                let Some(method) = OPERATION_METHODS
                    .iter()
                    .find(|known| known.as_str().eq_ignore_ascii_case(method))
                else {
                    continue;
                };
                let method = method.clone();
                operations.insert((method, path.clone()), requirement(&operation["security"]));
            }
        }
        Requirements { operations }
    }

    /// What the operation at `path` (as the router matched it) with `method` requires.
    /// HEAD requires what its own operation declares, or else what GET's does, which
    /// answers it.
    pub fn of(&self, method: &Method, path: &str) -> Result<Requirement, String> {
        let own = self.operations.get(&(method.clone(), path.to_owned()));
        let declared = match own {
            None if method == Method::HEAD => self.operations.get(&(Method::GET, path.to_owned())),
            declared => declared,
        };
        declared
            .cloned()
            .unwrap_or_else(|| Err("it is not in the API's document".into()))
    }

    /// Every operation and its requirement, for tests to go through.
    pub fn iter(&self) -> impl Iterator<Item = (&(Method, String), &Result<Requirement, String>)> {
        self.operations.iter()
    }
}

/// Reads one operation's `security` list: `[{}]`, `[{"device": [capability]}]` naming one
/// capability this build knows, or several of the latter, which are alternatives.
fn requirement(security: &Value) -> Result<Requirement, String> {
    let Some(list) = security.as_array() else {
        return Err("it declares no security requirement".into());
    };
    match list.as_slice() {
        [] => Err("it declares no requirement".into()),
        [only] if only.as_object().is_some_and(|only| only.is_empty()) => Ok(Requirement::Public),
        [only] => capability(only).map(Requirement::Capability),
        several => several
            .iter()
            .map(capability)
            .collect::<Result<_, _>>()
            .map(Requirement::AnyOf),
    }
}

/// The one capability `requirement` names.
fn capability(requirement: &Value) -> Result<Capability, String> {
    let Some(requirement) = requirement.as_object() else {
        return Err("its requirement is not an object".into());
    };
    let scopes = requirement
        .get(SCHEME)
        .filter(|_| requirement.len() == 1)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("its requirement does not name the scheme {SCHEME:?} alone"))?;
    let [scope] = scopes.as_slice() else {
        return Err(format!("it names {} capabilities, not one", scopes.len()));
    };
    match serde_json::from_value::<Capability>(scope.clone()) {
        Ok(Capability::Unknown) | Err(_) => Err(format!("{scope} is not a capability")),
        Ok(capability) => Ok(capability),
    }
}

/// What the boundary needs: the requirements and the database to find principals in.
#[derive(Clone, Debug)]
pub struct Boundary {
    pub requirements: Arc<Requirements>,
    pub database: Database,
}

/// The middleware every route passes through. Refuses a request whose operation is
/// undeclared, whose credential is missing or wrong, or whose principal lacks the
/// capability; otherwise records the principal for the handler.
pub async fn authenticate(
    State(boundary): State<Boundary>,
    mut request: Request,
    next: Next,
) -> Response {
    // What the decision needs is taken out first: a request's body cannot be shared
    // across an await.
    let asked = Asked {
        method: request.method().clone(),
        path: request
            .extensions()
            .get::<MatchedPath>()
            .map(|path| path.as_str().to_owned()),
        uri: request.uri().path().to_owned(),
        // A connection no listener vouched for is treated as the network's: it fails
        // closed.
        peer: request
            .extensions()
            .get::<ConnectInfo<Peer>>()
            .map_or(Peer::Network, |ConnectInfo(peer)| *peer),
        token: bearer(request.headers()),
    };
    match admit(&boundary, asked).await {
        Ok(Some(principal)) => {
            request.extensions_mut().insert(principal);
            next.run(request).await
        }
        Ok(None) => next.run(request).await,
        Err(failure) => failure.into_response(),
    }
}

/// What the boundary decides on.
struct Asked {
    method: Method,
    /// The route's path as the router matched it, with its parameters unfilled.
    path: Option<String>,
    uri: String,
    peer: Peer,
    token: Option<Token>,
}

/// The principal a request is admitted as, `None` for a public operation.
async fn admit(boundary: &Boundary, asked: Asked) -> Result<Option<Principal>, ApiFailure> {
    let Asked {
        method,
        path,
        uri,
        peer,
        token,
    } = asked;
    let Some(path) = path else {
        return Err(undeclared(&method, &uri, "no route matched it"));
    };
    let needed = match boundary.requirements.of(&method, &path) {
        Ok(Requirement::Public) => return Ok(None),
        Ok(Requirement::Capability(capability)) => vec![capability],
        Ok(Requirement::AnyOf(capabilities)) => capabilities,
        Err(why) => return Err(undeclared(&method, &path, &why)),
    };
    let mut principal = match peer {
        Peer::Local => boundary.database.read(devices::local).await?,
        Peer::Network => {
            let token = token.ok_or_else(|| {
                ApiFailure::new(
                    ErrorCode::Unauthenticated,
                    "this request needs a device's token as a bearer credential",
                )
            })?;
            boundary
                .database
                .read(move |connection| devices::holder(connection, &token))
                .await?
                .ok_or_else(|| {
                    ApiFailure::new(ErrorCode::Unauthenticated, "no device holds this token")
                })?
        }
    };
    // A device that asked is seen, whether or not it may do what it asked.
    let now = accounts::now();
    if devices::due_to_be_seen(principal.device.last_seen_at, now) {
        mark_seen(&boundary.database, principal.device.id, now);
        principal.device.last_seen_at = Some(now);
    }
    if !needed.iter().any(|capability| principal.can(*capability)) {
        let needed: Vec<_> = needed
            .iter()
            .map(|capability| serde_json::to_string(capability).unwrap_or_default())
            .collect();
        return Err(ApiFailure::new(
            ErrorCode::Forbidden,
            format!(
                "{method} {path} needs the {} capability, which the role {} does not carry",
                needed.join(" or "),
                serde_json::to_string(&principal.user.role).unwrap_or_default(),
            ),
        ));
    }
    Ok(Some(principal))
}

/// Records that a device was seen, off the request's path: the request does not wait
/// for the writer, and a write that fails is logged, not answered.
fn mark_seen(database: &Database, device: i64, now: i64) {
    let database = database.clone();
    tokio::spawn(async move {
        if let Err(error) = database
            .write(move |tx| devices::seen(tx, device, now))
            .await
        {
            tracing::warn!("could not record that device {device} was seen: {error}");
        }
    });
}

/// The token in an `Authorization: Bearer <token>` header, if there is one that reads as
/// a token.
fn bearer(headers: &HeaderMap) -> Option<Token> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    Token::parse(token.trim())
}

/// An operation the boundary cannot place is refused for everyone: a route was added
/// without declaring what it requires.
fn undeclared(method: &Method, path: &str, why: &str) -> ApiFailure {
    tracing::error!("{method} {path} is refused for everyone: {why}");
    ApiFailure::new(
        ErrorCode::Internal,
        "this operation declares no requirement; the server's log says more",
    )
}

/// A handler takes `Principal` to know who is asking. Only an operation that requires a
/// capability has one.
impl<S: Send + Sync> FromRequestParts<S> for Principal {
    type Rejection = ApiFailure;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts.extensions.get::<Principal>().cloned().ok_or_else(|| {
            tracing::error!(
                "{} {} asks who is asking, but is public",
                parts.method,
                parts.uri.path()
            );
            ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_requirement_reads_as_public_one_capability_or_alternatives() {
        assert_eq!(requirement(&json!([{}])), Ok(Requirement::Public));
        assert_eq!(
            requirement(&json!([{"device": ["edit_items"]}])),
            Ok(Requirement::Capability(Capability::EditItems))
        );
        assert_eq!(
            requirement(&json!([{"device": ["triage"]}, {"device": ["edit_items"]}])),
            Ok(Requirement::AnyOf(vec![
                Capability::Triage,
                Capability::EditItems
            ]))
        );
    }

    #[test]
    fn anything_else_is_not_understood() {
        for security in [
            Value::Null,
            json!([]),
            json!({}),
            json!([{}, {}]),
            json!([{}, {"device": ["view"]}]),
            json!([{"device": ["view"]}, {}]),
            json!([{"device": ["view"]}, {"device": ["fly"]}]),
            json!([{"device": ["view"]}, {"device": ["edit_items", "triage"]}]),
            json!([{"device": ["view"]}, {"token": ["view"]}]),
            json!([{"device": ["view"]}, "device"]),
            json!(["device"]),
            json!([{"device": []}]),
            json!([{"device": ["view", "edit_items"]}]),
            json!([{"device": ["fly"]}]),
            json!([{"device": ["unknown"]}]),
            json!([{"token": ["view"]}]),
            json!([{"device": ["view"], "token": ["view"]}]),
        ] {
            assert!(requirement(&security).is_err(), "{security}");
        }
    }

    /// The pattern every endpoint follows: it declares what it requires, as one
    /// capability this build knows, as alternatives, or as public.
    #[test]
    fn every_operation_of_the_api_declares_what_it_requires() {
        let requirements = Requirements::from_document(&super::super::openapi());
        let mut operations = 0;
        for ((method, path), requirement) in requirements.iter() {
            operations += 1;
            assert!(requirement.is_ok(), "{method} {path}: {requirement:?}");
        }
        assert!(operations > 0);
    }

    #[test]
    fn head_requires_what_get_does_and_an_unknown_operation_is_refused() {
        let requirements = Requirements::from_document(&super::super::openapi());
        assert_eq!(
            requirements.of(&Method::HEAD, "/api/server-info"),
            Ok(Requirement::Public)
        );
        assert!(requirements.of(&Method::GET, "/api/nowhere").is_err());
    }

    #[test]
    fn a_bearer_token_is_read_from_the_authorization_header() {
        let token = Token::generate().unwrap();
        let headers = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, value.parse().unwrap());
            headers
        };
        assert_eq!(
            bearer(&headers(&format!("Bearer {token}"))),
            Some(token.clone())
        );
        assert_eq!(
            bearer(&headers(&format!("bearer {token}"))),
            Some(token.clone())
        );
        assert_eq!(bearer(&HeaderMap::new()), None);
        assert_eq!(bearer(&headers(&format!("Basic {token}"))), None);
        assert_eq!(bearer(&headers(&format!("Bearer{token}"))), None);
        assert_eq!(bearer(&headers("Bearer nonsense")), None);
    }
}
