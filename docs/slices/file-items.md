# Slice: file-items

- Track: server-collections, milestone M3
- Design areas: [server.md](../design/server.md#arranging-and-filing-many) ("Arranging, and filing many", "Collections", "Many items at once", "Events"), [auth.md](../design/auth.md) (the table of operations)
- Issues taken: #426
- Model: large; positions that an undo must put back exactly, and a move between two collections in one write

## Goal

`PATCH /api/items` files a selection into a collection, takes it out of one, or both in
one write, and `refile` puts back exactly what that or a reorder by `PATCH
/api/collections/{id}/items` answered.

## Acceptance checks

Each is shown through the API in `tests/filing.rs` unless it says otherwise.

- [ ] `file` with `into` adds every item of the selection that is not there, at the end,
  and answers `count`, `changed` and `added`. With `before` they land before that item, in
  the same order, also where there is no room and positions are renumbered.
- [ ] The order they land in: for `all`, the selection's own grid's, for All in
  `added:desc` and in a field sort, a regular collection in its own order, a smart one with
  no `sort` (its saved sort), and a search. For `items` with `order`, that grid's by its
  sort, the items it does not hold after the others by ID; without `order`, the order given.
- [ ] `file` with `out_of`, in one write, also takes out every item of the selection that
  is in `out_of`, one already in `into` included, and answers `taken` with the position each
  had. The order is right when the selection's grid, or `order`'s, is `out_of` or `into`.
- [ ] `unfile` takes the items out and answers `taken`.
- [ ] `refile` undoes each exactly: after `file`, `file` with `out_of`, `unfile`, and a
  reorder that renumbered, the collections' orders, read by an owner who sees everything,
  are as before. `put` files an item that is not there and moves one that is; `take`
  passes over one not there; with one collection in both parts, `take` goes first.
- [ ] `not_found`, with nothing applied: a collection named that is none, in each of the
  three changes. `invalid_request`, with nothing applied: a smart collection; `into` the same
  as `out_of`; a `before` not in `into`, or that the caller does not see, told apart in
  nothing; `order` with `all`; a `refile` with neither part or with `of`; an item twice in
  `was`; more than `SELECTION_IDS` distinct items; a position beyond `POSITIONS`. `order` is
  refused as `all` naming that grid is.
- [ ] Passed over: an item already as asked, an ID that is no item, one the caller does not
  see (a trashed one without `triage`). Each change needs `edit_items` and no other.
- [ ] Items added or taken out have their changed date and changed by set; one `put` only
  moves has not, but is in `count` and `changed`, and in the notice.
- [ ] More than `SELECTION_IDS` items changed answers `changed`, `added` and, with `out_of`,
  `taken` null (unit test with the limit as a parameter).
- [ ] `PATCH /api/collections/{id}/items` answers 200 with `added`, `removed` and `moved`:
  `moved` has every item whose position the write changed and that the caller sees, with the
  position it had, those renumbered included and those this request added left out; it is
  null above `SELECTION_IDS`. An item the caller does not see is never named.
- [ ] `move` with `keep`: the items end side by side in the order they had, whatever order
  they are named in; one not in the collection or not seen is passed over; a `before` among
  them means the first item after it that is not. `to` `start`, `end`, `earlier` and `later`
  do as designed, a step going past the items the caller's grid does not show (trashed,
  processing, sensitive to a caller who does not see them), and one with nowhere to go
  writes and announces nothing. `to` without `keep`, or with a `before`, is
  `invalid_request`.
- [ ] That route takes a body of `SELECTION_IDS` IDs; more in `add`, `remove` or `move` is
  `invalid_request`.
