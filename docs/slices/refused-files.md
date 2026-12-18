# Slice: refused-files

- Track: formats-server, milestone M2
- Design areas: [server.md](../design/server.md#from-a-file-to-a-ready-item) (Refusing,
  Jobs, Events, Errors), [decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)
- Issues taken: #198 (its purge part; the hidden part is accepted and written down)
- Model: large. The hardest decision left to the implementer is changing the jobs
  runner's ending contract (`Job::ended` learns whether the job failed and answers a
  notice of either kind) without breaking `purge`, `reconcile` or `thumbnails`, and the
  sweep's choice between ready and refused from the jobs table.

## Goal

A refusal is told and is the only other ending: every stream that would have heard of
the item becoming ready hears of its refusal with the reason, a `probe` that fails for
good or that the runner fails itself refuses its item, and a device that missed the
notice reads the reason from the item.

## Acceptance checks

- [ ] `hoard_api::ServerEvent::ItemRefused { item, reason, device }` with
  `RefusalReason { NotMedia, NotConvertible, Unknown }` (`Unknown` as `Kind`'s, never
  sent), in the OpenAPI document (`cargo xtask openapi`).
- [ ] Through the API (`tests/probe.rs`): a stream open while a text file is committed
  receives `item_refused` with that item, `not_media` and the committing device, and
  never an `items_changed` naming it. A stream of a user who does not see sensitive
  items does not receive it for a sensitive item; one that does, does (unit test of the
  hub, as `items_changed`'s `hidden` is tested).
- [ ] After that refusal, `GET /api/items/{id}` answers 410 with code `not_media`; for a
  sensitive refused item, 410 to a principal who sees sensitive items and 404 to one
  who does not; an ID never used still answers 404.
- [ ] A `probe` that fails for good on a processing item (a scripted `ffprobe` that
  exits with a code that is retryable, its last attempt; or the missing-program
  permanent failure) deletes the item in the write that ends it, keeps a
  `refused_items` row with `not_convertible`, publishes `item_refused`, and enqueues no
  `thumbnails`. A probe that fails for good on a ready item refuses nothing.
- [ ] The ready sweep: a processing item with no pending `probe` or `thumbnails` job is
  made ready when a failed `thumbnails` job names it, and otherwise refused with
  `not_convertible` (its rows deleted, a `refused_items` row kept, nothing published)
  (`items::ready` unit tests).
- [ ] The probe's own refusal (format-set's path) keeps a `refused_items` row with
  `not_media` for a file `ffprobe` refuses or that is neither, and `not_convertible`
  for a version with no local file, and publishes `item_refused`.
- [ ] `reconcile` deletes `refused_items` rows older than 30 days and keeps newer ones
  (unit test on its manual clock or a passed-in time, as its held-file expiry is
  tested).
