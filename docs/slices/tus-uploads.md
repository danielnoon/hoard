# Slice: tus-uploads

- Track: pairing-and-uploads, milestone M1
- Design areas: [server.md](../design/server.md) (Uploads, Library directory, Errors,
  Building on the server), [auth.md](../design/auth.md) (The API),
  [dependencies.md](../design/dependencies.md),
  [decision 0004](../decisions/0004-tus-uploads.md). The protocol is
  <https://tus.io/protocols/resumable-upload>, version 1.0.0.
- Model: medium (Sonnet). The hardest decision left to the implementer is
  what happens when a PATCH arrives while another for the same upload is still running.
  The plan settles the rule; the code that hands the upload over needs care.

## Goal

A client with `edit_items` can upload a file of any length to the server with tus 1.0.0
(core, creation, termination and expiration): resuming after a broken connection,
cancelling, and finding the finished bytes kept in the library directory for the commit
step to take.

## Acceptance checks

- [x] `OPTIONS /api/uploads` (no credential) answers 204 with `Tus-Resumable: 1.0.0`,
  `Tus-Version: 1.0.0` and `Tus-Extension: creation,termination,expiration`.
- [x] **Creation.** `POST /api/uploads` (`edit_items`) with `Upload-Length` and an
  optional `Upload-Metadata` answers 201. The response carries a `Location` of
  `/api/uploads/<id>` and `Upload-Expires` 24 h on. The id is 32 random lowercase hex
  characters. It refuses:
  - a missing `Upload-Length`, or one with `Upload-Defer-Length` (400
    `invalid_request`);
  - malformed metadata (400);
  - a length over the library disk's free space (413 `upload_too_large`).
- [x] **HEAD** `/api/uploads/<id>` answers `Upload-Offset`, `Upload-Length`,
  `Upload-Metadata` as given, `Upload-Expires`, and `Cache-Control: no-store`.
- [x] **PATCH** `/api/uploads/<id>` with `Content-Type: application/offset+octet-stream`
  and the current `Upload-Offset` appends the body and answers 204 with the new
  `Upload-Offset` and `Upload-Expires`. It refuses:
  - a wrong offset (409 `offset_mismatch`);
  - another content type (415 `unsupported_media_type`);
  - a body that would pass `Upload-Length` (400, with nothing past the length kept).
- [x] **Resume.** A PATCH whose connection drops part-way keeps the bytes that
  arrived. HEAD reports them, and a PATCH from that offset finishes the upload. The
  stored file is byte-for-byte the source, checked by its BLAKE3 hash.
- [x] **A second PATCH.** One that arrives while an earlier PATCH of the same upload is
  still running stops the earlier one. It then proceeds from the offset it names: 409
  if that is no longer right, the bytes appended if it is. No byte is written twice or
  lost.
- [x] **Termination.** `DELETE /api/uploads/<id>` answers 204 and removes the file and
  the row. HEAD, PATCH and DELETE on it then answer 404.
- [x] **Expiration.** An upload whose `expires_at` has passed answers 410
  `upload_expired` to HEAD and PATCH. The sweep deletes its file and row; it runs when
  the server opens the library and every hour while it runs.
- [x] **Tus-Resumable.** Every response from the upload routes except OPTIONS carries
  `Tus-Resumable: 1.0.0`, errors included. A request without `Tus-Resumable: 1.0.0`
  (except OPTIONS) is 412 `unsupported_version`, with `Tus-Version`.
- [x] **Ownership.** An upload belongs to the user who made it; another user's is 404.
  Without a token the answer is 401, and for a viewer 403.
- [x] Partial uploads live in `uploads/` in the library directory, made mode 0700 when
  the library opens. A finished upload stays there until it expires;
  `ingest-commit` will take it with `BlobStore::adopt`.
- [x] `crates/hoard-api/openapi.json` is regenerated and `cargo xtask check` passes.
- [x] The design files say what is built: server.md (Uploads as built, the library
  directory, the new error codes, "Where code goes"), auth.md (the rows in The API),
  dependencies.md (rustix).

## Out of scope

- Committing a finished upload into an item: `ingest-commit`.
- The core's tus client: `core-uploads`.
- creation-with-upload, checksum, concatenation, deferred length: the owner's choice;
  an issue only if a client needs one.
- Quotas, or a per-user limit on open uploads: an issue at close-out.
- Hashing while receiving, so the commit need not read the file again: an issue at
  close-out, for `ingest-commit` to weigh.
