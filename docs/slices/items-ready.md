# Slice: items-ready

- Track: items-ready, milestone M2
- Design areas: [server.md](../design/server.md) (Jobs, Grids, Items, Search, Events,
  The commit), [data-model.md](../design/data-model.md#state),
  [decision 0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)
- Issues taken: #108 (a second item sharing a first-page blob gets its notice)
- Model: large (Opus). The hardest decision left to the implementer is the job runner's
  ending-write hook: the job's own row and the hook's write in one transaction, what
  happens when that write fails, and the ordering that makes exactly one of `probe` and
  `thumbnails` set the item ready and announce it.

## Goal

A new item is processing, in no grid, search, count or notice, until whichever of its
`probe` and `thumbnails` jobs ends second makes it ready and announces it with the
device that committed it.

## Acceptance checks

- [x] Migration `0012-items-processing.sql` adds `items.processing` (0 or 1, default 0),
  leaves every existing item ready, and remakes the three indexes of `0007-grid-indexes`
  with `AND processing = 0` in their conditions; the unit test that checks the grid
  queries' plans passes with the new conditions (every query it checked is still served
  by its index).
- [x] `items::create` makes an item with `processing = 1`; a test shows such an item is in
  none of: All, the Inbox, the Trash (once trashed), a tag's place, a collection's place,
  a search (every scope), a smart collection's items, a tag's and a collection's
  `item_count`, a tag suggestion's `item_count`, a grid's `total` and `until`.
- [x] `GET /api/items/{id}` answers a processing item with `"processing": true` and a
  ready one with `false`; `hoard_api::Item::processing` is in the checked-in OpenAPI
  document (`cargo xtask openapi` regenerated).
- [x] `jobs::Job` has the ending hook; scripted-kind tests in `jobs::tests` show it runs
  in the write that ends a job on success and on failing for good, never on a retry or a
  requeue; what it answers is published only after that write commits; a hook whose
  write fails leaves the job retried, not ended.
- [x] `Probe` and `MakeThumbnails` carry `device` (`#[serde(default)]`, so a payload
  without it reads as `None`); `ingest::enqueue_jobs` takes the committing device.
- [x] Ready, tested through the jobs: with probe ending first, then thumbnails, and the
  other order, the item becomes ready in the second's ending write and exactly one
  `items_changed` names it, with the committing device, its places and `hidden` = its
  sensitivity; a job failed for good counts as ended; an item purged while processing
  is left alone (no error, no notice).
- [x] #108: two items whose first page shares a blob each become ready and each get
  their own notice, the second's thumbnails job finding the files already made.
- [x] The ready sweep: `Server::open` makes ready every processing item with no queued
  or running `probe` or `thumbnails` job, and publishes nothing; a test shows a
  processing item with no jobs is ready after open, and one with a queued job is not.
- [x] No notice names a processing item: tests show none for `POST /api/items` `existing`
  or `restored` on a processing match, `PATCH /api/items/{id}`, `PATCH
  /api/items/{id}/tags`, `PATCH /api/items/{id}/fields`, `PATCH
  /api/collections/{id}/items` filing one, the probe changing one, and the purge of a
  trashed processing one. The thumbnails job publishes nothing of its own.
- [x] Becoming ready sets neither `changed_at` nor `changed_by`.
- [x] Tests that relied on a fresh item being visible at once still pass: fixtures that
  write items straight to the database make them ready with `items::make_ready`; tests
  that commit through the API wait for the item's ready notice (an event, never a fixed
  time, decision 0056).
- [ ] `cargo test -p hoard-server`, `cargo test -p hoard-core` for the test files touched,
  `cargo clippy -p hoard-server -p hoard-api -p hoard-core` and `cargo fmt --all` pass
  locally; CI's full check passes on the pushed head.

## Out of scope

- The core's upload list waiting for ready, `finishing`: slice `upload-waits-ready`.
- Any client screen change; the GNOME grid's thumbnail 404 handling: slice `gnome-grid`
  (track `gnome-library`).