- [ ] #198: a `purge` batch that deletes a processing item names it in its notice, a
  sensitive one in the `hidden` notice (`tests/purge.rs` or `purge`'s unit tests).
- [ ] Migration `0018-refused-items` makes `refused_items` STRICT, `WITHOUT ROWID`; the
  migrations test passes.
- [ ] `hoard-core` and the apps build with the new event and codes, which they treat
  as they treat an event or code they do not know (CI).
- [ ] server.md says what was built: Jobs (`probe`, Ready, the ready sweep,
  Finishing's `ended`, `reconcile`), Events (the `item_refused` row, publishing),
  Errors (`not_media`, `not_convertible`, 410), and "Not built yet" without this
  slice's part. CI green on the head commit.

## Out of scope

- The core acting on `item_refused` and on the 410 (the upload list's `NotMedia` and
  `NotConvertible`): `vm-formats`.
- Removing the files of an item refused by a failed job or by the sweep at once: left
  to `reconcile` (owner, 2026-12-17).
- An item hidden while processing from an uploader who does not see sensitive items:
  accepted (#198, owner 2026-12-17).
- `convert` refusing: `convert-pictures` uses this slice's refusal with
  `not_convertible`.
- Other item endpoints (`PATCH`, media) answering 410 for a refused item: they keep
  404.

## Plan

1. **Migration `0018-refused-items`**: `refused_items (item_id BLOB PRIMARY KEY CHECK
   (length(item_id) = 16), reason TEXT NOT NULL CHECK (reason IN ('not_media',
   'not_convertible')), sensitive INTEGER NOT NULL CHECK (sensitive IN (0, 1)),
   refused_at INTEGER NOT NULL) STRICT, WITHOUT ROWID`, plus an index on `refused_at`
   for the pruning. Its line in `MIGRATIONS`.
2. **API types** (`hoard-api`): `RefusalReason` (snake case, `#[serde(other)] Unknown`
   skipped on serializing, as `Kind`), `ServerEvent::ItemRefused { item: ItemId,
   reason: RefusalReason, device: Option<i64> }`, `ErrorCode::NotMedia` and
   `ErrorCode::NotConvertible`, both 410 in `ApiFailure::status`. Regenerate
   `openapi.json`. In `hoard-core`, add whatever arms the new variants need so that it
   compiles, doing what it does for `unknown`.
3. **Refusing writes the record.** `items::refuse::refuse(tx, item, reason) ->
   Result<Option<Refused>, db::Error>` where `pub struct Refused { pub removed:
   Vec<BlobId>, pub sensitive: bool }`: reads `processing` and `sensitive`, deletes as
   now, inserts the `refused_items` row (`refused_at` the write's time, as other rows'
   `*_at` are set). A crate-level `RefusalReason` is `hoard_api::RefusalReason`.
4. **The hub**: `events::Refusal { item, reason, device, hidden }` and
   `Events::item_refused(Refusal)`, filtered by `hidden` exactly as `items_changed` is.
5. **The runner's ending contract** (`jobs/mod.rs`, `runner.rs`): `Job::ended(&self,
   tx, outcome: Outcome) -> Result<Option<Notice>, db::Error>` with `pub enum Outcome
   { Succeeded, Failed }` and `pub enum Notice { Items(ItemsChange), Refused(Refusal) }`
   (in `events`), published after the commit by the hub's matching call. `thumbnails`
   and the default implementation ignore `outcome`; `thumbnails` wraps its change in
   `Notice::Items`. Update `ended_erased` and the runner's tests.
6. **`probe`**: `Probe::ended` on `Outcome::Failed` for a processing item calls
   `refuse(tx, item, NotConvertible)` and answers `Notice::Refused` with the payload's
   device, enqueueing no `thumbnails`; files are left to reconcile. On success (or a
   failure on a ready or gone item) it does what it does now. The probe's own refusal
   task passes `NotMedia` (a file `ffprobe` refused, or `judge` answering `Neither`) or
   `NotConvertible` (no local file), and publishes `item_refused` with its payload's
   device after its write.
7. **The sweep** (`items::ready::sweep`): for each processing item with no pending
   `probe` or `thumbnails` job, ready when a `failed` `thumbnails` job names it
   (`json_extract(payload, '$.item')`, as `PENDING`), otherwise `refuse(tx, item,
   NotConvertible)`. Answers how many it made ready and how many it refused; publishes
   nothing; files left to reconcile. Its caller in `Server::open` logs both counts.
8. **Reading a refused item**: in `GET /api/items/{id}` (`api/items.rs`), when the item
   is not found, read `refused_items` (`items::refuse::refused(connection, item,
   actor) -> Option<RefusalReason>`, honouring `sensitive` against the actor) and
   answer `ApiFailure` with that code. Document it on the operation (OpenAPI).
9. **Reconcile prunes**: in its last step, `DELETE FROM refused_items WHERE refused_at <
   now - HELD_FOR`, in one write; a failure counts as the step's others do.
10. **#198**: `purge::batch` answers its processing items with their sensitivity, and
    `one_batch`'s `announce` names them in the notices beside the ready ones (the
    sensitive ones in the `hidden` notice). Progress still counts ready items only.
11. **Documents**: as the acceptance check says. The decisions are already written in
    server.md ("Refusing", purge's bullet).

Locally: `cargo test -p hoard-server` narrowed to the files you change, `cargo test -p
hoard-api`, `cargo check -p hoard-core --tests`, `cargo clippy -p hoard-server
--all-targets`, `cargo xtask openapi`. One build at a time, each with a time limit; the
full check runs in CI.

## Decisions made here

Owner's choices, 2026-12-17, written into [server.md](../design/server.md#from-a-file-to-a-ready-item):

- A new event `item_refused { item, reason, device }`, to the streams a ready notice
  would reach, over a field on `items_changed`.
- A refused item leaves a `refused_items` row, and reading the item answers 410 with
  the reason; rows are pruned after 30 days.
- #198: purge's notices name its processing items; the hidden case is accepted.
- An item refused by a failed job or by the sweep leaves its files to reconcile.

The orchestrator's: the reasons' names (`not_media`, `not_convertible`, matching the
core's planned `NotMedia` and `NotConvertible`) and which ending gives which; the sweep
tells ready from refused by a failed `thumbnails` row; only `GET /api/items/{id}`
answers 410.

## State

Approved by the owner, 2026-12-17, with the large model for the implementer. Built by
the implementer, 2026-12-17: steps 1 to 11, with unit tests and the API tests in
`tests/probe.rs`, `tests/items.rs`, `tests/events.rs`, `tests/jobs.rs` and
`tests/ingest.rs` (the last two updated for the sweep's refusals and #198). The local
runs of the changed crates pass; CI has not run yet.

## Next step

The orchestrator pushes, reads CI on the head commit, and reviews the slice.
