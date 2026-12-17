# Slice: purge-and-media

- Track: `backlog-server-storage`, milestone M2
- Design areas: [server.md](../design/server.md) (Library directory, Blob store, Jobs, Media)
- Issues taken: #120, #122, #123
- Model: large. Every choice is settled below. The hardest thing left to the implementer is the ordering under the blob store's gate: a media read that re-checks under a pin, and reconcile moving files between `b3/` and `held/` under a `Removal` while commits and purges run beside it. A mistake there loses a file or answers 500 at random.

## Goal

A file request that races a purge answers 404. Reconcile moves a file that no row names into a holding folder for 30 days instead of deleting it, and puts a held file back once a row names it again. Purge and reconcile get the hardening the trash-purge review asked for.

## Acceptance checks

- [ ] **#120:** `GET /api/items/{id}/files/{blob}` answers 404 `not_found` when the blob's rows are deleted and its file removed after the request's first check. A test holds a `Removal`, removes the file while the rows still name it, starts the request, and waits for `BlobStore::waiting()` to show `pins == 1` (the request parked for its re-check). It then deletes the item's rows, drops the `Removal`, and gets 404. A twin test leaves the rows in place, drops the `Removal`, and gets 500 `internal`. Shown by `cargo test -p hoard-server --test media`.
- [ ] **#122, hold:** reconcile removes no file from `blobs/b3/` that no row names. It moves the file to `blobs/held/<64 hex>` and sets its modified time to the moment of the move; the stray thumbnails are still deleted. Shown by a `reconcile` unit test: after a run, the file sits in `held/` and is gone from `b3/`, and `BlobStore::read` gives `None`.
- [ ] **#122, put back:** when a `blobs` row (or an adopted `uploads.blob_id`) names a blob whose file is missing from `b3/` but is in `held/`, reconcile moves it back, and the blob reads again. A row whose file is in neither place is still logged as an error. Shown by a `reconcile` unit test.
- [ ] **#122, expiry:** each reconcile run deletes the held files whose modified time is more than 30 days (`blobs::HELD_FOR`) before now, and keeps the newer ones. Shown by a `reconcile` unit test that backdates one held file's modified time to 31 days ago and another to 29 days ago.
- [ ] **#122, open:** `BlobStore::open` makes `blobs/held/` (mode 0700) and does not empty it. Shown by a `blobs` unit test that holds a file, reopens the store, and finds the file still held.
- [ ] **#123.1:** a test holds a `Removal` and sees a commit park on the pin before it adopts. Already true: `tests/ingest.rs::a_failed_post_adopt_commit_keeps_the_upload_and_reuses_the_blob_on_retry` waits for `pins == 1` under a held `Removal`. Its comment says that it also guards #123.1.
- [ ] **#123.2:** `tests/jobs.rs::opening_a_library_recovers_its_jobs` reads `… FROM jobs WHERE kind = 'gone'`.
- [ ] **#123.3:** a reconcile run publishes 16 progress events, `(16, 256)`, `(32, 256)` … `(256, 256)`, not 256. Shown by a `reconcile` unit test that reads the job's events.
- [ ] **#123.4:** reconcile goes on past a file it cannot move to `held/` (or back, or expire), logs each one, works every folder, and then fails retryably, naming how many it could not handle. Shown by a `reconcile` unit test with an injected failure.
- [ ] **#123.5:** `Thumbnails::list` logs a name that is not a thumbnail of that folder with `tracing::warn!`, as `BlobStore::list` does, and skips it. Shown by a unit test that a stray name is skipped.
- [ ] **#123.9:** `BlobStore::remove` (and the new `hold`, `put_back` and `expire_held`) check that the `Removal` belongs to this store with `assert!`, not `debug_assert!`.
- [ ] **#123.6, .7, .8 handled:** point 6 (a long adopt holds the pin) is filed as a new issue, as the owner chose. Point 8 (a purge batch may outlive `Database::close` in an in-process reopen) is filed as a new issue. Point 7 is dropped in the close-out commit with its reason: progress is designed not to be stored, and reconcile catches what a purge could not remove.
- [ ] `docs/design/server.md` and decision record 0074 describe the holding folder as built. Clippy and fmt pass on `hoard-server` with no new fixed wait, and CI passes.

## Out of scope

