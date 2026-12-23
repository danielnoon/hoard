//! An item's files and their thumbnails, served with single-range requests
//! (docs/design/server.md, "Media").

use std::io::SeekFrom;
use std::ops::Range;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_SECURITY_POLICY,
    CONTENT_TYPE, ETAG, RANGE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use futures_util::stream;
use hoard_api::{ApiError, Capability, ErrorCode, ItemId};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt};

use super::extract::Params;
use super::{ApiFailure, AppState, Binary};
use crate::auth::Principal;
use crate::blobs::BlobId;
use crate::items::{self, Actor};
use crate::thumbnails::Size;

/// What a body streams at a time.
const CHUNK: usize = 64 * 1024;

/// A range that starts at or past the end of the file, a suffix of nothing, or any range
/// of an empty file.
#[derive(Debug, PartialEq, Eq)]
struct Unsatisfiable;

/// The bytes a `Range` header asks for of a file of `size` bytes, as RFC 9110 reads it.
///
/// `Ok(None)` is the whole file, answered 200: no header, one that does not parse (an
/// invalid range is ignored), another unit, or several ranges. `Ok(Some(range))` is a 206
/// of `range`, an end past the last byte clamped to it. `Err` is a 416. A suffix of more
/// than 0 on an empty file is the whole (empty) file.
fn byte_range(
    header: Option<&HeaderValue>,
    size: u64,
) -> Result<Option<Range<u64>>, Unsatisfiable> {
    let Some(text) = header.and_then(|header| header.to_str().ok()) else {
        return Ok(None);
    };
    let Some((unit, set)) = text.split_once('=') else {
        return Ok(None);
    };
    if !unit.trim().eq_ignore_ascii_case("bytes") || set.contains(',') {
        return Ok(None);
    }
    let Some((first, last)) = set.split_once('-') else {
        return Ok(None);
    };
    let number = |text: &str| -> Option<Option<u64>> {
        let text = text.trim();
        if text.is_empty() {
            Some(None)
        } else if text.bytes().all(|byte| byte.is_ascii_digit()) {
            text.parse().ok().map(Some)
        } else {
            None
        }
    };
    let (Some(first), Some(last)) = (number(first), number(last)) else {
        return Ok(None);
    };
    match (first, last) {
        (None, None) => Ok(None),
        (Some(first), Some(last)) if last < first => Ok(None),
        (Some(first), last) => {
            if first >= size {
                return Err(Unsatisfiable);
            }
            let end = last.map_or(size, |last| last.saturating_add(1).min(size));
            Ok(Some(first..end))
        }
        (None, Some(length)) => {
            if length == 0 {
                return Err(Unsatisfiable);
            }
            // RFC 9110 counts a suffix of an empty file as satisfiable, which a 206
            // cannot express: the whole file, which is empty, as 200.
            if size == 0 {
                return Ok(None);
            }
            Ok(Some(size.saturating_sub(length)..size))
        }
    }
}

/// What a request for a file answers: the bytes, and whether they are the whole file.
struct Selection {
    range: Range<u64>,
    partial: bool,
}

/// Reads the request's `Range` against a file of `size` bytes; a range outside it is
/// `range_not_satisfiable`, with `Content-Range: bytes */size`.
fn select(method: &Method, headers: &HeaderMap, size: u64) -> Result<Selection, ApiFailure> {
    // `Range` is defined for GET only (RFC 9110 section 14.2): HEAD answers the whole file.
    let header = if method == Method::HEAD {
        None
    } else {
        headers.get(RANGE)
    };
    match byte_range(header, size) {
        Ok(Some(range)) => Ok(Selection {
            range,
            partial: true,
        }),
        Ok(None) => Ok(Selection {
            range: 0..size,
            partial: false,
        }),
        Err(Unsatisfiable) => Err(ApiFailure::new(
            ErrorCode::RangeNotSatisfiable,
            format!("the file has {size} bytes"),
        )
        .with_header(
            CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes */{size}")).expect("a header value"),
        )),
    }
}

