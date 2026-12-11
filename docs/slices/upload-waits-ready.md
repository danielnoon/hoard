# Slice: upload-waits-ready

- Track: items-ready, milestone M2
- Design areas: [core.md](../design/core.md) (`uploads()`, the upload list; Listeners),
  [server.md](../design/server.md#items) (processing and ready, as built by slice
  `items-ready`), [decision 0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)
- Issues taken: none
- Model: large (Opus). The hardest decision left to the implementer is the waiter's
  concurrency: one subscription per library shared by the rows waiting on it, opened
  before the first read so no ready notice is missed, closed when the last of them
  settles, with reads at the right moments and none on a timer.

## Goal

The core's upload list keeps a committed file `Processing` until the item its commit
names is ready, learning it from the library's event stream with no timer of its own;
a batch ends only then, and `BatchProgress::finishing` says the bar is full while files
are still processed.

## Acceptance checks

- [ ] A row whose commit answers `added` stays `Processing` until its item is ready,
  then becomes `Added { item: Some(id) }`; while it waits the worker goes on to the next
  row (files are not held up behind one another's processing).
- [ ] A row whose commit answers `existing` or `restored` for an item that is still
  processing (the same bytes as another row of the batch, or another device's) stays
  `Processing` until that item is ready, then `AlreadyHeld { item: Some(id) }`; for a
  ready item it settles on the first read. `hidden` is `AlreadyHeld { item: None }` at
  once. An `existing` after a lost commit (shown as `Added`) waits the same way.
- [ ] An item that answers 404 while a row waits (purged while processing) settles the
  row as `Added { item: None }`. `UploadRowState::Added.item` is `Option<String>`.
- [ ] The wait reads `GET /api/items/{id}` once just after the commit (after the
  subscription is held), when an `items_changed` names the item, at a `reset`, when
  the stream becomes `Connected`, and at each `Retrying` of the stream; a read that
  fails is tried again at the next of those moments. A test shows a row settles from
  the read just after the commit when the ready notice came before the subscription,
  and one settles after the stream reconnects. No timer, sleep or poll of its own in
  the queue's code (`grep` of the waiter shows none).
- [ ] While any row of a library waits, the queue holds one subscription to that
  library's shared stream (`Shared::streams`, keyed by library and device, as the grid
  and viewer use it); when none waits it holds none. A row keeps waiting on its own
  library after the active library changes.
- [ ] `busy` stays true and the batch does not end (`on_batch_finished` not called)
  while any row is `Processing`; a `Processing` row has no Cancel (`cancel` leaves it),
  `cancel_all` and `forget_finished` leave it.
- [ ] `BatchProgress` gains `finishing: bool`: true when every byte of the batch is sent
  and some row of it is still `Processing`, false otherwise; a test shows it true while
  a row waits and false once the batch has ended.
- [ ] `core.md` describes what the code does (it was written ahead by the pivot; any
  name that differs is corrected).
- [ ] `cargo test -p hoard-core --lib upload_queue`, `cargo test -p hoard-core --test
  upload_queue`, `cargo clippy -p hoard-core --all-targets` and `cargo fmt --all` pass
  locally; CI's full check passes on the pushed head.

## Out of scope

- Any app screen: "Finishing up…" in the GNOME progress is slice `gnome-add-progress`
  (track `gnome-adding`); the Android add flow is later still.
- Uploads hardening (#113, #114, #115, #128, #129): track `backlog-core`.
- Keeping the upload list across a restart of the app (the design keeps it in memory).
- Server changes: slice `items-ready` built them.

## Plan

All code is in `crates/hoard-core/src/upload_queue/`; the tests in its `mod tests` and
`crates/hoard-core/tests/upload_queue.rs`.

1. **Records** (`records.rs`): `UploadRowState::Added { item: Option<String> }` (doc:
   `None`, an item purged before it was ready); `Processing`'s doc becomes "Sent, and
   being committed or waiting for its item to be ready". `BatchProgress` gains
   `pub finishing: bool` with the doc above. `state_of_commit` is unchanged in what it
   decides; it now answers the state the row settles in once the item is ready, beside
   the item to wait for: `fn state_of_commit(committed, after_lost_commit) ->
   Settle` where `Settle` is `Now(UploadRowState)` (`hidden`, and an unknown outcome
   with no item) or `WhenReady { item: ItemId, then: UploadRowState }`.
2. **The row** (`mod.rs`): `Row` gains `library: (String, i64)`, the active key the row
   was added under, read with the client in `UploadQueue::client` (from
   `Shared::active()`'s `id` and `device_id`), and `waiting_for: Option<(ItemId,
   UploadRowState)>`. A row is `Processing` from `start_processing` until it settles.
3. **The worker** after a commit: `Settle::Now(state)` → `inner.finish(id, state)` as
   now. `WhenReady` → record `waiting_for` on the row, hand it to the waiter, and return,
   so the worker takes the next row; the row stays `Processing` and unfinished.
4. **The waiter**: one task per library with rows waiting, started by the first such
   row and ended when none is left, owned by `Inner` (a map from library key to the
   task's handle and a channel of rows to add). On start it subscribes through
   `shared.streams.subscribe(&core, key, client)` (keeping the `Arc<EventStream>`), and
   only then reads each row's item it is given. It reads the item of a row:
   (a) when the row is handed to it; (b) on `Update::Event(ItemsChanged)` naming the
   item; (c) on `Update::Event(Reset)`; (d) on `Update::Connection(Connected)`;
   (e) on `Update::Connection(Retrying { .. })`. A read answering `processing: false`
   settles the row as `then` says (`inner.finish`); a 404 (`ClientError` not found)
   settles it `Added { item: None }`; any other failure leaves it waiting for the next
   moment. `Connection::Ended` (the device revoked) fails each waiting row with
   `DeviceRevoked`, not retryable. Reads of several items at one moment run one after
   another. The row's own client is used for its reads. It holds no timer.
5. **Progress**: `Data::view` sets `finishing` = `sent() == batch.bytes &&
   batch.bytes > 0 && some row of the batch is Processing`. `sent()` already counts a
   `Processing` row's size. The batch ends (and `on_batch_finished` fires) only when no
   row is waiting, uploading or processing, as now: `unfinished()` already counts
   `Processing`.
6. **Tests** (no fixed waits; wait on the listener's states, as the file's tests do):
   - In `tests/upload_queue.rs`, against the real server: to hold an item processing,
     the test holds its readiness rather than sleeping. Use the `Tap` (extend it) to
     answer the row's `GET /api/items/{id}` reads with the server's answer rewritten to
     `processing: true` while a hold is set, and to record each such read; releasing
     the hold and sending the next moment (the server's ready notice has already come,
     so use the stream: pause and resume the harness, or a notice from another item's
     change) settles it. Or make the item processing straight in the database through
     `hoard_server` as the support module does and make it ready with
     `items::make_ready` plus the hub's notice. Choose the one that keeps the test
     shortest; neither waits for a fixed time.
   - Cases: `added` waits then `Added`; worker moves on while one waits; a duplicate of
     a processing item waits then `AlreadyHeld`; ready already at commit settles at
     once from the first read; 404 → `Added { None }`; settles after a reconnect;
     `finishing` true while waiting and false after; `busy`/batch end wait for it;
     cancel/cancel_all/forget leave a processing row; one subscription per library
     while waiting and none after (a unit test in `mod tests` may check the waiter
     map).
   - Fix existing tests that match `Added { item }` as a `String`.
7. **Docs**: bring `core.md`'s `uploads()` paragraph to the code (names: `finishing`,
   `Added { item: None }`, what ends a wait).

## Decisions made here

- `Connection::Ended` while rows wait fails them as `DeviceRevoked` (the stream ends
  only on a 4xx such as a revoked device; core.md does not say). Owner's choice,
  2026-12-11, over settling them as committed; written into core.md by the implementer
  with step 7.

## State

Approved by the owner, 2026-12-11. Implemented, 2026-12-11: steps 1 to 7 are built and
committed. The waiter is `crates/hoard-core/src/upload_queue/wait.rs`; the tests are the
six new ones at the end of `crates/hoard-core/tests/upload_queue.rs` (the tap answers
item reads as processing while `hold_ready` is set) and the rewritten
`every_commit_outcome_is_a_row_state_once_its_item_is_ready`. The two upload_queue test
targets, clippy for hoard-core and fmt pass locally; CI has not run.

Orchestrator, 2026-12-11: acceptance tests re-run locally (23 and 11 pass); scope
matches the plan; departures accepted. Review (Fable): one minor defect, test races and
a formula edge to fix now (below; not reviewed again). Filed as issues instead: a row
whose processing item is purged or hidden waits until the stream next drops; a stream
`Ended` by any 4xx fails later rows as DeviceRevoked; a test of a library switch.

## Next step

Implementer: fix these, then report.

1. **Waiter leak on drop** (`mod.rs` `Drop for UploadQueue`, `wait.rs` `wait_for`):
   the worker can call `wait_for` after `drop` cleared the map and insert a waiter that
   nothing aborts. Add a `closed` flag set under the `waiters` lock in `drop`, checked
   under it in `wait_for` (no waiter is started once closed).
2. **`a_copy_of_a_processing_item_waits_for_it_then_is_already_held`**: add
   `items_read().len() == 1` to the `until` before asserting it.
3. **`a_waiting_row_settles_once_the_stream_reconnects`**: the `Retrying` read can be
   answered during the drain and check `hold_ready` after `release_ready()`, settling
   the row before any reconnect. Make the test show the settling read is the one after
   the reconnect (e.g. count reads and the stream opens through the tap, and release
   the hold only once the stream is down and the `Retrying` read has been answered
   held).
4. **`an_item_purged_while_processing_leaves_its_row_added_with_no_item`**: it relies
   on an `items_changed` naming the purged item, which the server never sends. Reach
   the 404 by a moment that really comes: the stream's reconnect (pause/resume) or a
   reset.
5. **`finishing`** (`mod.rs` `Data::view`): also require no add pending
   (`pending_adds == 0`), so it is not true while a folder is still being read; a
   unit or integration test shows it. Update core.md's sentence.
