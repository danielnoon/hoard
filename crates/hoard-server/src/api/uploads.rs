//! Uploads, by the tus resumable upload protocol 1.0.0 with the creation, termination and
//! expiration extensions (docs/design/server.md). The bytes are the
//! [`uploads`](crate::uploads) store's; an upload belongs to the user who made it.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, LOCATION};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hoard_api::{ApiError, ErrorCode};
use http_body_util::BodyExt;

use super::extract::Params;
use super::tus;
use super::{ApiFailure, AppState, Binary, PREFIX};
use crate::accounts;
use crate::auth::Principal;
use crate::uploads::rows::{self, Row};
use crate::uploads::{self, UploadId};

const TUS_RESUMABLE: HeaderName = HeaderName::from_static("tus-resumable");
const TUS_VERSION: HeaderName = HeaderName::from_static("tus-version");
const TUS_EXTENSION: HeaderName = HeaderName::from_static("tus-extension");
const UPLOAD_LENGTH: HeaderName = HeaderName::from_static("upload-length");
const UPLOAD_OFFSET: HeaderName = HeaderName::from_static("upload-offset");
const UPLOAD_METADATA: HeaderName = HeaderName::from_static("upload-metadata");
const UPLOAD_EXPIRES: HeaderName = HeaderName::from_static("upload-expires");
const UPLOAD_DEFER_LENGTH: HeaderName = HeaderName::from_static("upload-defer-length");

/// The middleware every response about uploads passes through, outside the boundary and
/// the fallbacks: a request that does not name tus 1.0.0 is refused, and every response
/// except OPTIONS's, which sets its own, carries `Tus-Resumable`.
pub async fn tus_resumable(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let uploads = format!("{PREFIX}/uploads");
    if path != uploads && !path.starts_with(&format!("{uploads}/")) {
        return next.run(request).await;
    }
    let options = request.method() == axum::http::Method::OPTIONS;
    let named = request
        .headers()
        .get(TUS_RESUMABLE)
        .is_some_and(|version| version == tus::VERSION);
    let mut response = if options || named {
        next.run(request).await
    } else {
        let mut refusal = ApiFailure::new(
            ErrorCode::UnsupportedVersion,
            format!("the Tus-Resumable header must be {}", tus::VERSION),
        )
        .into_response();
        refusal
            .headers_mut()
            .insert(TUS_VERSION, HeaderValue::from_static(tus::VERSION));
        refusal
    };
    if !options {
        response
            .headers_mut()
            .insert(TUS_RESUMABLE, HeaderValue::from_static(tus::VERSION));
    }
    response
}

