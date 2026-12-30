# Slice: delete-items

- Track: server-selection, milestone M3
- Design areas: [server.md](../design/server.md#trash) ("Trash", "Jobs": `purge`, "Many items at once"), [auth.md](../design/auth.md) (the table of operations)
- Issues taken: none
- Model: medium; how the job holds its items is settled here, and the rest follows the `purge` job as it is

## Goal

`POST /api/trash/delete` deletes a selection of the Trash for good, by the `purge` job.

## Acceptance checks

- [ ] `{"of": {"items": […]}}` answers 202 `{"job": id}`; when that job has succeeded, the
  named items that were in the Trash and that the caller sees are gone with their files and
  thumbnails, and everything else is as it was: a named item not in the Trash, a named
  sensitive item the caller does not see, and every item not named. The answer tells none of
  them apart.
- [ ] `{"of": {"all": {"in": {"place": "trash"}, …}}}` deletes the Trash as the caller sees
  it, less `except` and less what was trashed after `until`; sensitive items a caller does
  not see stay. `all` with any other `in` is `invalid_request`, and nothing is enqueued.
- [ ] An item restored before its batch is kept, and so is one restored and trashed again
  after the request.
- [ ] The events: `job` events of kind `purge`; an `items_changed` for each batch with the
  asking device and places `trash`, sensitive items in a hidden notice of their own;
  progress counts only ready items that are not sensitive, as an emptying's does.
- [ ] A job stopped between batches and run again deletes what is left. When a job succeeds,
  no row about it stays in the database. A `purge` job enqueued by an older server still
  runs.
- [ ] `forbidden` without `empty_trash`; the refusals of a selection are those of `PATCH
  /api/items`.
- [ ] Measured with the scale test: the request over 100,000 items in a library of
  1,000,000, by `items` and by `all`, within the 2 s budget of a change; the figures are in
  server.md.
- [ ] The core's client has the call and `hoard-dev trash-delete` sends it.

## Out of scope

- `all` over a search of the Trash: `trash-scope`.
- Following the job in the core and any screen: `vm-selection-commands`, `gnome-selection-actions`.
- Showing or retrying a failed job: issue #41.

## Plan

1. **Migration `0022-purge-items.sql`**: `purge_items (job_id INTEGER NOT NULL REFERENCES
   jobs (id) ON DELETE CASCADE, item_id BLOB NOT NULL REFERENCES items (id) ON DELETE
   CASCADE, PRIMARY KEY (job_id, item_id)) STRICT, WITHOUT ROWID`, and an index on
   `item_id`, which the cascade from `items` reads. The rows go with the job when it
   succeeds and with each item it deletes. A list in the job's payload was ruled out: a
   selection of everything can name a whole library, and the payload is read whole at
   every attempt.
2. **The job** (`crates/hoard-server/src/purge.rs`): `Purge` gains `#[serde(default)]
   named: bool`. A named run needs its job's ID, from its context. Its batch takes the next
   500 of its rows whose item is in the Trash and was trashed at or before `until`, ready
   ones before processing ones as `batch` does, and deletes them through `delete_items`;
   its count is of the ready ones among them that are not sensitive. `one_batch`,
   `delete_for_good`, the progress and the notices are the code an emptying uses.
3. **The endpoint** (`api/trash.rs`), `operation_id = "delete_items"`, `security
   empty_trash`, body `hoard_api::ItemsDeletion { of: Selection }`, unknown fields refused,
   answer `TrashEmptying`. In one write: refuse `all` outside the Trash, resolve the
   selection with `items::selection::resolve`, enqueue the job with `until` read inside the
   write and the device, and insert its rows by one `INSERT … SELECT` of the resolved items
   that are in the Trash. A selection that names nothing still enqueues a job, which ends at
   once. The route takes the larger body, as `PATCH /api/items`.
4. **Core and developer client**: `ApiClient::delete_items(ItemsDeletion) ->
   Result<TrashEmptying, ClientError>`, in `OPERATIONS` and the coverage test; `hoard-dev
   trash-delete BODY`.
5. **Tests**, first: unit tests of the named batch in `purge.rs` beside the others;
   `tests/purge.rs` through the API for the checks above, waiting for the job's events as it
   does now; the scale test's two figures.
6. **Documents**: server.md's Trash paragraph and the `purge` job as built, the "last
   bullet" of Many items at once, auth.md's operations; `cargo xtask openapi`.

## Decisions made here

- The job holds its items in a table of their own (server.md, "Jobs").

## State

Built, 2026-12-29 (14272c5d, e98e5a15, 2694c7a9). finish-slice, 2026-12-29:

- Step 1 done: the slice's tests run and pass for the orchestrator too; the measurement and
  `hoard-dev trash-delete` are the implementer's observation.
- Steps 3 and 4 done but for the points below: every changed file is the plan's, core.md
  beside it for the client's new call.
- Step 5: the review ran on 2694c7a9 and found no wrong behaviour. Its points are the round
  under Next step. Dropped: rows of restored items are stepped over again in each batch
  (30 ms for 100,000 of them, in a write that takes longer; nothing is wrong by it);
  comparing each item's own trashed date in place of `until` (the clock's edge is the one
  an emptying has and accepts; it is documented instead).
- Step 2 (CI) waits for the round.

## Next step

One round:

1. server.md, "The limit on IDs": `PATCH /api/items` and `POST /api/trash/delete` both take
   the larger body. The doc comment of `SELECTION_BODY` in `api/items.rs` too.
2. server.md, Trash: the exception an emptying has, for an item trashed again in the
   request's own millisecond or under a clock stepped back; and that `all` names ready
   items only, as the Trash's grid holds, so that a processing item stays, unlike in an
   emptying.
3. `tests/purge.rs`: `all` with a processing item in the Trash, which stays; `all` by a
   caller who sees sensitive items, whose sensitive items go.
4. `tests/selection_at_scale.rs`: the wait for the job ends with a panic when the job fails,
   and has a bound as the other tests' waits have.
5. Wrap the edited comment lines of `purge.rs` (the module's, `remaining`'s) and the `purge`
   bullet of server.md.
