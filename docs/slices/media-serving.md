# Slice: media-serving

- Track: serving-and-purge, milestone M1
- Design areas: [server.md](../design/server.md) (Media, Grids, Errors, Building on the
  server), [auth.md](../design/auth.md) (the boundary, sensitive items)
- Model: medium. The hardest decision left to the implementer is reading the `Range`
  header to RFC 9110 and its edge cases (suffix, open end, past the end, empty file);
  the plan fixes every outcome, so it follows established patterns.

## Goal

An item's files and their thumbnails are served over HTTP with single-range requests,
through `view`, the sensitive filter and the Trash's `triage` rule, and each grid item
names the blob its thumbnail is made from.

## Acceptance checks

- [ ] `GET /api/items/{id}/files/{blob}` answers 200 with the blob's exact bytes, for a
  blob that backs a version of one of the item's pages or one of its attachments, with
  `Content-Type` the version's (or attachment's) media type or
  `application/octet-stream`, `Content-Length`, `Accept-Ranges: bytes`,
  `ETag: "<blob>"`, `Cache-Control: private, max-age=31536000, immutable`,
  `X-Content-Type-Options: nosniff` and `Content-Security-Policy: sandbox`
  (`tests/media.rs`).
- [ ] With `Range: bytes=a-b`, `bytes=a-` or `bytes=-n` it answers 206 with exactly
  those bytes and `Content-Range: bytes a-b/size`; an end past the last byte is clamped
  to it, and a suffix longer than the file is the whole file as 206 (`tests/media.rs`).
- [ ] A range that starts at or past the end, a suffix of 0, or a range of an empty
  file that is not a suffix answers 416 `range_not_satisfiable` with `Content-Range: bytes */size` and the
  one error shape; a `Range` that does not parse, names another unit or holds more than
  one range is ignored and answered 200 with the whole file; so is a suffix of more
  than 0 on an empty file, which RFC 9110 §14.1.1 counts as satisfiable and a 206
  cannot express (owner, 2026-12-09, after review) (`tests/media.rs`).
- [ ] `GET /api/items/{id}/files/{blob}/thumbnails/{size}`, `size` 256 or 512, answers
  the thumbnail made from that blob as `image/avif` with the same headers (ETag
  `"<blob>-<size>"`) and the same range handling; 404 `not_found` while it has not been
  made; another size is `invalid_request` (`tests/media.rs`).
- [ ] Both answer 404 `not_found` for: an item that does not exist; a sensitive item
  for a caller who does not see them; a trashed item for a caller without `triage`; a
  blob the item does not refer to (one another item does refer to included). A blob ID
  that does not parse is `invalid_request`. No token is 401; a viewer is allowed
  (`tests/media.rs`).
- [ ] `HEAD` on both answers the same status and headers as a `GET` without `Range`,
  `Content-Length` included, and no body; it ignores `Range`, which RFC 9110 §14.2
  defines for `GET` only, so it is never 206 or 416 (owner, 2026-12-09, after review)
  (`tests/media.rs`).