/// What the server speaks, for a client to find out before it starts. Needs no credential.
#[utoipa::path(
    options,
    path = "/uploads",
    operation_id = "upload_options",
    tag = "uploads",
    security(()),
    responses(
        (status = 204, description = "The tus version and extensions the server speaks, in `Tus-Resumable`, `Tus-Version` and `Tus-Extension`"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn options() -> Response {
    (
        StatusCode::NO_CONTENT,
        [
            (TUS_RESUMABLE, tus::VERSION),
            (TUS_VERSION, tus::VERSION),
            (TUS_EXTENSION, tus::EXTENSIONS),
        ],
    )
        .into_response()
}

fn invalid(message: impl Into<String>) -> ApiFailure {
    ApiFailure::new(ErrorCode::InvalidRequest, message)
}

/// A header's text, if the request has it.
fn text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Result<Option<&'a str>, ApiFailure> {
    match headers.get(name) {
        None => Ok(None),
        Some(value) => value
            .to_str()
            .map(Some)
            .map_err(|_| invalid(format!("{name} is not text"))),
    }
}

/// A header holding a non-negative integer, which the request must have.
fn number(headers: &HeaderMap, name: &HeaderName) -> Result<u64, ApiFailure> {
    let text = text(headers, name)?.ok_or_else(|| invalid(format!("{name} is missing")))?;
    tus::number(text).ok_or_else(|| invalid(format!("{name} is not a non-negative integer")))
}

pub(super) fn id_of(text: &str) -> Result<UploadId, ApiFailure> {
    UploadId::parse(text).ok_or_else(not_found)
}

pub(super) fn not_found() -> ApiFailure {
    ApiFailure::new(ErrorCode::NotFound, "no such upload")
}

impl From<uploads::Error> for ApiFailure {
    fn from(error: uploads::Error) -> Self {
        tracing::error!("an upload operation failed: {error}");
        ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
    }
}

/// An upload's file failing: that it is gone is `not_found`, anything else is the
/// server's.
pub(super) fn file_failed(error: std::io::Error) -> ApiFailure {
    if error.kind() == std::io::ErrorKind::NotFound {
        not_found()
    } else {
        uploads::Error::Io(error).into()
    }
}

fn expires(milliseconds: i64) -> (HeaderName, String) {
    (UPLOAD_EXPIRES, tus::http_date(milliseconds))
}

/// The asking user's upload `id`, expired or not; `not_found` for another user's or none.
async fn owned(state: &AppState, principal: &Principal, id: &UploadId) -> Result<Row, ApiFailure> {
    let (user, wanted) = (principal.user.id, id.clone());
    state
        .database
        .read(move |connection| rows::find(connection, user, &wanted))
        .await?
        .ok_or_else(not_found)
}

/// The asking user's upload `id`, or why not: `not_found` for another user's or none,
/// `upload_expired` when its time has passed and no request is writing it.
async fn find(state: &AppState, principal: &Principal, id: &UploadId) -> Result<Row, ApiFailure> {
    let row = owned(state, principal, id).await?;
    if row.expires_at <= accounts::now() && !state.uploads.is_claimed(id) {
        return Err(ApiFailure::new(
            ErrorCode::UploadExpired,
            "the upload is past its time and is being deleted",
        ));
    }
    Ok(row)
}

/// Starts an upload of `Upload-Length` bytes, with `Upload-Metadata` kept as sent. It
/// expires 24 hours later, until bytes arrive. A length over the maximum (`i64::MAX`) or
/// the library disk's free space is `upload_too_large`.
#[utoipa::path(
    post,
    path = "/uploads",
    operation_id = "create_upload",
    tag = "uploads",
    security(("device" = ["edit_items"])),
    params(
        ("Tus-Resumable" = String, Header, description = "Must be `1.0.0`"),
        ("Upload-Length" = u64, Header, description = "The upload's length in bytes"),
        ("Upload-Metadata" = Option<String>, Header, description = "Comma-separated `key base64(value)` pairs, kept as sent"),
    ),
    responses(
        (status = 201, description = "The upload is made; `Location` is its path and `Upload-Expires` when it is deleted if nothing arrives"),
        (status = "default", description = "The request failed; `upload_too_large` when the length exceeds the maximum or the free space, `unsupported_version` without `Tus-Resumable: 1.0.0`", body = ApiError),
    ),
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    if headers.contains_key(UPLOAD_DEFER_LENGTH) {
        return Err(invalid(
            "a deferred length is not offered; state Upload-Length",
        ));
    }
    let length = number(&headers, &UPLOAD_LENGTH)?;
    let metadata = text(&headers, &UPLOAD_METADATA)?.unwrap_or_default();
    if !tus::metadata_is_valid(metadata) {
        return Err(invalid(
            "Upload-Metadata is comma-separated pairs of a unique key and a base64 value",
        ));
    }
    let Ok(stored) = i64::try_from(length) else {
        return Err(ApiFailure::new(
            ErrorCode::UploadTooLarge,
            format!(
                "{length} bytes exceeds the maximum upload length of {} bytes",
                i64::MAX
            ),
        ));
    };
    let uploads = state.uploads.clone();
    let free = uploads.free_space().map_err(uploads::Error::from)?;
    if length > free {
        return Err(ApiFailure::new(
            ErrorCode::UploadTooLarge,
            format!("{length} bytes is more than the {free} the library's disk has room for"),
        ));
    }
    let id = UploadId::generate().map_err(|error| {
        tracing::error!("no random bytes for an upload's id: {error}");
        ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
    })?;
    let (user, metadata, now) = (principal.user.id, metadata.to_owned(), accounts::now());
    let row = state
        .database
        .write({
            let id = id.clone();
            move |tx| {
                let row = rows::insert(tx, &id, user, stored, &metadata, now)?;
                uploads.create(&id)?;
                Ok::<_, uploads::Error>(row)
            }
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        [
            (LOCATION, format!("{PREFIX}/uploads/{id}")),
            expires(row.expires_at),
        ],
    )
        .into_response())
}