/// The 200 or 206 for `selection` of a file of `size` bytes, streaming `reader`, which
/// holds exactly the selected bytes.
fn respond(
    selection: Selection,
    size: u64,
    content_type: &str,
    etag: &str,
    reader: impl AsyncRead + Send + Unpin + 'static,
) -> Response {
    let length = selection.range.end - selection.range.start;
    let mut response = Response::new(Body::from_stream(stream::unfold(
        Some(reader),
        |reader| async move {
            let mut reader = reader?;
            let mut chunk = vec![0; CHUNK];
            match reader.read(&mut chunk).await {
                Ok(0) => None,
                Ok(read) => {
                    chunk.truncate(read);
                    Some((Ok(Bytes::from(chunk)), Some(reader)))
                }
                // The headers have gone; all that is left is to end the body early.
                Err(error) => Some((Err(error), None)),
            }
        },
    )));
    let headers = response.headers_mut();
    let content_type = HeaderValue::from_str(content_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    headers.insert(CONTENT_TYPE, content_type);
    headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        ETAG,
        HeaderValue::from_str(&format!("\"{etag}\"")).expect("a header value"),
    );
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
    if selection.partial {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        let Range { start, end } = selection.range;
        let last = end - 1;
        response.headers_mut().insert(
            CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{last}/{size}")).expect("a header value"),
        );
    }
    response
}

fn not_found() -> ApiFailure {
    items::Error::NotFound.into()
}

/// The item's file as the principal may have it: the lookup of [`items::file`], and the
/// Trash's rule as `GET /items/{id}` applies it. Its media type, if the blob is its.
async fn referred(
    state: &AppState,
    principal: &Principal,
    id: ItemId,
    blob: BlobId,
) -> Result<Option<String>, ApiFailure> {
    let actor = Actor::from(principal);
    let file = state
        .database
        .read(move |connection| items::file(connection, id, &blob, actor))
        .await?
        .filter(|file| !file.trashed || principal.can(Capability::Triage))
        .ok_or_else(not_found)?;
    Ok(file.media_type)
}

fn parse_blob(text: &str) -> Result<BlobId, ApiFailure> {
    text.parse::<BlobId>()
        .map_err(|why| ApiFailure::new(ErrorCode::InvalidRequest, why.to_string()))
}