- CORS and `X-HTTP-Method-Override` for browser clients: the web client, later.
- Slow-client timeouts on a PATCH body: issue #52.

## Plan

Follow [Building on the server](../design/server.md#building-on-the-server) for the
migration, the queries and the endpoints. Follow `blobs` for a module that owns files
under the library directory: file work on tokio's blocking threads where it can block
for long, and its types hide the paths.

1. **The dependency.** Add `rustix` 1.1.6 with the `fs` feature to `hoard-server`
   (the owner's choice, 2026-12-09). It is already in `Cargo.lock` through tempfile.
   Use `rustix::fs::statvfs` on the library directory for the free space
   (`f_bavail * f_frsize`). Record it in dependencies.md.
2. **The migration**, `0005-uploads.sql`, or the next free number after `items`
   merges. Table `uploads`:
   - `id TEXT PRIMARY KEY`: 32 lowercase hex characters, with a `CHECK`;
   - `user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE`;
   - `length INTEGER NOT NULL CHECK (length >= 0)`;
   - `metadata TEXT NOT NULL`: the `Upload-Metadata` header exactly as received,
     possibly empty;
   - `created_at`, `expires_at`.
   The offset is not stored. It is the file's length, written and synced (below), so a
   crash cannot make the row and the file disagree.
3. **`hoard_server::uploads`**, the store: the only code that knows an upload is a file
   in `uploads/`.
   - `pub struct Uploads` (cheap to clone, in `AppState`), with
     `pub fn open(library: &Path) -> io::Result<Uploads>`, which makes `uploads/`.
   - `create`, `offset`, `append` and `remove` work by upload id.
   - `append(id, from: u64, body, stop: watch::Receiver<bool>) -> Result<u64, Error>`
     writes the body's chunks at `from` until the body ends, the length is reached or
     `stop` fires. It then `sync_data`s and returns the new offset. A body that ends
     early (the connection dropped) keeps what arrived. A body longer than what is
     left writes up to the length and returns an error after the sync.
   - `pub fn path(&self, id) -> PathBuf`, for `ingest-commit`'s `BlobStore::adopt`.
   - One PATCH at a time per upload: a map from id to the running PATCH's stop sender
     and a completion signal. A new PATCH tells the running one to stop, waits for it
     to end, then reads the offset afresh and compares it with its `Upload-Offset`.
   - The sweep: `pub async fn sweep(&self, database, now)` deletes the rows with
     `expires_at <= now` and their files. It also deletes files in `uploads/` that no
     row names (an upload whose row was never written). `Server::open` runs it once;
     `Server::run` runs it every hour in a task that stops with the server.
   - The library directory gains `uploads/` in server.md's list.
4. **Queries**, `uploads::rows` or beside the store:
   - create a row;
   - find one by id for a user (another user's is none);
   - set `expires_at`;
   - delete;
   - list the expired.
   Each takes `&Connection` or `&Transaction`, as `accounts` does.
5. **The protocol**, `api::uploads`:
   - `OPTIONS /uploads`: `security(())`.
   - `POST /uploads`, `HEAD /uploads/{id}`, `PATCH /uploads/{id}`,
     `DELETE /uploads/{id}`: `edit_items`.
   - Headers are read and written by small parsing functions with unit tests:
     `Upload-Length` (a non-negative integer), `Upload-Offset`, and `Upload-Metadata`
     (comma-separated `key base64value` pairs with unique, non-empty, ASCII keys and
     valid base64). Base64 is decoded for validation by a decoder of Hoard's own: a
     few lines, standard alphabet, padding required. No dependency.
   - `Upload-Expires` is written in the HTTP date format (RFC 9110 IMF-fixdate) by a
     small function of its own, unit-tested against known dates, with no time crate.
   - The PATCH body is read as a stream (`axum::body::Body::into_data_stream`), never
     buffered whole, with no body-size limit on this route.
   - Every response of these routes carries `Tus-Resumable: 1.0.0`, refusals from the
     boundary included. Use a layer on the upload routes if the boundary's responses
     can be reached that way; otherwise say so in the report.
   - New error codes:
     - `offset_mismatch` (409);
     - `upload_expired` (410);
     - `upload_too_large` (413);
     - `unsupported_media_type` (415);
     - `unsupported_version` (412).
     Add them to `ErrorCode` and `ApiFailure::status`.
   - Run `cargo xtask openapi`. The OpenAPI entries name the tus headers as header
     parameters.
6. **Tests, test-first.** `tests/uploads.rs` is the conformance suite: every
   acceptance check above, over the socket and, for one whole upload, over TCP with a
   paired editor. Use hyper's client for requests whose body arrives in pieces or
   stops part-way. Write unit tests for header parsing, the date, base64, the sweep and
   `append`'s stop. Add `TestServer` helpers to backdate an upload's `expires_at` and to
   run the sweep.
7. **Documents**, as the last acceptance check lists.

## Decisions made here

Owner's answers on 2026-12-09, written into [server.md](../design/server.md#uploads) in
this commit:

- tus 1.0.0 with creation, termination and expiration only.
- An unfinished upload is deleted 24 hours after its last bytes.
- No size cap; the length is stated up front; longer than the free space is 413.
- rustix 1.1.6 (`fs`) for the free space.

The orchestrator's choices, which follow from the design or from tusd's practice:

- An upload belongs to its user. Paths carry a random id.
- The offset is the file's synced length.
- A newer PATCH takes over from one still running.
- The sweep runs at open and hourly; it is not a job.

## State

Approved by the owner, 2026-12-09. Built by the implementer (commit `2c987dd`).

finish-slice, by the orchestrator:

1. Acceptance checks: each shown by its named test in `tests/uploads.rs` (16 tests) and
   the unit tests of `api::tus` and `uploads`. Not verified: the hourly sweep's timer
   (the sweep itself is tested; no test waits an hour), a full disk during a PATCH, a
   crash between a row and its file, and a real tus client.
2. `cargo xtask check` passes.
3. Scope: every changed file is accounted for by the plan.
   - Departures accepted: the `Tus-Resumable` layer is outside the boundary, so 412 comes
     before 401; `Requirements::of` looks up HEAD before GET; explicit operation ids on
     the upload routes.
   - Found by the orchestrator: the track's earlier slices left duplicate OpenAPI
     operation ids (`state` for `/sharing` and `/codes/{id}`; `change` for `/sharing`
     and `/users/{id}`). `main` has none.
4. Documents: server.md, auth.md and dependencies.md match the code.
5. Independent review (Opus):
   - Two defects, sent back with the duplicate operation ids (below). DELETE during a
     running PATCH is fixed with them, being the same mechanism.
   - Not a defect, to an issue at close-out: with three PATCHes at once, an older one
     may stop a newer; no byte is lost or doubled.

## Next step

The implementer makes these changes, each test-first, then runs `cargo xtask check`
and reports:

1. **An upload receiving bytes must not expire.** Today `expires_at` moves only after
   `append` returns, and `sweep` ignores running claims. So a PATCH that runs past
   `expires_at` (a resume after nearly 24 h idle, or one huge PATCH on a slow link) has
   its row and file deleted mid-write, still answers 204, and then every byte is lost.
   A second PATCH meanwhile gets 410. Make an upload with a running PATCH count as
   live: the sweep skips ids with a claim, and `find` does not answer `upload_expired`
   for a claimed upload. The expiry is still set to 24 h after the last bytes when the
   PATCH ends.
   - Test, the reviewer's sequence: start a streaming PATCH, send part, backdate the
     expiry and run the sweep, send the rest. The PATCH's 204 offset must then be what
     HEAD reports, and the file must be kept.
2. **DELETE during a running PATCH.** DELETE takes the upload's claim (stopping the
   running PATCH, as a newer PATCH does) before it removes the row and the file, so the
   stopped PATCH cannot answer 204 for an upload that is gone.
   - Test: DELETE during a streaming PATCH; the PATCH does not answer 204 with an
     offset, and HEAD is 404.
3. **Empty metadata values.** `api::tus` refuses `key ` (a key, its space, an empty
   value), which tus 1.0.0 allows ("the space … MAY be left out", so it may also be
   present) and tus-js-client sends.
   - Accept an empty value after the space.
   - Drop `"filename "` from the unit test's bad inputs.
   - Add `filename ,filetype aW1hZ2UvcG5n` as an accepted header in the API test.
4. **Duplicate OpenAPI operation ids**, from this track's earlier slices:
   - `state` is used by both `GET /sharing` and `GET /codes/{id}`;
   - `change` is used by both `PUT /sharing` and `PATCH /users/{id}`.
   Give the sharing and code operations explicit `operation_id`s (`sharing_state`,
   `change_sharing`, `code_state`). Add a unit test in `api` that every operation id in
   `openapi()` is unique. Regenerate `openapi.json`.