- [ ] Every grid item (All, Inbox, Trash, a tag's, a collection's, search results)
  carries `file`: the blob of its first page's default version, as `b3:` and 64 hex
  digits, or null for an item with no page (`tests/items.rs` or the grid's unit tests).
- [ ] `crates/hoard-api/openapi.json` is regenerated and `cargo xtask check` passes.
- [ ] server.md's Media, Grids and Errors sections, and its module table, describe what
  was built.

## Out of scope

- The core's calls and the developer client's commands for the two endpoints: the
  track adds them before its pull request (run-track step 4). Until then both
  operation IDs sit in `hoard_core::api::NOT_HERE`, owned by `serving-and-purge`.
- Conditional requests: `If-None-Match` (304), `If-Range`, `If-Modified-Since`. The
  URLs are content-addressed, so a cached copy is never stale; an issue if a client
  needs revalidation.
- Multipart (several-range) responses: ignored, answered whole, as RFC 9110 allows.
- `Content-Disposition` and a download file name: the client knows the file name from
  the item.
- Reporting in the grid whether a thumbnail has been made (owner, 2026-12-09: 404 until
  made).
- Making a missing thumbnail on demand, and any screen-size preview.
- Removing files: `trash-purge`.

## Plan

Follow [server.md, adding an endpoint](../design/server.md#adding-an-endpoint) for every
part.

1. **`hoard-api`.** Add `file: Option<String>` to `GridItem`, documented as the blob of
   the first page's default version, the one its thumbnail is made from. Add
   `ErrorCode::RangeNotSatisfiable` (`range_not_satisfiable`), status 416 in
   `ApiFailure::status` and in the status test of `api/error.rs`.
2. **The grid.** In `items::grid`, read the default version's `blob_id` in the same query
   that reads its file name and duration, and fill `file`. Every grid and search answer
   goes through this function.
3. **The lookup.** In `hoard_server::items`, add
   `pub fn file(connection: &Connection, id: ItemId, blob: &BlobId, actor: Actor) -> rusqlite::Result<Option<ItemFile>>`,
   with `pub struct ItemFile { pub trashed: bool, pub media_type: Option<String> }`:
   `None` when the item does not exist, is sensitive and the actor does not see
   sensitive items (the filter `items::find` uses), or refers to `blob` in none of its
   pages' versions and none of its attachments. The media type is the first version's
   that names the blob, else the first attachment's (lowest row ID). One query with the
   two `EXISTS`/`UNION` lookups through `versions_by_blob` and `attachments_by_item`.
   Unit-test it beside the module's other tests.
4. **The range.** A new module `hoard_server::api::media` holds both handlers and a pure
   function `fn byte_range(header: Option<&HeaderValue>, size: u64) -> Result<Option<Range<u64>>, Unsatisfiable>`:
   `Ok(None)` means send the whole file with 200 (no header, a header that does not
   parse, another unit, several ranges); `Ok(Some(r))` a 206 of `r`; `Err` a 416.
   Whitespace around `=`, `-` and the value is tolerated, as RFC 9110 permits; numbers
   that overflow `u64` do not parse. Unit-test every case in the acceptance checks
   (size 0 included) as a table.
5. **The response.** One function in `api::media` builds 200, 206 and 416 from a size,
   the range, the content type, the ETag and an opened reader; the body streams the
   reader in chunks of 64 KiB through `futures_util::stream::unfold` into
   `axum::body::Body::from_stream` (no new dependency: `tokio-util` is not in the tree).
   416 is an `ApiFailure` with `Content-Range: bytes */size` added; look at how 401's
   `WWW-Authenticate` and 405's `Allow` are attached and do the same.
6. **The handlers.** `GET /items/{id}/files/{blob}` (`operation_id = "item_file"`) and
   `GET /items/{id}/files/{blob}/thumbnails/{size}` (`operation_id = "item_thumbnail"`),
   both `security(("device" = ["view"]))`, taking `Params<(ItemId, String)>` and
   `Params<(ItemId, String, u32)>` (or a struct) and parsing the blob with `BlobId`'s
   `FromStr` into `invalid_request`. Each reads `items::file` and applies the Trash rule
   as `api::items::get` does (`trashed` and not `principal.can(Capability::Triage)` is
   `not_found`). The file reads `BlobStore::read`; `None` for a referenced blob is a bug,
   answered `internal` and logged. The thumbnail maps 256 and 512 to
   `thumbnails::Size`, takes `Thumbnails::path` and opens it with `tokio::fs::File`
   (seek and `take` for the range); no path, or the file gone by the time it is opened,
   is `not_found`. Annotate 200 and 206 with their binary content types and the
   `default` error. Register both in `api::routes()`; check that axum answers `HEAD`
   from the `get` route with `Content-Length` kept, and fix it in the response builder
   if not.
7. **The core's list.** Add `("item_file", "serving-and-purge")` and
   `("item_thumbnail", "serving-and-purge")` to `hoard_core::api::NOT_HERE`, so the
   core's test that compares the document with its calls passes.
8. **Tests**, `crates/hoard-server/tests/media.rs`, over the socket and through
   `device(&paired)` for the refusals and the viewer. Extend `support::ItemSpec` with the
   bytes of its page and its media type, and a way to add an attachment, rather than a
   new helper. Write a thumbnail with `Thumbnails::write` (reach it through the test
   server's state, as `add_item` reaches the blob store). Cover every acceptance check.
9. **Docs.** server.md: the Media section becomes what was built (the two routes, the
   checks, the headers, the range rules, 416); the grid answer's item list gains `file`;
   the Errors table gains `range_not_satisfiable`; the module table gains `api::media`
   and `items::file`. Run `cargo xtask openapi` and commit the document.

## Decisions made here

- Media is addressed by the item and the blob: `/api/items/{id}/files/{blob}` and
  `/api/items/{id}/files/{blob}/thumbnails/{size}`, checked as `GET /api/items/{id}`
  is; a URL's bytes never change, so they are cached as immutable; a grid item names
  its thumbnail's blob as `file` (owner, 2026-12-09, over item-only and blob-only
  addresses). Written into [server.md](../design/server.md#media).
- A thumbnail not yet made, or never to be made, answers 404; the grid does not say
  whether it exists (owner, 2026-12-09). Written into
  [server.md](../design/server.md#media).

## State

Approved by the owner, 2026-12-09. Built in full (da42de8).

finish-slice, by the orchestrator:
1. Acceptance checks: read against `tests/media.rs`, the grid's and `items`' unit tests;
   shown by the check run of step 2. Not verified: bodies over one 64 KiB chunk, the
   network listener over TCP, a browser's handling of `Content-Security-Policy: sandbox`.
2. Check command: running.
3. Scope: every changed file is named by the plan (support helpers and `ApiFailure::with_header`
   are the means of steps 5 and 8).
4. Documentation: server.md and auth.md match the code; decision record 0048 written.
5. Review: running on Opus.

## Next step

The implementer fixes the review's two findings, as the amended acceptance checks say:

1. `api::media::byte_range`: a suffix of more than 0 on a file of size 0 is `Ok(None)`
   (200, empty body), not `Err`; `bytes=-0`, `bytes=0-` and `bytes=0-0` on it stay 416.
   Update the unit table and `tests/media.rs`'s empty-file test.
2. Both handlers ignore `Range` when the request's method is `HEAD` (take the method,
   `axum::http::Method`, and skip `select`'s reading of the header): 200 with the whole
   length, no `Content-Range`. Change the HEAD test to assert that, with `bytes=1-3` and
   `bytes=5000-`.
3. server.md's Ranges bullet and the `range_not_satisfiable` row of the Errors table say
   both rules.
4. `cargo xtask check` passes; commit.