/// How much of an upload has arrived: `Upload-Offset`, with its `Upload-Length`,
/// `Upload-Metadata` as given and `Upload-Expires`. Another user's upload is `not_found`;
/// one past its time is `upload_expired`.
#[utoipa::path(
    head,
    path = "/uploads/{id}",
    operation_id = "upload_state",
    tag = "uploads",
    security(("device" = ["edit_items"])),
    params(
        ("id" = String, Path, description = "The upload"),
        ("Tus-Resumable" = String, Header, description = "Must be `1.0.0`"),
    ),
    responses(
        (status = 200, description = "The upload's state, in `Upload-Offset`, `Upload-Length`, `Upload-Metadata` and `Upload-Expires`"),
        (status = "default", description = "The request failed; `upload_expired` when it is past its time", body = ApiError),
    ),
)]
pub async fn head(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<String>,
) -> Result<Response, ApiFailure> {
    let id = id_of(&id)?;
    let row = find(&state, &principal, &id).await?;
    let offset = if row.blob_id.is_some() {
        u64::try_from(row.length).expect("a length is never negative")
    } else {
        state.uploads.offset(&id).map_err(file_failed)?
    };
    let mut response = (
        StatusCode::OK,
        [
            (UPLOAD_OFFSET, offset.to_string()),
            (UPLOAD_LENGTH, row.length.to_string()),
            expires(row.expires_at),
            (CACHE_CONTROL, "no-store".to_owned()),
        ],
    )
        .into_response();
    if !row.metadata.is_empty() {
        let value = HeaderValue::from_str(&row.metadata).expect("validated as visible ASCII");
        response.headers_mut().insert(UPLOAD_METADATA, value);
    }
    Ok(response)
}