/// One of an item's files, byte for byte: a blob that backs a version of one of its pages
/// or one of its attachments. Its `Content-Type` is that version's or attachment's media
/// type, or `application/octet-stream`. The bytes at a URL never change, so they are
/// cached as immutable. A `Range` of one range answers 206; one that starts past the end
/// is `range_not_satisfiable`; one that cannot be read, names another unit or holds
/// several ranges is ignored. An item that is sensitive, for a caller who does not see
/// sensitive items, or trashed, for one who may not triage, is not found, and neither is
/// a blob it does not refer to.
#[utoipa::path(
    get,
    path = "/items/{id}/files/{blob}",
    operation_id = "item_file",
    tag = "items",
    security(("device" = ["view"])),
    params(
        ("id" = ItemId, Path, description = "The item"),
        ("blob" = String, Path, description = "The blob's ID, `b3:` and 64 hex digits"),
        ("Range" = Option<String>, Header, description = "One byte range, `bytes=a-b`, `bytes=a-` or `bytes=-n`"),
    ),
    responses(
        (status = 200, description = "The file, with `Content-Type`, `Content-Length`, `Accept-Ranges` and `ETag`", content_type = "application/octet-stream", body = inline(Binary)),
        (status = 206, description = "The range asked for, with `Content-Range`", content_type = "application/octet-stream", body = inline(Binary)),
        (status = "default", description = "The request failed; `range_not_satisfiable` carries `Content-Range: bytes */size`", body = ApiError),
    ),
)]
pub async fn file(
    State(state): State<AppState>,
    principal: Principal,
    method: Method,
    headers: HeaderMap,
    Params((id, blob)): Params<(ItemId, String)>,
) -> Result<Response, ApiFailure> {
    let blob = parse_blob(&blob)?;
    let media_type = referred(&state, &principal, id, blob).await?;
    let reader = match state.blobs.read(&blob).await.ok().flatten() {
        Some(reader) => reader,
        None => {
            // A purge, or the delete of one item, may have deleted the rows and removed the
            // file between the check above and the read. Under a pin no removal is running,
            // so its write and its removals have both finished, and checking again sees
            // where things settled: rows that are gone are not found, and rows still naming
            // a file that cannot be read are the server's failure. Once open, the file reads
            // to its end even if it is removed, so the pin goes as soon as it is.
            let _pin = state.blobs.pin().await;
            referred(&state, &principal, id, blob).await?;
            let Some(reader) = state.blobs.read(&blob).await.ok().flatten() else {
                tracing::error!("item {id} refers to {blob}, which the blob store cannot read");
                return Err(ApiFailure::new(
                    ErrorCode::Internal,
                    "the server failed; its log says why",
                ));
            };
            reader
        }
    };
    let size = reader.size();
    let selection = select(&method, &headers, size)?;
    let body = reader
        .range(selection.range.clone())
        .await
        .map_err(|error| {
            tracing::error!("reading {blob} failed: {error}");
            ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
        })?;
    Ok(respond(
        selection,
        size,
        media_type.as_deref().unwrap_or("application/octet-stream"),
        &blob.to_string(),
        body,
    ))
}

/// The thumbnail made from one of an item's files, as `image/avif`, checked, headed and
/// ranged as [`file`]. `size` is 256 or 512, the long edge in pixels. `not_found` while
/// the thumbnail has not been made.
#[utoipa::path(
    get,
    path = "/items/{id}/files/{blob}/thumbnails/{size}",
    operation_id = "item_thumbnail",
    tag = "items",
    security(("device" = ["view"])),
    params(
        ("id" = ItemId, Path, description = "The item"),
        ("blob" = String, Path, description = "The blob's ID, `b3:` and 64 hex digits"),
        ("size" = u32, Path, description = "The long edge in pixels: 256 or 512"),
        ("Range" = Option<String>, Header, description = "One byte range, `bytes=a-b`, `bytes=a-` or `bytes=-n`"),
    ),
    responses(
        (status = 200, description = "The thumbnail, with `Content-Type: image/avif`, `Content-Length`, `Accept-Ranges` and `ETag`", content_type = "image/avif", body = inline(Binary)),
        (status = 206, description = "The range asked for, with `Content-Range`", content_type = "image/avif", body = inline(Binary)),
        (status = "default", description = "The request failed; `range_not_satisfiable` carries `Content-Range: bytes */size`", body = ApiError),
    ),
)]
pub async fn thumbnail(
    State(state): State<AppState>,
    principal: Principal,
    method: Method,
    headers: HeaderMap,
    Params((id, blob, pixels)): Params<(ItemId, String, u32)>,
) -> Result<Response, ApiFailure> {
    let blob = parse_blob(&blob)?;
    let size = Size::ALL
        .into_iter()
        .find(|size| size.pixels() == pixels)
        .ok_or_else(|| {
            ApiFailure::new(
                ErrorCode::InvalidRequest,
                "a thumbnail's size is 256 or 512",
            )
        })?;
    referred(&state, &principal, id, blob).await?;
    // A thumbnail not made yet, or gone since, is not found.
    let opened = match state.thumbnails.path(&blob, size) {
        Some(path) => tokio::fs::File::open(path).await,
        None => return Err(not_found()),
    };
    let mut file = match opened {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(not_found()),
        Err(error) => return Err(failed(&blob, error)),
    };
    let length = file
        .metadata()
        .await
        .map_err(|error| failed(&blob, error))?
        .len();
    let selection = select(&method, &headers, length)?;
    file.seek(SeekFrom::Start(selection.range.start))
        .await
        .map_err(|error| failed(&blob, error))?;
    let body = file.take(selection.range.end - selection.range.start);
    Ok(respond(
        selection,
        length,
        "image/avif",
        &format!("{blob}-{pixels}"),
        body,
    ))
}

