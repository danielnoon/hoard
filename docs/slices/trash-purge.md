# Slice: trash-purge

- Track: serving-and-purge, milestone M1
- Design areas: [server.md](../design/server.md) (Blob store, Jobs, Derivatives, The
  commit, HTTP API, Building on the server), [auth.md](../design/auth.md) (The API),
  [data-model.md](../design/data-model.md) (State)
- Model: large. The hardest decision left to the implementer is the ordering between a
  commit and a purge or reconcile over the same blob (the gate, the writer and the file
  removals), where a mistake leaves a row naming no file; the plan fixes the order, but
  getting it right in code and in a test that forces the interleaving is subtle.

## Goal

An admin empties the Trash: a `purge` job deletes the items trashed up to that moment
and removes the blobs nothing references any more with their thumbnails, never under a
commit of the same bytes; a `reconcile` job, at start and daily, removes stored files and
thumbnails no row names and logs rows whose file is missing.

## Acceptance checks

- [x] `POST /api/trash/empty` needs `empty_trash`: an admin (and the owner over the
  socket) gets 202 with `{"job": <id>}`; an editor 403; no token 401. The job's row is
  enqueued in the request's write (`tests/purge.rs`).
- [x] The purge deletes every item whose `trashed_at` is at or before the request's time,
  with its pages, versions, attachments, tags, collection memberships and field values;
  it keeps an item restored before the job reaches it and one trashed after the request
  (`tests/purge.rs` and `purge`'s unit tests).
- [x] A blob that a purged item referred to is removed (its row, its file, both
  thumbnails) only when no version or attachment of any remaining item refers to it; a
  blob shared with an item outside the Trash, as a version or an attachment, is kept with
  its thumbnails (unit tests).
- [x] The purge works in batches of at most 500 items, each one write, reports
  `progress(done, total)` after each, counting only items that are not sensitive (owner,
  2026-12-09, after review: job events reach every stream unfiltered), gives up between batches when the server is
  stopping (`Failure::stopped`), and running it again after any batch finishes the rest
  (unit tests).
- [x] Each batch publishes `items_changed` with its items and places `[trash]`: the
  sensitive ones in a notice of their own with `hidden` true, the device the one that
  asked for the emptying (`tests/purge.rs`, reading the event stream).
- [x] **The gate.** While a commit holds its pin, a purge batch waits; a blob the commit
  made referenced again before releasing the pin keeps its row and its file after the
  batch. A test forces this order: pin, adopt bytes the store already holds, start the
  purge, write the item, drop the pin; then the file and the row are there and the new
  item is served by `GET /api/items/{id}/files/{blob}` (`tests/purge.rs`).
- [x] `BlobStore::remove` cannot be called without the exclusive guard (it takes
  `&Removal`): shown by the signature, and the store's tests updated.
- [x] Reconcile removes a file in `blobs/` that no row names and a thumbnail whose blob
  has no row, keeps every file a row names, logs an error naming each row whose file is
  missing and still succeeds, and works one of the 256 folders at a time under the
  exclusive guard (unit or integration tests).
- [x] Reconcile is enqueued when the server opens a library and every 24 hours while it
  runs, and never while one is queued or running (`jobs::enqueue_unless_pending`, unit
  tests; `tests/purge.rs` sees one queued after `TestServer::start`).
- [x] `crates/hoard-api/openapi.json` regenerated; `cargo xtask check` passes.
- [x] server.md, auth.md and data-model.md describe what was built.

## Out of scope

- The core's call and the developer client's command for `empty_trash`: the track adds
  them before its pull request. Until then `empty_trash` sits in
  `hoard_core::api::NOT_HERE`, owned by `serving-and-purge`.
- Deleting one item from the Trash for good: the Trash offers Restore and Empty only
  ([interaction.md](../design/interaction.md)).
- Hashing stored files against their names: a verify job, an issue (owner, 2026-12-09).
- An endpoint to run reconcile, and listing, retrying or dismissing failed jobs
  (issue #41).
- A media request that passed the item check just before a purge removed its blob
  answers `internal`, not `not_found`: an issue, since it needs a request racing a purge.
- Collapsing two emptyings into one job: each request enqueues its own purge; a second
  one finds less to do.

## Plan

Follow [server.md, adding a job kind](../design/server.md#adding-a-job-kind), [adding an
endpoint](../design/server.md#adding-an-endpoint) and [adding to the
schema](../design/server.md#adding-to-the-schema) (no migration is expected: every
reference to `items` cascades and the Trash's partial index on `trashed_at` serves the
batch query; add one only if a query plan shows a scan).

1. **The gate, in `hoard_server::blobs`.** `Inner` gains a `tokio::sync::RwLock<()>`
   (write-preferring, so a waiting removal is not starved by commits). Two guards, both
   owned (`Arc`-based, `Send`, held across `.await`):
   - `pub async fn pin(&self) -> Pin` (shared): held by whoever stores or adopts bytes
     and has not yet committed the row that names them.
   - `pub async fn removal(&self) -> Removal` (exclusive): held while deciding which
     blobs to remove, deleting their rows and removing their files.

   `pub async fn remove(&self, id: &BlobId, _: &Removal) -> Result<bool, Error>`.
   `pub async fn list(&self, folder: u8) -> Result<Vec<BlobId>, Error>`: the blobs stored
   in `blobs/b3/<folder as two hex digits>/`, skipping names that do not parse (logged).
   Order everywhere: gate first, then the database's writer, never the other way round.
2. **The commit holds a pin.** In `api::items::run`, take `state.blobs.pin()` before the
   first `adopt` and drop it after `write_and_publish` returns (with the claims). server.md's
   "What the code around the store must hold to" says the rule.
3. **Thumbnails.** `Thumbnails::remove(&self, blob: &BlobId) -> io::Result<()>` removes
   both sizes (absent is fine); `Thumbnails::list(&self, folder: u8) -> io::Result<Vec<BlobId>>`
   the blobs with at least one thumbnail in that folder.
4. **The jobs' coalescing.** `jobs::enqueue_unless_pending<J: Job>(tx, &job) -> Result<Option<JobId>, db::Error>`:
   enqueues unless a job of `J::KIND` is `queued` or `running`.
5. **`hoard_server::purge`**, a new module:
   - `pub struct Purge { pub until: i64, pub device: Option<i64> }`, `KIND = "purge"`,
     concurrency 1.
   - `pub fn batch(tx: &Transaction, until: i64, limit: usize) -> Result<Batch, db::Error>`
     with `pub struct Batch { pub items: Vec<(ItemId, bool /* sensitive */)>, pub removed: Vec<BlobId> }`:
     the oldest `limit` items with `trashed_at <= until` (by `trashed_at`, then ID); the
     blobs their versions and attachments refer to; delete the items; delete those
     `blobs` rows that nothing refers to any more; return both.
   - `run`: count the items to do (`total`); loop: take `blobs().removal()`, run `batch`
     in one `database().write`, remove each removed blob's file and thumbnails, drop the
     guard, publish, `progress`; stop when a batch is empty; check `is_stopping()`
     between batches. A crash after a batch's write and before its file removals leaves
     files no row names, which reconcile removes.
6. **`hoard_server::reconcile`**, a new module: `pub struct Reconcile;` (`KIND =
   "reconcile"`, concurrency 1). For each folder 0 to 255: take `removal()`; list the
   folder's blobs and thumbnails; read in one `database().read` which of those IDs have
   rows and which rows in the folder's ID range (`id >= 'b3:xx' AND id < next`) exist;
   remove the files and thumbnails no row names; `tracing::error!` each row whose file is
   missing; drop the guard; `progress(folder + 1, 256)`; check `is_stopping()`.
7. **Scheduling reconcile.** `Server::open` enqueues it with `enqueue_unless_pending`
   after recovering the jobs; `Server::run` every `RECONCILE_EVERY` (24 h, a `pub const`
   beside `SWEEP_EVERY`) the same way, in the task that sweeps or one beside it. Register
   both kinds in `jobs::kinds()`.
8. **The endpoint.** `POST /trash/empty` in a new `api::trash` (`operation_id =
   "empty_trash"`, `security(("device" = ["empty_trash"]))`): one write that enqueues
   `Purge { until: now, device: principal's device }` and answers 202 with
   `hoard_api::TrashEmptying { job: i64 }`. Register it; add `("empty_trash",
   "serving-and-purge")` to `hoard_core::api::NOT_HERE`.
9. **Tests.** Unit tests in `purge` and `reconcile` against a migrated in-memory database
   and a scratch store (`Scratch`); `crates/hoard-server/tests/purge.rs` over the socket
   and `device(&paired)` for the endpoint, the events and the gate's forced order (look
   at how `tests/thumbnails.rs` and `tests/ingest.rs` drive and wait for jobs, and reuse
   it). Cover every acceptance check.
10. **Docs.** server.md: the gate under "What the code around the store must hold to"
    and in the commit's steps; `purge` and `reconcile` under Jobs (kinds built; remove
    them and coalescing from "to come" and "not built yet"); `remove`, `list` and the
    guards under Blob store; `Thumbnails::remove`/`list` under Derivatives; the endpoint
    in the HTTP API (a short Trash subsection); the module table. auth.md: the
    endpoint's row. data-model.md's Trash sentence if it no longer matches. Run
    `cargo xtask openapi`.