- Listing, retrying or pruning failed jobs (#41); re-probing (#106).
- Every other finding of the 2026-12-11 realtime audit (#191-#195).
- The wtag import and fetch-by-URL, which do not exist yet; they will call
  `items::create` and `ingest::enqueue_jobs` as the design says.

## Plan

All server code is in `crates/hoard-server`. The design files already describe the
target (written by the pivot, PR #190); bring them to the code only where a name below
differs from what they say.

1. **Migration** `migrations/0012-items-processing.sql`, registered as the others are
   (`db/migrations.rs`): `ALTER TABLE items ADD COLUMN processing INTEGER NOT NULL
   DEFAULT 0 CHECK (processing IN (0, 1))`; drop and recreate `items_all_by_added`,
   `items_inbox_by_added`, `items_trash_by_trashed` with the same columns and
   `AND processing = 0` appended to each condition. A comment says why, as 0007's does.
2. **Items** (`items/mod.rs`): `create` inserts `processing = 1`. New
   `pub fn make_ready(tx: &Transaction, item: ItemId) -> Result<Option<State>, Error>`:
   `UPDATE items SET processing = 0 WHERE id = ?1 AND processing = 1 RETURNING inbox,
   sensitive, trashed_at`, answering the state when it changed a row, `None` otherwise
   (already ready, or gone). It does not touch `changed_at`/`changed_by`. `State` gains
   `processing: bool`, read wherever `State` is read (`items::state`), so publishers can
   test it. `find` reads `processing` into `hoard_api::Item`.
3. **API type** (`crates/hoard-api/src/lib.rs`): `Item` gains `pub processing: bool`,
   after `sensitive`, with a doc comment: "Whether the item is still being processed: it
   is in no list until it is ready." Regenerate the OpenAPI document with `cargo xtask
   openapi`. Fix every struct literal of `Item` (e.g. `hoard-core/src/viewer/tests.rs`)
   with `processing: false`.
4. **Filters.** Add `processing = 0` (spelled as the indexes spell it, `items.`-qualified
   where the query joins) to: `items::grid::Place::condition` for every place, and the
   collection-order clause in `Statements::clauses`; `search::conditions`; `tags::item_count`;
   `collections::item_count`. Smart collections and suggestions go through these. Keep
   the place condition spelled exactly as the partial index so the planner matches it.
5. **The ending hook** (`jobs/mod.rs`, `jobs/runner.rs`). Add to `Job`:
   ```rust
   /// Writes in the transaction that ends this job, after its own row is written, on
   /// success and on failing for good alike; never on a retry or a requeue. What it
   /// answers is published on the event hub once that transaction has committed.
   fn ended(&self, tx: &Transaction<'_>) -> Result<Option<ItemsChange>, db::Error> {
       let _ = tx;
       Ok(None)
   }
   ```
   `Kind` gains an erased `ended: fn(&str, &Transaction) -> Result<Option<ItemsChange>,
   db::Error>` that deserializes the payload again (`run` consumes the job). Thread the
   claimed job's payload and the hub (`Events`) to `finish`. In `finish`, for
   `Succeeded` and `Failed`, the write is `record(...)` then the hook, in one
   transaction; after it commits, publish the hook's change with `events.items_changed`,
   then send the job event as now. If that write fails, the job has not ended: write it
   down as `Retrying` (the error is the write's, the delay from the attempt as any retry)
   in a plain write with no hook, whatever the attempt count, and send that event; if
   that write fails too, log and leave the row running, as now. A payload that no longer
   deserializes in the hook is a logged error and no change, not a failure. A job the
   runner fails itself (recovery, unknown kind) runs no hook.
6. **Ready** (`items/ready.rs`, a new module beside `grid.rs` and `order.rs`): `pub fn
   end_job(tx, item: ItemId, device: Option<i64>) -> Result<Option<ItemsChange>,
   db::Error>`: if any `probe` or `thumbnails` job for `item` is `queued` or `running`
   (`json_extract(payload, '$.item') = ?1`), `None`; else `make_ready`, and when it
   answers a state, `Some(ItemsChange { items: vec![item], places: state.places(),
   device, hidden: state.sensitive })`. Writes are one at a time and each job's own row
   is written before its hook runs, so whichever ending write comes second sees the
   other ended and the `processing = 1` guard makes one notice. `pub fn sweep(tx) ->
   Result<usize, db::Error>`: one `UPDATE items SET processing = 0 WHERE processing = 1
   AND NOT EXISTS (...same job test...)`. Both use the job kind names from
   `Probe::KIND` and `MakeThumbnails::KIND`.
7. **Probe and thumbnails.** `Probe { item, time_zone, device: Option<i64> }` and
   `MakeThumbnails { item, device: Option<i64> }`, `device` with `#[serde(default)]`.
   Both implement `ended` as `ready::end_job(tx, self.item, self.device)`. The probe's
   own notice is published only when the state it read in its write is ready
   (`!state.processing`). The thumbnails job's own notice is removed: its run publishes
   nothing (its item's announcement is the hook's, which is what delivers #108).
   `ingest::enqueue_jobs(tx, item, time_zone, device)` passes the committing device;
   `POST /api/items` passes the caller's.
8. **Sweep at open** (`lib.rs`, `Server::open`): after `Jobs::recover`, one write running
   `items::ready::sweep`; a failure is a start error as the recovery's is.
9. **Publishers leave out processing items.** `api/items.rs`: the commit's notice for
   `existing`/`restored` only when the match is ready; `PATCH /api/items/{id}`, `/tags`,
   `/fields` publish nothing when the item is processing (read `processing` in the state
   the write already reads). `api/collections.rs` `PATCH /api/collections/{id}/items`
   leaves processing items out of its notice's `items` (and publishes nothing if none
   is left). `purge.rs` leaves processing items out of each batch's notices (read
   `processing` with `id, sensitive` in `OLDEST`).
10. **Tests.** Unit tests beside each change, following the module's existing tests:
    the migration (an item inserted before it is ready after; index plans), `items`
    (`create` processing; `make_ready` answers state once then `None`; changed fields
    untouched), `grid`/`search`/`tags`/`collections` (a processing item absent from each
    list and count, present once `make_ready`), `jobs::tests` (hook with scripted kinds:
    success, failed for good, retry, requeue, hook write failing), `ready` (both orders;
    failed job; purged item; #108 shared blob through real jobs, as
    `thumbnails`'s tests run them), the sweep through `Server::open` in
    `tests/` (as existing open tests do), and the publishers (subscribe to the hub, make
    the change, then make a ready change and assert the first notice received is the
    ready one: an event to wait for, never a timeout). Fixtures that insert items
    straight into the database (`tests/support/mod.rs` of `hoard-server` and of
    `hoard-core`, and module test helpers) call `items::make_ready` unless the test is
    about processing. Tests that commit through the API and then read a list wait for
    the item's ready `items_changed` on the event stream before reading.
11. **Docs.** Check `server.md` (Jobs, Items, Events, The commit, Adding a job kind:
    mention `ended`) and `data-model.md#state` against the code and correct any name
    that differs.

## Decisions made here

None yet.

## State

Approved by the owner, 2026-12-11. Built, 2026-12-11: every step of the plan is in the
code with its tests; `cargo test -p hoard-server`, the touched `hoard-core` tests,
`cargo clippy -p hoard-server -p hoard-api -p hoard-core --all-targets` and `cargo fmt
--all --check` pass locally; the OpenAPI document is regenerated; `server.md` is brought
to the code. Departures from the plan, for the orchestrator to judge:

- `purge`: the Trash's partial index now holds ready items only, so `OLDEST` reads ready
  items by the index and a batch with room left is filled with processing ones from a
  second query (`PROCESSING`, no index). Processing items go after the ready ones and
  are left out of the notices and of the progress count (`COUNT` gained
  `processing = 0`, which keeps it on the index). `server.md` says so.
- `ingest::Commit` gained `device`, to reach `enqueue_jobs` from `POST /api/items`.
- `items::make_ready` answers `rusqlite::Result`, not `items::Error`.
- `items::ready::sweep` is a loop over the processing items (`end_job`'s test, then
  `make_ready`) in one write, not one `UPDATE`: the payload names the item as text.

Orchestrator, 2026-12-11: acceptance checks re-run locally by named test files (all
pass); departures accepted; scope matches the plan. Review (Fable) found no defect;
three hardening findings, below, to fix now; the fixes are not reviewed again.

## Next step

Implementer: fix the review's three findings, then report.

1. **Index the pending-job test.** `items/ready.rs` `PENDING` (used by `end_job` and
   `sweep`) scans every `jobs` row, failed ones included, inside the single writer: a
   bulk add of N items costs about 4N² `json_extract` calls. In migration
   `0012-items-processing.sql` add an expression index over the job's item for the
   `probe` and `thumbnails` kinds (partial on those kinds, and on `state IN ('queued',
   'running')` if the planner can use it), spelled exactly as `PENDING` spells its
   expression, and a partial index `items (id) WHERE processing = 1` that serves the
   sweep's `SELECT ... WHERE processing = 1` and purge's `PROCESSING`. Add a plan test
   (as `grid`'s index test does) showing `PENDING`, the sweep's item query and
   `PROCESSING` each use their index.
2. **`tests/probe.rs`** `a_probe_that_changed_a_ready_item_publishes_one_notice_and_one_that_did_not_none`
   / `notices_until`: it stops at any probe `succeeded`, so a late `succeeded` of the
   commit's own probe can end it before the re-probe publishes. Wait for the re-enqueued
   job's own ID.
3. **`tests/thumbnails.rs`** `making_files_for_a_ready_item_publishes_nothing`: the loop
   breaks on the first `succeeded` of any job, so it can pass vacuously. Break on the
   re-run job's ID.