- [ ] Notices of all of it: `items_changed` with the device, hidden and other items apart,
  processing items in none, `many` with no IDs above 500 (closes #426); none when nothing
  changed.
- [ ] Measured in release mode over 100,000 items in a library of 1,000,000, medians of
  five: `file` with `out_of`, `unfile`, and `refile` of 100,000 positions, each within 5 s;
  the figures are in server.md.
- [ ] The core's client answers what the library answers for both operations, and
  `hoard-dev` prints it.

## Out of scope

- `PATCH /api/collections`, `POST /api/collections/delete`, `collection_count`:
  `arrange-collections`.
- The core's filing, its undo and everything shown: `vm-filing`.
- A notice that names collections: none does (see "Decisions made here").
- Issues #412 and #413.

## Plan

1. **Types** (`crates/hoard-api/src/lib.rs`), every request refusing unknown fields, each
   documented in the style around it:
   - `ItemPosition { item: ItemId, position: i64 }`.
   - `FileItems { into: CollectionId, out_of: Option<CollectionId>, before: Option<ItemId>,
     order: Option<GridOrder> }`; `GridOrder { r#in: Within, sort: Option<String> }`;
     `UnfileItems { out_of: CollectionId }`; `Refile { put: Option<PutItems>, take:
     Option<TakeItems> }`; `PutItems { collection, was: Vec<ItemPosition> }`; `TakeItems {
     collection, items: Vec<ItemId> }`.
   - `SelectionChange` gains `file`, `unfile`, `refile`. `ItemsChanged` gains `added:
     Option<Option<Vec<ItemId>>>` and `taken: Option<Option<Vec<ItemPosition>>>`, written as
     `was` is: left out where the change does not answer it, null where it could not be
     sent back.
   - `ItemsMove` gains `keep: bool` (default false) and `to: Option<MoveTo>`, `enum MoveTo {
     Start, End, Earlier, Later }`, snake case, shared with `arrange-collections`; `before`
     defaults to null.
   - `CollectionItemsChanged { added: Vec<ItemId>, removed: Vec<ItemPosition>, moved:
     Option<Vec<ItemPosition>> }`.
   - `POSITIONS: i64 = 1 << 53`: a position given back is within ± this, so that no later
     position can overflow; it is exact in any client's JSON.
2. **The order** (`collections::place`): answers the rows whose position it changed, each
   with the position it had, in place of a bool, empty when nothing changed. A second
   function gives positions for `count` new rows before a row or at the end, renumbering
   what `place` would, so that `file` with `before` inserts each row once; both share the
   renumbering. `arrange-collections` uses the same for collections: keep them generic over
   `Ordered`.
3. **The order of a selection** (`items/selection.rs`, with `items::grid` and `search`):
   the IDs of `temp.edited` a grid holds, in its order, made by the statements that make
   the grid's range (`Statements::range` with `ID_COLUMNS`, and `search`'s `select`) with
   the edited IDs as a further condition and without limit; `until` is `i64::MAX` for an
   `order`. A smart collection's default is its saved sort (`search::default_sort`). Split
   out of `everything` what reads a `Within`, so that a selection and an order cannot come
   to differ; everything in the Trash needs `triage` for an `order` too.
4. **Filing** in `collections.rs`: `file_over`, `unfile_over`, `refile`, on
   `Edited` as `tags::add_over` is. The edited items are those to be added or taken out;
   the order and the positions held are read before anything is written. `Changed`'s limit
   decides whether `added` and `taken` are answered. `refile` applies `take`, then `put`;
   items put that only move are in `Changed` without having their changed date set, so
   `Edited::changed` learns to leave those alone.
5. **`collections::change_items`**: `keep`, `to`, the limits, and what it answers. Its
   notices are made by `Changed` (its `add` is opened to the crate), which replaces the loop
   in `api/collections.rs`. `touched` stays the items added, removed or named to move and
   moved: a renumbered item kept its place among the others and is not announced.
   `ingest.rs` goes on using it.
6. **Endpoints**: `Asked` and `Over` in `api/items.rs` gain the three; `refile` names its
   own items, as `restore` does. `collections::change_items` answers 200 with its body, and
   its route takes `SELECTION_BODY`.
7. **Core and developer client**: `change_collection_items` answers
   `CollectionItemsChanged`; the coverage test; `hoard-dev collection-items-change` prints
   the answer. The core's own callers of it are tests.
8. **Tests**, written first: a new `tests/filing.rs` in the shape of `tests/selection.rs`;
   unit tests beside `place` (what it answers, putting that back restores the order, with
   and without renumbering, with ties) and for the limit. `tests/selection_at_scale.rs`
   gains `a_filing_of_100_000_of_a_million_items`, by `items` with `order` and by `all`,
   between two collections. Run it once, when `free -g` shows memory to spare and nothing
   else builds, under `timeout`, with `TMPDIR` on a disk, and delete its library. If a
   budget is missed, return with the figures and where the time goes.
9. **Documents**: server.md's "Arranging, and filing many" (what this slice builds as
   built, with the exact schemas and figures; several collections at once stays "not
   built"), "Collections" (the operation's row, "The order", "Filing"), "Many items at once"
   (the table of changes, "Room for more", the routes with a larger body), the
   notices in "Events"; auth.md's table; `cargo xtask openapi`.

## Decisions made here

- What a reorder answers leaves out the items the caller does not see, so no answer betrays
  one; after a renumbering an undo is then exact for what the caller sees, and a hidden
  item may stand elsewhere among its neighbours (server.md).
- A notice names no collection: `places` stays All, the Inbox and the Trash, and a client
  reads any `items_changed` as maybe changing a collection's grid (server.md).
- The budget is 5 s for each filing change of 100,000 items in a library of 1,000,000
  (server.md).
- `PATCH /api/collections/{id}/items` takes a body of `SELECTION_IDS` IDs, so that a
  selection of any size a request can name is moved by hand (server.md, with the plan).

## State

Built, 2026-12-30: steps 1 to 7, and step 8 but the measurement at 100,000 items.
`tests/filing.rs` and the unit tests in `collections.rs` pass.

## Next step

`a_filing_of_100_000_of_a_million_items` in `tests/selection_at_scale.rs`, then step 9.