## Decisions made here

Owner, 2026-12-09, each as recommended; written into
[server.md](../design/server.md#jobs) and its Blob store section:

- Emptying is a `purge` job with a cutoff, started by `POST /api/trash/empty` (202 with
  the job's ID), working in batches; an item restored before its batch is kept, one
  trashed after the request is not purged (over one write that deletes every trashed
  item at once).
- Removal is kept safe beside a commit of the same bytes by an in-process gate: a commit
  holds it shared from its first adopt until its write commits; purge and reconcile hold
  it exclusively per batch (over re-checking files in the commit's write, which loses an
  upload).
- Reconcile does not hash stored files; verifying them is an issue.
- Reconcile runs when the server opens a library and every 24 hours, never with one
  already queued or running; no endpoint.

## State

Built, 2026-12-09: every step of the plan, every acceptance check passing,
`cargo xtask check` passing. Departures, reported to the orchestrator: the reconcile at
start is shown queued after `Server::open` (a running `TestServer` waits until it has
finished, so its job events do not reach the tests); `TestServer::add_item` pins the store;
`tests/events.rs`'s reset test reads sequence numbers relative to its first notice.

finish-slice, by the orchestrator:
1. Acceptance checks: each read against its named test; shown by step 2's run. Not
   verified: the 24-hour tick; times at scale; the gate test shows the job started, not
   that it waited at the gate.
2. Check command: passed on the orchestrator's run (tests/purge.rs 6, purge and reconcile
   unit tests).
3. Scope: every changed file is the plan's or a departure the implementer reported
   (TestServer waits for the start's reconcile; `add_item` pins; `Context::for_test`;
   each batch in a task of its own; tests/events.rs sequence numbers).
4. Documentation: server.md, auth.md, data-model.md match; decision record 0049 written.
5. Review: running on Fable.

## Next step

The implementer fixes the review's findings (Fable, 2026-12-09); each is a defect:

1. **Reconcile at the stop deadline.** `reconcile` holds its `Removal` in the job's future,
   so a job dropped at the deadline releases the gate while a `remove` it began still runs
   on a blocking thread; a commit of the same bytes can then adopt the file just before it
   is unlinked. Run each folder in a task of its own, as `purge` runs each batch, so the
   guard is held until the folder's removals have finished.
2. **Progress counts visible items only** (owner's choice): `purge`'s `total` and `done`
   count only items that are not sensitive; sensitive items are purged but not counted.
   Test it with a mix.
3. **The thumbnails job on a purged item.** `MakeThumbnails::run` fails for good when the
   blob is not stored; when that happens (or the decode fails on a vanished file), read
   the item again and succeed if it is gone. Test it.
4. **Docs.**
   - server.md, Jobs, "What a job is given", and the doc comment on `Context::events`
     say a job's notice has `device: None`. Say it is `None` unless the job acts for a
     device, as `purge` does for the one that asked.
   - server.md, Stopping, and the runner's comment say nothing a dropped job does lands
     after it is written down. Say that `purge` and `reconcile` finish the batch or folder
     they began in a task of their own, which may land after the job is requeued, and
     why that is safe (the job is idempotent; reconcile clears leftovers).
   - The `purge` bullet and the Trash section say an item trashed after the request is
     kept. Say "trashed after the request's millisecond": an item trashed later in that
     same millisecond, or under a wall clock stepped back, is purged.
   - The command-line row lists recovering jobs and enqueueing reconcile before opening
     the blob store; put them in the code's order.
5. `cargo xtask check` passes; commit; keep State and Next step current.