- Hashing an upload before taking the pin (#123.6): a new issue.
- Keeping purge's detached batch from outliving `Database::close` (#123.8): a new issue.
- An admin endpoint or command to list, restore or empty `held/`: not asked for. Putting the newer database back is the way to restore (the "put back" check above).
- Hashing stored files against their names: an existing issue, unchanged.
- Purge itself keeps deleting the files of the items it purges: that removal is deliberate, so nothing is held.

## Plan

Follow the existing patterns in `crates/hoard-server/src/blobs.rs` (blocking file work through `blocking`, `sync_dir` after every rename or delete, the `Removal` guard as a parameter) and in `src/reconcile.rs` (one task per folder, `Failure::retry`).

1. **The holding folder (`src/blobs.rs`)**
   - Add `const HELD: &str = "held";`. `open_folders` creates `blobs/held/` (mode 0700, like the shards; an existing one keeps its mode) and makes it durable. It is not emptied, unlike `tmp/`.
   - Add `pub const HELD_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);`.
   - `Inner::held_path(&BlobId) -> PathBuf`: `blobs/held/<64 hex>`.
   - `pub async fn hold(&self, id: &BlobId, removal: &Removal) -> Result<bool, Error>`: renames the blob's file into `held/`, replacing any held file of that name (same bytes). It then sets the moved file's modified time to now: open it read-only and call `File::set_modified(SystemTime::now())`; the owner may do that on a mode-0400 file. Last, `sync_dir` both `held/` and the shard. It answers `Ok(false)` when the file was not in `b3/` (`NotFound`).
   - `pub async fn put_back(&self, id: &BlobId, removal: &Removal) -> Result<bool, Error>`: renames `held/<hex>` back to its shard and syncs both folders. It answers `Ok(false)` when nothing is held under the ID.
   - `pub async fn held(&self) -> Result<Vec<(BlobId, SystemTime)>, Error>`: the held blobs with their modified times. It skips and warns about a name that is not 64 hex digits, as `list` does.
   - `pub async fn expire_held(&self, id: &BlobId, removal: &Removal) -> Result<bool, Error>`: deletes `held/<hex>` and syncs the folder.
   - Turn `remove`'s `debug_assert!` into `assert!`. Factor the check into `fn check(&self, removal: &Removal)`, which all four call.
   - Test seam: a `#[doc(hidden)] pub fn fail_next_hold(&self)` hook (an `AtomicBool` on `Inner`, like `fail_sync_after_rename`) that makes the next `hold` return `io::Error::other("injected hold failure")` before renaming. It serves #123.4's test.
   - Unit tests: hold then read gives `None`; `put_back` then read gives the bytes; hold of a missing blob gives `false`; `held()` lists with times; a reopen keeps the held file; `expire_held` deletes the file.

2. **Reconcile (`src/reconcile.rs`)**
   - Per folder, under the `Removal` as now: for each stored blob that no row names, call `blobs.hold` in place of `remove` and log at `info` ("moved the stored file of {blob}, which no row names, to held/"). For each row whose file is missing, try `blobs.put_back`. If that gives `true`, log at `info`; if it gives `false`, log the existing error. Stray thumbnails are deleted as now.
   - After the 256 folders, in a task of its own under one `Removal`: list `held()`, and call `expire_held` for each blob whose time is older than `SystemTime::now() - HELD_FOR`. This step does not re-check rows. A held blob a row names again was already put back by its folder's pass.
   - A failure to hold, put back, expire or remove a thumbnail is logged with `tracing::error!` and counted; the run goes on. A failure to list a folder or read the rows still fails at once, as now. At the end, if the count is above 0, return `Failure::retry(format!("could not tidy {n} files of the blob store; the log names them"))`. The `reconcile` per-folder function returns its count instead of failing.
   - Progress: `context.progress(u64::from(folder) + 1, FOLDERS)` only when `(folder + 1) % 16 == 0`.
   - Update the module comment.
   - Unit tests (in the existing `tests` module, with its `Library` helper): a stray is held and does not read; a row whose file is held is put back; a held file backdated 31 days is expired and one at 29 days is kept (backdate with `File::set_modified` on the held path, found through a new `#[doc(hidden)] pub fn held_path(&self, &BlobId) -> PathBuf`); a `fail_next_hold` run goes on to the other strays and fails retryably with the count; a run's progress events are exactly the 16 listed above.

3. **Media (`src/api/media.rs`, `file`)**
   - When `state.blobs.read(&blob)` gives `None` (or an error), take `let _pin = state.blobs.pin().await;`, then call `referred(&state, &principal, id, blob)` again; `?` turns a reference that is gone into 404. If it still refers, read once more under the pin: bytes answer as normal, and `None` gives the existing `internal` error and log. The reasoning goes in a comment: under a pin no removal is running, so a purge's write and its removals have both finished, and the re-check sees where things settled.
   - Tests in `crates/hoard-server/tests/media.rs`: the 404 and 500 twins described in the acceptance check. They use `server.state().blobs.removal()`, `BlobStore::remove` under it, `waiting().wait_for(|w| w.pins == 1)`, and a direct database write that deletes the item (`DELETE FROM items WHERE id = ?`, which cascades) for the 404 case. Follow `tests/ingest.rs`'s pattern of spawning the request and waiting on `waiting()`.

4. **Small hardening**
   - `crates/hoard-server/tests/jobs.rs::opening_a_library_recovers_its_jobs`: add `WHERE kind = 'gone'` (#123.2).
   - `src/thumbnails/mod.rs::list`: `tracing::warn!("{} is not a thumbnail and is left alone", …)` for a skipped name (#123.5), with a unit test that a stray name is skipped.
   - The comment in `tests/ingest.rs` named in #123.1.

5. **Documentation** (the orchestrator wrote these with the plan; the implementer makes them match what was built)
   - `docs/design/server.md`: Library directory (`blobs/` holds `held/`), Blob store (holding, putting back, `held`, `expire_held`, the assert), Jobs (`reconcile`: hold, put back, expire, coarser progress, going on past failures), Media (the re-check under a pin).
   - `docs/decisions/0074-reconcile-holds-what-no-row-names.md`, with its line in `docs/decisions/README.md`'s index.

## Decisions made here

- **#122 (owner, 2026-12-16):** reconcile moves a file that no row names into `blobs/held/` instead of deleting it, deletes held files 30 days after the move, and puts a held file back once a row names it again. This was chosen over refusing to remove past a threshold, and over both together. Written into `docs/design/server.md` (Library directory, Blob store, Jobs) and decision record 0074.
- **#123.6 (owner, 2026-12-16):** a long adopt holding the pin is filed as its own issue, not fixed here.
- **Thumbnails of a held blob (owner, 2026-12-16, after the review):** reconcile keeps the thumbnails of a held blob in `derivatives/` and deletes them only when the held file expires, so a file put back comes back with its thumbnails. Chosen over remaking them on put-back, and over leaving them lost. Written into `docs/design/server.md` (Jobs, Blob store) and decision record 0074.

## State

Approved by the owner, 2026-12-16. Steps 1 to 5 are built and committed: the holding
folder in `blobs.rs`, reconcile (hold, put back, expire, going on past failures, progress
every 16th folder), the media re-check under a pin with its two tests, the small
hardening, and `docs/design/server.md` brought to the code. Clippy and fmt pass on
`hoard-server`.

- Orchestrator's check: the acceptance checks' tests pass locally (lib `reconcile`/`blobs`/`thumbnails` 80, `media` 14, `ingest` 21, `jobs` 3, `purge` 6); scope matches the plan. The independent review (extra-large model) ran once; its findings are below, to be fixed in one round. That round is not reviewed again ("Not verified").

## Next step

Implementer: fix these review findings, each test-first, then report.

1. **Defect: a held file can keep its old modified time** (`blobs.rs`, `Inner::hold`). The rename happens before the stamp, so a failure or a kill between the two leaves `held/<hex>` with the blob's original time. That file is expired by the same run's (or the next start's) expiry. Fix: stamp the file while it is still in `b3/` (open read-only, `set_modified(now)`, then `sync_all` on that handle so the time is durable), and only then rename and sync both folders. A file is never in `held/` unstamped. Test: hold a blob whose file was backdated 31 days before holding (`File::set_modified` on `local_path`), run reconcile, and the held file survives the run's expiry.
2. **Defect: expiry deletes a held file whose put-back failed in the same run** (`reconcile.rs`, `expire`). Fix: the folder passes collect the blobs whose `put_back` returned `Err`, and `expire` skips them. Add a `#[doc(hidden)] pub fn fail_next_put_back(&self)` seam on `BlobStore`, like `fail_next_hold`. Test: a held file backdated 31 days that a row names, with `fail_next_put_back`. The run fails retryably, the file is still held after the run, and the next run puts it back. Correct the module comment and `server.md` (Jobs), which say rows need not be read at expiry.
3. **Owner's decision: thumbnails stay with a held blob.** Reconcile no longer deletes the thumbnails of a blob that is held: one it holds in this run, or one already in `held/`. `expire` removes the thumbnails (`Thumbnails::remove`) along with each held file it deletes, and a failure there is counted like the others. A thumbnail whose blob has neither a row nor a held file is still deleted. Tests: after a hold the thumbnail is still there; after put-back it is still there; after expiry it is gone. Update `server.md` (Jobs; the Thumbnails store's `remove` line if needed) and decision record 0074's Decision and Consequences: thumbnails are kept with the held file and deleted with it, so a put-back restores the item whole. 0074 is not merged yet, so it may be edited.
4. **Hardening:** (a) a test that `remove` with another store's `Removal` panics, beside the `hold` one; (b) `held()` skips and warns about an entry that is not a regular file (a directory with a 64-hex name), so expiry does not fail on it every run; (c) `Reconcile::run` checks `context.is_stopping()` after the last folder and gives up with `Failure::stopped()` before the expiry step.

Then run the tests of what changed, clippy on `hoard-server` and `cargo fmt --all --check`, commit, and report as before.
