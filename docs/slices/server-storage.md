# Slice: server-storage

- Track: `backlog-server-storage`, milestone M2
- Design areas: [server.md](../design/server.md), [auth.md](../design/auth.md), [tooling.md](../design/tooling.md)
- Issues taken: #57, #58, #64, #96, #117, #218
- Model: medium — every design choice, schema change, claim-queue invariant, recovery state transition, and drain tracker is settled below; the hardest decision left to the implementer is wiring clean test seams for injected I/O errors without fixed waits.

## Goal

Old pairing codes are pruned, `hoard-server invite` reports socket/timeout errors accurately and has a route-independent binary test, pairing code DTOs redact secrets in `Debug`, tus uploads enforce ordered claims/fsync/413 messaging with full test coverage, failed post-adopt commits recover on retry while in-flight commits drain before DB close, and binary OpenAPI bodies use `type: string, format: binary`.

## Acceptance checks

- [x] **#57 (Pairing code pruning):** `accounts::codes::prune(tx, cutoff)` deletes rows with `expires_at <= cutoff` (`PRUNE_AFTER_MS = 24 * 60 * 60 * 1000`), leaving newer used/expired/waiting rows intact; `Server::open` and `Server::run`'s hourly sweep both run it (verified by unit tests in `accounts::codes` and integration tests in `tests/pairing.rs` covering startup pruning and the hourly sweep timer on tokio's paused clock).
- [x] **#58 (Invite errors, timeout, redacted Debug, route-independent binary test):**
  - `invite::make` maps only `io::ErrorKind::NotFound` and `io::ErrorKind::ConnectionRefused` to `InviteError::NotRunning`; other connect errors (e.g. `PermissionDenied`, path too long) return `InviteError::Failed` with the OS error; a silent server times out after `invite::TIMEOUT` (10 s) and returns `InviteError::Failed` (verified by unit tests in `src/invite.rs` with a non-listening/unreadable socket and a silent `UnixListener` on tokio's paused clock).
  - `CodeRequest`, `UseCode`, and `CodeMade` in `hoard-api` implement custom `Debug` that redacts `code` (and `link` on `CodeMade`), matching `auth::Code`'s `".."` style (verified by unit tests in `crates/hoard-api`).
  - `hoard-server serve` accepts a hidden `--advertise-address <URL>` option (repeatable) wired to `Sharing::fix_addresses`, and `tests/binary.rs`'s `an_invite_from_the_command_line_pairs_a_device` passes it so it does not depend on the host's routes (verified by `cargo test -p hoard-server --test binary`).
- [x] **#64 (tus uploads hardening):**
  - `Uploads::claim` uses a per-upload FIFO queue where a new claim stops every earlier active or waiting claim (and marks `deleted` when `claim_to_delete`), so an older waiting PATCH can never stop a newer one, and dropping a waiting future cancels cleanly without leaking the map entry (verified by unit tests in `src/uploads/mod.rs` and integration tests in `tests/uploads.rs` with three concurrent PATCHes).
  - Concurrent `DELETE` and `PATCH` on the same upload are tested in both arrival orders: DELETE returns 204, PATCH returns 404, and neither row nor file remains (verified in `tests/uploads.rs`).
  - `Uploads::create` fsyncs the `uploads/` directory after creating the empty file.
  - `POST /api/uploads` with `Upload-Length > i64::MAX` returns 413 `upload_too_large` with a message about the maximum upload length rather than disk free space, while `length > free` still reports free space (verified in `tests/uploads.rs`).
  - A full disk (`StorageFull`) during `PATCH` returns 500 `internal` while keeping and syncing the partial bytes already written so a subsequent `PATCH` can resume; and `Server::run`'s hourly sweep timer deletes an expired upload when tokio's paused clock advances by `SWEEP_EVERY` (verified in `src/uploads/mod.rs` and `tests/uploads.rs`).
- [x] **#96 (Ingest recovery after adopt):**
  - Migration `0015-uploads-blob.sql` adds nullable `blob_id TEXT` (with `blobs.id`'s exact format `CHECK`) and partial index `uploads_by_blob` on `uploads(blob_id) WHERE blob_id IS NOT NULL`, registered in `db::migrations::MIGRATIONS` and verified by migration tests (`every_table_of_the_schema_is_strict`, `the_migration_files_are_numbered_from_1_without_gaps_and_all_listed`, and a pre-0015 migration test).
  - During `POST /api/items`, each newly adopted upload immediately records `blob_id` on its `uploads` row (`rows::set_blob`) while holding `BlobStore::pin()`. If `ingest::commit` subsequently fails (e.g. tag/collection disappeared after step 2 or DB error), the upload rows stay with their `blob_id` recorded, `HEAD`/`PATCH`/`verify` treat an adopted upload as complete at `length`, and a retried `POST /api/items` reuses the stored blob without re-uploading (verified in `tests/ingest.rs`).
  - If `adopt` fails after renaming the file (before `blob_id` is saved) or `set_blob` fails, only that upload's row is removed via `forget` while earlier uploads that already saved `blob_id` remain recoverable (verified with an injected post-rename adopt failure and post-adopt commit failure in `tests/ingest.rs`).
  - `reconcile::rows_in` includes live `uploads.blob_id` values (keeping indexed `SEARCH` in `EXPLAIN QUERY PLAN`), `purge::batch` skips deleting any `blobs` row referenced by `uploads.blob_id`, and deleting/sweeping an adopted upload row also cleans up any `blobs` row left unreferenced by `versions`, `attachments`, and `uploads` (verified by unit tests in `src/reconcile.rs`, `src/purge.rs`, and `src/uploads/mod.rs`).
- [x] **#218 (In-flight commits drained before DB close):**
  - Detached commit (and PATCH write) tasks are tracked by a lightweight `InFlight` counter in `AppState`, and `Server::run_draining_for` awaits it reaching 0 within `DRAIN_DEADLINE` before calling `database.close().await` (verified by a test in `tests/ingest.rs` / `tests/shutdown.rs` that stops the server while a commit is in flight and asserts it finishes cleanly before DB close, without leaving an orphaned row).
- [x] **#117 (OpenAPI binary bodies):**
  - `item_file`, `item_thumbnail`, and `upload_bytes` document their binary payloads as `{"type": "string", "format": "binary"}` (not integer arrays), `crates/hoard-api/openapi.json` is regenerated via `cargo xtask openapi`, and a unit test in `api::tests` asserts the binary schema on all three operations.
- [x] **Local targeted verification & zero fixed waits:**
  - Targeted tests (`cargo test -p hoard-api`, `cargo test -p hoard-server`), clippy (`cargo clippy -p hoard-api -p hoard-server --all-targets --locked -- -D warnings`), `cargo fmt --all --check`, and `cargo xtask openapi` pass cleanly; no new fixed-time sleeps are added in tests.

## Out of scope

- Terminal QR code for `hoard-server invite` (parked, issue #56).
- Redacting `PairedDevice::token` in `Debug` (not requested in #58; follow-up if desired).
- `media` racing `purge`, `reconcile` restore safeguard, and other purge/reconcile hardening (`purge-and-media` slice, issues #120, #122, #123).
- Video probe date/rotation, re-probing, and AVIF alpha (`probe-and-thumbnails` slice, issues #105, #106, #109).
- Upload quotas or per-upload size limits (issue #62).

## Plan

1. **Pairing code pruning (#57)**
   - In `crates/hoard-server/src/accounts/codes.rs`:
     - Add `pub const PRUNE_AFTER_MS: i64 = 24 * 60 * 60 * 1000;`
     - Add `pub fn prune(tx: &Transaction<'_>, now: i64) -> Result<usize, Error>` deleting `FROM pairing_codes WHERE expires_at <= ?1` with `cutoff = now.saturating_sub(PRUNE_AFTER_MS)`.
     - Unit test: rows at/before `now - PRUNE_AFTER_MS` (both expired and used) are deleted; rows 1 ms newer (waiting, expired, or used) stay.
   - In `crates/hoard-server/src/lib.rs`:
     - Extract a helper `sweep_and_prune(uploads, database, now)` (or call `database.write(|tx| accounts::codes::prune(tx, now))` right after `uploads.sweep(...)`) in both `Server::open` and the hourly `sweeping` task in `Server::run_draining_for`, logging a warning on error without failing startup.
     - Add integration tests in `crates/hoard-server/tests/pairing.rs`: startup prunes codes >24h past expiry and keeps recent expired/used ones; hourly sweep timer on `#[tokio::test(start_paused = true)]` prunes when `tokio::time::advance(SWEEP_EVERY)` runs.

2. **Pairing & invite hardening (#58)**
   - In `crates/hoard-api/src/lib.rs`:
     - Replace `#[derive(Debug)]` on `CodeMade`, `CodeRequest`, and `UseCode` with manual `fmt::Debug` implementations using `f.debug_struct(...)`, redacting `code` to `".."` on all three and `link` to `".."` on `CodeMade`.
     - Add unit tests in `crates/hoard-api/src/lib.rs` verifying `format!("{v:?}")` contains neither the secret code nor the link while keeping non-secret fields (`id`, `expires_at`, `device_name`).
   - In `crates/hoard-server/src/invite.rs`:
     - Add `pub const TIMEOUT: Duration = Duration::from_secs(10);`.
     - Add `pub async fn make_with_timeout(socket: &Path, name: &str, role: Role, timeout: Duration) -> Result<CodeMade, InviteError>` and have `make` call it with `TIMEOUT`.
     - On `UnixStream::connect(socket)`: map `io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused` to `InviteError::NotRunning`, and every other `io::Error` to `InviteError::Failed(format!("could not connect to {}: {error}", socket.display()))`.
     - Wrap the entire connect + HTTP exchange in `tokio::time::timeout(timeout, ...)`, mapping elapsed to `InviteError::Failed(format!("the server did not answer within {}s", timeout.as_secs()))`.
     - Unit tests in `src/invite.rs`: missing/stale socket -> `NotRunning`; unreadable socket (`0o000` permissions) or path >107 bytes -> `Failed` (not `NotRunning`); silent `UnixListener` that accepts and never responds -> `Failed` timeout under `#[tokio::test(start_paused = true)]`.
   - In `crates/hoard-server/src/lib.rs` and `crates/hoard-server/src/main.rs`:
     - Add `#[serde(skip)]` / `pub fixed_addresses: Option<Vec<String>>` (default `None` in existing callers — check all `ServeOptions { ... }` literals in `crates/hoard-server` and any other crate!) to `ServeOptions`. In `Server::open`, if `let Some(addresses) = &options.fixed_addresses`, call `sharing.fix_addresses(addresses.clone())` before `sharing.open()`.
     - In `main.rs`, add hidden repeatable CLI flag `#[arg(long = "advertise-address", hide = true, value_name = "URL")] advertise_address: Vec<String>` on `Command::Serve`; pass `(!advertise_address.is_empty()).then_some(advertise_address)`.
     - Update `crates/hoard-server/tests/binary.rs` `an_invite_from_the_command_line_pairs_a_device` to pass `--advertise-address http://127.0.0.1:{port}` and assert `at` decodes/matches `http%3A%2F%2F127.0.0.1%3A{port}`.

3. **tus uploads hardening (#64)**
   - In `crates/hoard-server/src/uploads/mod.rs`:
     - **Fsync directory after create:** add `sync_dir(&self.inner.directory)?;` inside `Uploads::create` (using `fs::File::open(dir)?.sync_all()`, matching `blobs.rs::sync_dir`).
     - **Ordered FIFO claim queue:** replace `HashMap<UploadId, Running>` with `HashMap<UploadId, Slot>` where:
       ```rust
       struct Slot {
           active: Active,
           waiters: VecDeque<Waiter>,
       }
       struct Active {
           stop: watch::Sender<bool>,
           deleted: Arc<AtomicBool>,
       }
       struct Waiter {
           ready: oneshot::Sender<Claim>,
           stop_tx: watch::Sender<bool>,
           stop_rx: watch::Receiver<bool>,
           deleted: Arc<AtomicBool>,
       }
       ```
       - When `claim_for(id, deleting)` runs:
         - Under lock: if no `Slot` exists for `id`, insert `Slot` with `active` and empty `waiters`, and return `Claim` immediately (with `active: true` flag so `Drop` knows whether it owns the slot).
         - If a `Slot` exists: signal `slot.active.stop.send_replace(true)` and (if `deleting`) `slot.active.deleted.store(true, Ordering::SeqCst)`; do the SAME for every waiter currently in `slot.waiters`. Push a new `Waiter` onto `slot.waiters`, release lock, and await `ready_rx`.
       - In `Claim::drop`:
         - If `!self.armed`, return immediately (used when a cancelled waiter's `Claim` is returned by `Err(claim)` from `ready.send`).
         - Under lock: pop waiters from `slot.waiters` in a loop. For each popped waiter, update `slot.active` to that waiter's `(stop_tx, deleted)`, build its armed `Claim`, and try `waiter.ready.send(next_claim)`. If `Ok(())`, return! If `Err(mut unclaimed)` (waiter was dropped/cancelled), set `unclaimed.armed = false`, drop it, and continue popping. If `slot.waiters` becomes empty, remove `id` from the map.
       - Note on cancellation: if a waiter future is dropped before its turn, `ready_rx` drops; when the holder drops, `ready.send` sees closed receiver and skips cleanly. (Also `is_claimed` returns `self.running().contains_key(id)`, unchanged.)
       - Verify in unit tests: 3 concurrent claims (1 active, 2 waiting, 3 waiting) — 2 gets `stop == true`, 3 gets `stop == false` and is NEVER stopped by 2; cancelling waiter 2 hands cleanly to 3; `claim_to_delete` as 3 marks both 1 and 2 `was_deleted() == true`.
     - **Test seam for write failure (`StorageFull`):** add an optional `#[doc(hidden)]` or `#[cfg(any(test, feature = "..."))]` / test helper `fail_writes_after: Arc<AtomicU64>` (or `Mutex<Option<WriteFault>>` on `Uploads::Inner`, with `#[doc(hidden)] pub fn fail_next_write_after(&self, bytes: u64, kind: io::ErrorKind)` so integration tests in `tests/uploads.rs` can inject `io::ErrorKind::StorageFull` after the first chunk!). In `Uploads::append`, when writing a chunk crosses the fault threshold, write the allowed prefix (or fail on the next chunk), return `Err(io::Error::from(kind))` while still calling `file.sync_data()` before returning `written?`.
   - In `crates/hoard-server/src/api/uploads.rs`:
     - **413 message:** check `i64::try_from(length)` first: if `Err`, return 413 `ErrorCode::UploadTooLarge` with `format!("{length} bytes exceeds the maximum upload length of {} bytes", i64::MAX)`. Then check `length <= free`: if false, return 413 `ErrorCode::UploadTooLarge` with the existing free-space message.
     - **Under-claim re-read in `write` (for #64 + #96):** after acquiring `claim`, re-read `rows::find` (using `owned`): if `None`, return `not_found()`; if `row.blob_id.is_some()`, handle already-adopted upload (offset is `length`; `from != length` -> `offset_mismatch`; empty body -> 204 at `length`; non-empty data frame -> 400 `invalid_request` past length).
   - In `crates/hoard-server/tests/uploads.rs`:
     - Add tests for:
       1. Three PATCHes at once: PATCH 1 streams, PATCH 2 and PATCH 3 queue (with a gate or deterministic order so both wait on PATCH 1), PATCH 3 finishes unstopped and completes the upload, PATCH 2 never stops PATCH 3.
       2. DELETE racing a new PATCH in both arrival orders (holding a claim or racing after `find`/`owned`): DELETE returns 204, PATCH returns 404, row and file are gone.
       3. `Upload-Length > i64::MAX` returns 413 with a message that does NOT blame disk free space.
       4. Full disk (`StorageFull`) during PATCH returns 500 `internal`, keeps the partial bytes on disk (`HEAD` shows partial offset), and a follow-up PATCH resumes and finishes the upload.
       5. Hourly sweep timer in `Server::run` (`#[tokio::test(start_paused = true)]`): backdated expired upload is deleted when clock advances by `SWEEP_EVERY`.

4. **Ingest recovery after adopt (#96) + drain waiting for in-flight commits (#218)**
   - **Migration `crates/hoard-server/migrations/0015-uploads-blob.sql`:**
     ```sql
     -- Records the blob an upload's file was adopted into so a failed commit can be retried
     -- without re-uploading (docs/design/server.md).
     ALTER TABLE uploads ADD COLUMN blob_id TEXT
         CHECK (blob_id IS NULL OR (
             length(blob_id) = 67 AND length(CAST(blob_id AS BLOB)) = 67
             AND substr(blob_id, 1, 3) = 'b3:'
             AND substr(blob_id, 4) NOT GLOB '*[^0-9a-f]*'
         ));
     CREATE INDEX uploads_by_blob ON uploads (blob_id) WHERE blob_id IS NOT NULL;
     ```
     Register `migration!("0015-uploads-blob")` in `db::migrations::MIGRATIONS` and add a migration test in `src/db/migrations.rs`.
   - **Upload rows (`crates/hoard-server/src/uploads/rows.rs`):**
     - Add `pub blob_id: Option<BlobId>` to `rows::Row` (selected in `rows::find`, `None` in `rows::insert`).
     - Add `pub fn set_blob(tx: &Transaction<'_>, id: &UploadId, blob: &BlobId) -> rusqlite::Result<()>` (`UPDATE uploads SET blob_id = ?1 WHERE id = ?2`).
     - Update `rows::delete` and `rows::delete_any`: if the deleted row had `blob_id = Some(blob)`, also run:
       ```sql
       DELETE FROM blobs WHERE id = ?1
           AND NOT EXISTS (SELECT 1 FROM versions WHERE blob_id = ?1)
           AND NOT EXISTS (SELECT 1 FROM attachments WHERE blob_id = ?1)
           AND NOT EXISTS (SELECT 1 FROM uploads WHERE blob_id = ?1)
       ```
       so a `blobs` row kept alive only by a deleted/expired upload is never leaked.
   - **Reconcile & purge protection:**
     - In `crates/hoard-server/src/reconcile.rs`: update `rows_in` to return the blobs in `blobs` AND `uploads.blob_id` for that folder (`SELECT id FROM blobs WHERE id >= ?1 AND id < ?2 UNION SELECT blob_id FROM uploads WHERE blob_id IS NOT NULL AND blob_id >= ?1 AND blob_id < ?2`) — wait: note the missing-file error log! `reconcile` logs `"the blob {blob} has a row but its file is missing"` for `rows.difference(&stored)`. Keep `uploads.blob_id` protected from removal AND logged if missing (same set works cleanly! Verify `EXPLAIN QUERY PLAN` uses `SEARCH` on both `blobs` and `uploads_by_blob`). Add unit test in `reconcile.rs` showing an adopted upload's blob is NOT removed by `Reconcile`.
     - In `crates/hoard-server/src/purge.rs`: update `unreferenced` in `purge::batch` to add `AND NOT EXISTS (SELECT 1 FROM uploads WHERE blob_id = ?1)`. Add unit test in `purge.rs` showing a blob shared with an adopted uncommitted upload is NOT deleted when the trashed item is purged.
   - **Upload endpoints with `blob_id` (`crates/hoard-server/src/api/uploads.rs`):**
     - In `head`: if `row.blob_id.is_some()`, `offset = u64::try_from(row.length).expect(...)`, else `state.uploads.offset(&id)`.
     - In `write`: re-read row under claim; if `row.blob_id.is_some()`, treat offset as `length` without opening the file in `uploads/`.
   - **Commit recovery (`crates/hoard-server/src/api/items.rs`):**
     - In `verify`: if `row.blob_id.is_some()`, treat upload as complete (`offset == length`) without calling `state.uploads.offset(id)`.
     - In `run`:
       - After claiming all uploads and re-verifying under claims, take `pin = state.blobs.pin().await`.
       - For each `(id, row)`:
         - If `let Some(blob_id) = row.blob_id`: verify `state.blobs.local_path(&blob_id).is_some()` (otherwise log error and return `Internal`); use `blobs::Stored { id: blob_id, size: u64::try_from(row.length).expect(...) }`.
         - Else: call `state.blobs.adopt(&state.uploads.path(id)).await`.
           - On `Ok(blob)`: persist `blob.id` on the upload row (`state.database.write(move |tx| rows::set_blob(tx, &id, &blob.id)).await`). If that write fails, log error, call `forget(&state, user, &[id.clone()]).await` (file already moved, `blob_id` not saved), and return `Internal`.
           - On `Err(error)`: log error; if `!state.uploads.path(id).exists()`, call `forget(&state, user, &[id.clone()]).await`; return `Internal`. (Earlier uploads in the same commit that already saved `blob_id` stay intact!)
       - Call `state.write_and_publish(ingest::commit, ...)`.
       - Drop `pin` and `claims`.
       - Do NOT call `forget` when `written.is_err()`: every upload in `ids` now has `blob_id` recorded on its row, so the client can retry `POST /api/items` with the same upload ID(s).
     - **Test seam for post-rename adopt failure (`blobs.rs`):** add a `#[doc(hidden)]` test hook on `BlobStore` (e.g. `fail_sync_after_rename_once(&self)`) that returns `io::Error::other("injected post-rename failure")` in `Inner::place` right after `fs::rename`/`fs::remove_file` before `sync_dir`. That tests D2 cleanly in `tests/ingest.rs`!
   - **In-flight commit drain (#218):**
     - Add a small `InFlight` tracker (in `crates/hoard-server/src/api/mod.rs` or `lib.rs`, held in `AppState` and `Server`): wraps `watch::Sender<usize>` / `Mutex<usize>` with `enter() -> InFlightGuard` (RAII `Drop` decrements) and `pub async fn wait_empty(&self)`.
     - In `api/items.rs::commit` (and `api/uploads.rs::patch` + `AppState::write_and_publish`): acquire `let _guard = state.in_flight.enter();` BEFORE `tokio::spawn` and move `_guard` into the spawned task so the counter is incremented before `commit` yields and stays >0 until the spawned task finishes!
     - In `Server::run_draining_for` (`crates/hoard-server/src/lib.rs`): after `serve` / `gave_up` and `network_stopped` (and alongside `jobs_stopped`), wait for `in_flight.wait_empty()` bounded by the remaining `deadline` (from the moment `stopping` became true) BEFORE calling `database.close().await`; log a warning if any tasks are still in flight when the deadline expires.
     - Add tests in `crates/hoard-server/tests/ingest.rs`:
       1. Post-adopt commit failure (e.g., collection deleted between `check_choices` and `ingest::commit` — or triggered via a second concurrent delete / direct DB delete while holding a claim, or invalidating a tag/collection): commit returns error, upload row remains with `blob_id` set, `HEAD` reports full offset, and retrying `POST /api/items` (with valid collections/tags) succeeds with 201 and creates the item without re-uploading!
       2. Multi-upload commit where the 2nd upload fails adopt after rename (using `BlobStore::fail_sync_after_rename_once`): returns 500, 2nd upload row is forgotten, 1st upload row keeps its `blob_id` and can still be committed.
       3. Server shutdown while a commit is in flight (using a `BlobStore::removal()` or claim/gate to hold the commit mid-flight until `stop` begins, then releasing): `Server::run` waits for the commit to finish before closing the DB, leaving the item committed and no orphaned upload row.

5. **OpenAPI binary bodies (#117)**
   - In `crates/hoard-server/src/api/mod.rs` (or a small `Binary` struct in `crates/hoard-api/src/lib.rs` / `crates/hoard-server/src/api/mod.rs`):
     - Define `struct Binary;` with `impl utoipa::PartialSchema for Binary` returning `ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)).format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary))).into()` and `impl utoipa::ToSchema for Binary {}`.
     - Replace `body = Vec<u8>` in `crates/hoard-server/src/api/media.rs` (`item_file` 200/206, `item_thumbnail` 200/206) and `content = Vec<u8>` in `crates/hoard-server/src/api/uploads.rs` (`upload_bytes` PATCH) with `inline(Binary)`.
     - Run `cargo xtask openapi` to regenerate `crates/hoard-api/openapi.json`.
     - Add a unit test in `crates/hoard-server/src/api/mod.rs` asserting that `item_file` (200, 206), `item_thumbnail` (200, 206), and `upload_bytes` (requestBody) all have `{"type": "string", "format": "binary"}`.

## Decisions made here

- **#96 (2026-12-14, owner):** Record `blob_id` on the `uploads` row as soon as each file is adopted (migration `0015-uploads-blob`), keep `reconcile` and `purge` from removing blobs held by live upload rows, and let a retried commit reuse the stored blob without re-uploading; keep `forget` for failures where a file moved before `blob_id` could be recorded. Written into `docs/design/server.md` (Jobs, Uploads, Ingest).
- **#57 (2026-12-14, owner):** Prune `pairing_codes` rows with `expires_at <= now - 24h` (`PRUNE_AFTER_MS`) at `Server::open` and on the hourly sweep task in `Server::run`, without adding a new job kind. Written into `docs/design/auth.md` (Pairing) and `docs/design/server.md` (Command line, Uploads).
- **#218 (2026-12-14, owner):** Take #218 in `server-storage`: track detached commit tasks in flight and await them within `DRAIN_DEADLINE` in `Server::run_draining_for` before closing the database. Written into `docs/design/server.md` (Command line, Ingest).

## State

Approved by the owner, 2026-12-14.
- Implementation completed (`9e35efe`..`1b363df`).
- Step 1 (Acceptance checks): orchestrator ran `fmt`, `clippy -p hoard-api -p hoard-server --all-targets --locked -- -D warnings`, `hoard-api` (27/27), `hoard-server --lib` (426/426), and targeted integration tests (`binary`, `ingest`, `pairing`, `purge`, `shutdown`, `uploads`, `media`, `blobs`, `api`) — all passed.
- Step 2 (CI run `49425227288`): `check`, `deny`, `flatpak-sources`, and `flatpak` all passed; `android` failed on an unrelated flaky test (`GridLogicTest > a_refresh_that_fails_keeps_the_grid_and_is_reported_once`, `TimeoutCancellationException`).
- Steps 3–4 (Scope & Docs): all changed files accounted for (including 1-line `blobs.rs:1414` umask fix in a file already touched).
- Step 5 (Independent review): completed; 2 defects and 4 hardening/test items open, sent back to the implementer:
  1. Defect: `accounts::users::remove` cascades `uploads` rows without running `delete_unreferenced_blob`, permanently leaking `blobs` rows kept alive by an adopted upload when that user is removed.
  2. Defect: `tests/ingest.rs::shutdown_waits_for_an_in_flight_commit_before_closing_the_database` does not prove `Server::run_draining_for` reached `in_flight.wait_empty()` (dropping the HTTP/1.1 `UnixStream` after body read does not cancel the handler, and one `yield_now()` does not wait for `serve` to exit).
  3. Hardening in `src/lib.rs` and `src/api/uploads.rs`: guard timeout warning with `if still > 0`; return `served?` only after draining `in_flight` and calling `database.close().await`; update doc comments on `SWEEP_EVERY` (`src/lib.rs`) and `create` (`src/api/uploads.rs`).
  4. Missing tests: `InFlight` drain-deadline expiry; `Claim::drop` post-send waiter cancellation; missing adopted blob file on commit retry (`500 internal`).

## Next step

Fix the 2 review defects and 4 hardening/test items listed under **State**, verify with targeted `cargo test`, `cargo clippy`, `cargo fmt`, and `cargo xtask openapi` (if API docs change), commit the fixes, and report back to the orchestrator.