fn failed(blob: &BlobId, error: std::io::Error) -> ApiFailure {
    tracing::error!("reading a file of {blob} failed: {error}");
    ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
}

#[cfg(test)]
mod tests {
    use axum::response::IntoResponse;

    use super::*;

    type Outcome = Result<Option<Range<u64>>, Unsatisfiable>;

    fn range(header: &str, size: u64) -> Outcome {
        byte_range(Some(&HeaderValue::from_str(header).unwrap()), size)
    }

    #[test]
    fn a_range_is_read_to_rfc_9110() {
        let part = |r: Range<u64>| Ok(Some(r));
        let table: Vec<(&str, u64, Outcome)> = vec![
            ("bytes=0-0", 10, part(0..1)),
            ("bytes=2-5", 10, part(2..6)),
            ("bytes=2-", 10, part(2..10)),
            ("bytes=-3", 10, part(7..10)),
            ("bytes=0-9", 10, part(0..10)),
            // An end past the last byte is clamped; a suffix longer than the file is all of it.
            ("bytes=5-99", 10, part(5..10)),
            ("bytes=5-18446744073709551615", 10, part(5..10)),
            ("bytes=-99", 10, part(0..10)),
            // Whitespace around the parts is tolerated.
            (" bytes = 2 - 5 ", 10, part(2..6)),
            ("BYTES=2-5", 10, part(2..6)),
            // A start at or past the end, a suffix of nothing, a range of an empty file that is
            // not a suffix.
            ("bytes=10-", 10, Err(Unsatisfiable)),
            ("bytes=10-12", 10, Err(Unsatisfiable)),
            ("bytes=-0", 10, Err(Unsatisfiable)),
            ("bytes=0-", 0, Err(Unsatisfiable)),
            ("bytes=0-0", 0, Err(Unsatisfiable)),
            ("bytes=-5", 0, Ok(None)),
            ("bytes=-0", 0, Err(Unsatisfiable)),
            // Ignored: unreadable, another unit, several ranges, an end before the start.
            ("bytes=", 10, Ok(None)),
            ("bytes=-", 10, Ok(None)),
            ("bytes=a-b", 10, Ok(None)),
            ("bytes=+1-2", 10, Ok(None)),
            ("bytes=1-2-3", 10, Ok(None)),
            ("bytes=5-2", 10, Ok(None)),
            ("bytes=99999999999999999999-", 10, Ok(None)),
            ("items=0-1", 10, Ok(None)),
            ("0-1", 10, Ok(None)),
            ("bytes=0-1,3-4", 10, Ok(None)),
            ("bytes=0-1,", 10, Ok(None)),
            ("bytes=abc", 0, Ok(None)),
        ];
        for (header, size, expected) in table {
            assert_eq!(range(header, size), expected, "{header:?} of {size}");
        }
        assert_eq!(byte_range(None, 10), Ok(None));
        assert_eq!(
            byte_range(Some(&HeaderValue::from_bytes(b"bytes=\xff").unwrap()), 10),
            Ok(None)
        );
    }

    #[tokio::test]
    async fn an_unsatisfiable_range_is_416_with_the_size() {
        let mut headers = HeaderMap::new();
        headers.insert(RANGE, HeaderValue::from_static("bytes=20-"));
        let Err(failure) = select(&Method::GET, &headers, 10) else {
            panic!("a range past the end was served");
        };
        let response = failure.into_response();
        assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(response.headers()[CONTENT_RANGE], "bytes */10");
    }
}
