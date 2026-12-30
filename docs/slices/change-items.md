# Slice: change-items

- Track: server-selection, milestone M3
- Design areas: [server.md](../design/server.md#many-items-at-once) ("Many items at once", "Events", "Errors"), [auth.md](../design/auth.md) (the table of operations)
- Issues taken: none
- Model: large; one write over many rows, and the sensitive filter that decides what a caller may change and hear of

## Goal

`PATCH /api/items` changes the Inbox, sensitive or Trash state of every item of a
selection in one write, answers exactly what it changed, and is announced however many
items it touched.

## Acceptance checks

- [ ] `of: {"items": […]}` with `inbox`, `sensitive` or `trashed` changes exactly the named
  items that differ, sets their changed date and changed by, and answers 200 with `count`
  and `changed`. An item already as asked, an ID that is no item, an ID given twice and an
  item the caller does not see are passed over: not in `count` or `changed`, unchanged, and
  with nothing in the answer that tells which was which.
- [ ] `of: {"all": …}` changes exactly what the grid's own range holds for the caller by the
  same `sort` and `until`, less `except`, for: All, the Inbox, the Trash, a tag, a regular
  collection in its own order and in a field sort, a smart collection and a search with
  each scope. Shown by comparing with the IDs `only=ids` answers just before.
- [ ] A caller who does not see sensitive items: `all` and `items` leave every sensitive
  item as it was; marking items sensitive works and its answer names them; un-marking by
  the IDs of hidden items changes nothing.
- [ ] A smart collection named with another query than its own is 409 `result_changed` and
  changes nothing; with its own query it is carried out, dates read at `utc_offset`. A smart
  collection without `query`, a regular one with it, is `invalid_request`.
- [ ] `invalid_request`: no change, two changes, an unknown field at any level, `all`
  without `until`, a sort the grid would refuse, an unknown place, more than
  `SELECTION_IDS` IDs in `items` or in `except`. `not_found`: a tag or collection that is
  not there. `invalid_query` with its mistakes: a query with mistakes. `forbidden`: a
  caller without `triage`. Each leaves every item unchanged.
- [ ] A body of exactly `SELECTION_IDS` (100,000) IDs is accepted; other operations keep
  the body limit they have today.
- [ ] A change of more than `SELECTION_IDS` items answers its `count` and `changed: null`.
- [ ] Undo: the opposite change with `{"items": changed}` puts every item back as it was, and
  an item that already was as asked before the change is left alone.
- [ ] Notices: `items_changed` with the caller's device and the places before and after, the
  items sensitive both before and after in a hidden notice of their own; one of 500 items
  names them, one of 501 has `many: true` and `items: []`; a processing item is changed and
  in no notice; a change of nothing publishes nothing. A notice without `many` is written
  as it is today.
- [ ] Measured in release mode in a library of 1,000,000 items, a change of 100,000 by
  `items` and by `all`, from the request to its whole answer, and a range of 10,000 IDs;
  the figures and the budget are in server.md. Budget: 2 s for a change of 100,000.
- [ ] The core's client has the call and `hoard-dev items-change` sends it.

## Out of scope

- Tag and field changes, `restore`, the summary, and capabilities other than `triage`:
  `edit-items`. Filing: `file-items`. `POST /api/trash/delete`: `delete-items`.
- A search over the Trash: `trash-scope`.
- What the core's grid and viewer do with a notice of `many`: `vm-selection`. Here the core
  only goes on compiling and reading the event.
- A change made in batches or as a job: if 2 s is missed, the question goes to the owner
  (decision 0110).

## Plan

1. **Types** (`crates/hoard-api/src/lib.rs`), every one refusing unknown fields:
   - `pub const SELECTION_IDS: usize = 100_000;`
   - `enum Selection { Items(Vec<ItemId>), All(Everything) }`, externally tagged, snake
     case.
   - `struct Everything { r#in: Within, sort: Option<String>, until: i64, except:
     Vec<ItemId> (default empty) }`.
   - `enum Within`, untagged: `Place { place: Place }`, `Tag { tag: TagId }`, `Collection {
     collection: CollectionId, query: Option<String>, utc_offset: i32 (default 0) }`,
     `Search { search: SearchWithin { q, scope, utc_offset } }`. `Place::Unknown` is refused
     by the server.
   - `struct SelectionChange { of: Selection, inbox: Option<bool>, sensitive: Option<bool>,
     trashed: Option<bool> }`; exactly one change is checked in the server.
   - `struct ItemsChanged { count: u64, changed: Option<Vec<ItemId>> }`.
   - `ServerEvent::ItemsChanged` gains `many: bool`, `#[serde(default, skip_serializing_if
     = …)]`. The core's and the dev client's matches gain `..`.
   - `ErrorCode::ResultChanged`, 409.
2. **The resolver**, new `crates/hoard-server/src/items/selection.rs`:
   `pub fn resolve(connection: &Connection, of: &Selection, actor: Actor) ->
   Result<Resolved, Error>`, where `Resolved { pub condition: String, pub parameters:
   Vec<Value> }` is an SQL condition over `items` that holds for exactly the selection's
   existing items the actor sees. It reads and writes nothing else, so that a later slice
   uses it in a read as in a write (readers are `query_only`, which rules a temporary table
   out).
   - IDs are bound once as a JSON array of hex, `items.id IN (SELECT unhex(value) FROM
     json_each(?))`, as `search::compile` binds its lists; `except` the same with `NOT IN`.
   - A place, tag or regular collection takes its condition, its checks (is the tag there,
     is the collection regular, is the sort offered) and its snapshot's column from
     `items::grid`, a search and a smart collection theirs from `search`: move what `grid`
     and `search` have inline into functions both call, so that a selection and a range
     cannot come to differ. In a collection's own order the bound is on the position.
   - The sensitive filter is part of the condition for both forms.
3. **The write**, `items::selection::change_state(tx, &Resolved, change, actor)`: one
   `UPDATE items SET <column>, changed_at, changed_by WHERE <condition> AND <differs>
   RETURNING id, inbox, sensitive, trashed_at, processing`. The rows are walked once: the
   count, the IDs up to `SELECTION_IDS` (dropped beyond it), and for each of hidden and not
   hidden the places and up to 501 IDs. The state before follows from the state after and
   the change. `trashed` uses one moment for `trashed_at` and `changed_at`, as `trash_at`.
4. **Notices**: `events::ItemsChange` gains `many: bool`; every publisher today passes
   false. A helper turns what step 3 gathered into at most two notices, shared with later
   changes.
5. **The endpoint**, `PATCH /api/items`, `operation_id = "change_items"`, in
   `api/items.rs`, `security triage`, through `write_and_publish`. Its route alone takes a
   larger body: `DefaultBodyLimit` of a named constant that holds `SELECTION_IDS` IDs in
   JSON with room to spare. The caller is authenticated before the body is read, as now.
6. **Core and developer client**: `ApiClient::change_items(SelectionChange) ->
   Result<ItemsChanged, ClientError>`, in `OPERATIONS` and the coverage test;
   `hoard-dev items-change BODY`, a `SelectionChange` as JSON, as `collection-items-change`
   takes one. `ErrorCode::ResultChanged` wherever codes are matched exhaustively, without
   adding a screen's string.
7. **Tests**, written first: a new `tests/selection.rs` through the API for the acceptance
   checks, with `tests/events.rs`'s way of reading notices; unit tests in `selection.rs` for
   each `Within` against the grid's own answer, for the untagged enum refusing unknown and
   mixed keys, for the count beyond the limit (the limit as a parameter of the inner
   function, so that the test needs no 100,001 items), and for the plan of the `items` form,
   which must look items up by their key and not scan.
8. **Measurement**: `tests/selection_at_scale.rs`, ignored, in the shape of
   `grid_at_scale.rs`, at 1,000,000 items. It measures through the API (request sent to
   answer read), by `items` and by `all`, and the range of 10,000 IDs at the start and
   the end of All. Run it once nothing else builds, with a time limit, and delete its
   library. If the budget is missed, return with the figures and where the time goes.
9. **Documents**: server.md's "Many items at once" (what this slice builds as built, the
   exact schemas, the figures; the edits over a selection stay "not built"), the events
   table, the error table, "Where code goes"; auth.md's operations; regenerate with `cargo
   xtask openapi`.

## Decisions made here

- `SELECTION_IDS` is 100,000, the least the design allows (server.md).
- The budget is 2 s for a change of 100,000 items in a library of 1,000,000 (server.md).
- A smart collection in a selection carries `utc_offset` beside `query`: its range takes
  one, and without it "everything" could name other items than the grid showed
  (server.md).

## State

Built, 2026-12-29 (03e69624, d62cb0c5): every step of the plan, measured and documented.
finish-slice, 2026-12-29:

- Step 1 done: the slice's tests run and pass for the orchestrator too; the measurement and
  `hoard-dev items-change` are the implementer's observation.
- Steps 3 and 4 done: every changed file is the plan's, and the documents match.
- Step 5: the review ran on d62cb0c5 and found no defect. Its missing tests are the round
  under Next step. Dropped: the generic message for a malformed `in` (the code is right),
  the plan test's lack of statistics (the server gathers none), a new trashed date after an
  undone restore (as one item's undo has it).
- The budget: every median is under 2 s; 2 of the 90 timed changes were over it, undos of
  `trashed` at 2.02 and 2.34 s. Put to the owner.
- Step 2 (CI) waits for the round.

## Next step

One round, tests and one sentence, in `crates/hoard-server/tests/selection.rs` and
server.md:

1. A change by `all` of `inbox` and of `trashed` by a caller who does not see sensitive
   items, over a tag, a regular collection, a smart one and a search that each hold a
   sensitive item in the state to change: only what the caller's own range holds changes,
   and the sensitive item stays as it was. It must fail with the filter taken out of the
   condition.
2. The JSON answer of a change above the limit has its `count` and the key `changed` as
   null: a test of `ItemsChanged`'s wire form in `hoard-api` is enough.
3. An `utc_offset` out of range is `invalid_request` for a smart collection too.
4. server.md, "Many items at once": a regular collection ignores `utc_offset`, as its range
   does.