/// Appends the body to the upload at `Upload-Offset`, which must be where the upload is.
/// A body that stops part-way, as when the connection drops, keeps what arrived. A newer
/// request for the same upload stops this one, then goes on from where it had got to. A
/// body past `Upload-Length` is refused, and nothing past the length is kept. Each
/// request that brings bytes moves the upload's expiry to 24 hours on.
#[utoipa::path(
    patch,
    path = "/uploads/{id}",
    operation_id = "upload_bytes",
    tag = "uploads",
    security(("device" = ["edit_items"])),
    params(
        ("id" = String, Path, description = "The upload"),
        ("Tus-Resumable" = String, Header, description = "Must be `1.0.0`"),
        ("Upload-Offset" = u64, Header, description = "The upload's current offset"),
        ("Content-Type" = String, Header, description = "Must be `application/offset+octet-stream`"),
    ),
    request_body(content = inline(Binary), content_type = "application/offset+octet-stream", description = "The bytes, with no size limit"),
    responses(
        (status = 204, description = "The bytes are kept; `Upload-Offset` is the new offset and `Upload-Expires` the new expiry"),
        (status = "default", description = "The request failed; `offset_mismatch`, `unsupported_media_type`, `upload_expired`, and `invalid_request` for a body past the length", body = ApiError),
    ),
)]
pub async fn patch(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiFailure> {
    let id = id_of(&id)?;
    let row = find(&state, &principal, &id).await?;
    let media_type = text(&headers, &CONTENT_TYPE)?.map(|value| {
        value
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    });
    if media_type.as_deref() != Some(tus::OFFSET_CONTENT_TYPE) {
        return Err(ApiFailure::new(
            ErrorCode::UnsupportedMediaType,
            format!("the Content-Type must be {}", tus::OFFSET_CONTENT_TYPE),
        ));
    }
    let from = number(&headers, &UPLOAD_OFFSET)?;
    // The request's work goes on in a task of its own, so that a connection that drops
    // cannot stop it half-way: what arrived is written, synced and counted.
    let guard = state.in_flight.enter();
    let patched = tokio::spawn(async move {
        let _guard = guard;
        write(state, row, from, body).await
    })
    .await
    .map_err(|error| {
        tracing::error!("an upload's task failed: {error}");
        ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
    })??;
    Ok((
        StatusCode::NO_CONTENT,
        [
            (UPLOAD_OFFSET, patched.offset.to_string()),
            expires(patched.expires_at),
        ],
    )
        .into_response())
}

struct Patched {
    offset: u64,
    expires_at: i64,
}

/// A PATCH's work: takes the upload from any earlier PATCH, checks the offset, writes.
async fn write(state: AppState, row: Row, from: u64, body: Body) -> Result<Patched, ApiFailure> {
    let id = row.id.clone();
    let user = row.user_id;
    let claim = state.uploads.claim(&id).await;
    if claim.was_deleted() {
        return Err(not_found());
    }
    let row = {
        let wanted = id.clone();
        state
            .database
            .read(move |connection| rows::find(connection, user, &wanted))
            .await?
            .ok_or_else(not_found)?
    };
    let length = u64::try_from(row.length).expect("a length is never negative");
    if row.blob_id.is_some() {
        if from != length {
            return Err(ApiFailure::new(
                ErrorCode::OffsetMismatch,
                format!("the upload is at offset {length}, not {from}"),
            ));
        }
        let mut body = body;
        let mut stop = claim.stop();
        let overflowed = loop {
            let frame = tokio::select! {
                biased;
                () = async {
                    if stop.wait_for(|stop| *stop).await.is_err() {
                        std::future::pending::<()>().await;
                    }
                } => break false,
                frame = body.frame() => frame,
            };
            let Some(Ok(frame)) = frame else {
                break false;
            };
            if let Ok(data) = frame.into_data()
                && !data.is_empty()
            {
                break true;
            }
        };
        if claim.was_deleted() {
            return Err(not_found());
        }
        drop(claim);
        if overflowed {
            return Err(invalid(format!(
                "the body goes past the upload's length of {length}; nothing past it was kept"
            )));
        }
        return Ok(Patched {
            offset: length,
            expires_at: row.expires_at,
        });
    }
    let offset = state.uploads.offset(&id).map_err(file_failed)?;
    if offset != from {
        return Err(ApiFailure::new(
            ErrorCode::OffsetMismatch,
            format!("the upload is at offset {offset}, not {from}"),
        ));
    }
    let appended = state
        .uploads
        .append(&id, from, length, body, claim.stop())
        .await
        .map_err(file_failed)?;
    // Held until the expiry is set, so that the sweep cannot take the upload meanwhile.
    if claim.was_deleted() {
        return Err(not_found());
    }
    let mut expires_at = row.expires_at;
    if appended.offset > from {
        expires_at = accounts::now().saturating_add(rows::LIFETIME_MS);
        state
            .database
            .write(move |tx| rows::set_expiry(tx, &id, expires_at))
            .await?;
    }
    drop(claim);
    if appended.overflowed {
        return Err(invalid(format!(
            "the body goes past the upload's length of {length}; nothing past it was kept"
        )));
    }
    Ok(Patched {
        offset: appended.offset,
        expires_at,
    })
}

/// Deletes the upload and its bytes. Another user's is `not_found`.
#[utoipa::path(
    delete,
    path = "/uploads/{id}",
    operation_id = "terminate_upload",
    tag = "uploads",
    security(("device" = ["edit_items"])),
    params(
        ("id" = String, Path, description = "The upload"),
        ("Tus-Resumable" = String, Header, description = "Must be `1.0.0`"),
    ),
    responses(
        (status = 204, description = "The upload is deleted"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn remove(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<String>,
) -> Result<StatusCode, ApiFailure> {
    let id = id_of(&id)?;
    owned(&state, &principal, &id).await?;
    // Stops a PATCH that is writing it, which then answers `not_found`.
    let claim = state.uploads.claim_to_delete(&id).await;
    let (user, uploads) = (principal.user.id, state.uploads.clone());
    let removed = state
        .database
        .write(move |tx| {
            let removed = rows::delete(tx, user, &id)?;
            if removed {
                uploads.remove(&id)?;
            }
            Ok::<_, uploads::Error>(removed)
        })
        .await?;
    drop(claim);
    if removed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}
