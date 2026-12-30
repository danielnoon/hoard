# Slice: grid-answers

- Track: server-selection, milestone M3
- Design areas: [server.md](../design/server.md) ("Grids", "Search", "Many items at once": The IDs of a range), [auth.md](../design/auth.md#sensitive-items)
- Issues taken: none (issue #316 is closed by `gnome-sensitive`)
- Model: medium; every answer is designed, and the hardest decision left is how one operation documents two answers

## Goal

A grid says which of its items are sensitive, the Trash says whether it holds what its
admin does not see, every grid and search answers a range's IDs alone, and the library's
owner is granted sensitive items from the start.

## Acceptance checks

- [x] Each item of a range of All, the Inbox, the Trash, a tag, a regular and a smart
  collection and a search says `sensitive`, true for a sensitive item. A caller who does
  not see sensitive items is answered only items where it is false.
- [x] A range of the Trash has `unseen` for a caller with `empty_trash`: true when the
  Trash holds a ready sensitive item and the caller does not see sensitive items, also when
  the range they see is empty; false when it holds none, and false for a caller who sees
  them. The key is absent in every other place and in a search, and for a caller with
  `triage` and without `empty_trash`.
- [x] `only=ids` on `/places/{all,inbox,trash}/items`, `/tags/{id}/items`,
  `/collections/{id}/items` (regular and smart) and `/search` answers exactly the keys
  `total`, `offset`, `until`, `ids`, with the same IDs in the same order as the whole
  range by the same `sort`, `until`, `offset` and `limit`, through the sensitive filter.
- [x] With `only=ids`, `limit` is 1 to 10,000 and 1,000 when left out; 0 and 10,001 are
  `invalid_request`. Without it, `limit` stays 1 to 500, 100 when left out. Any other
  value of `only` is `invalid_request`.
- [x] A new library's owner has `sensitive_granted`, and `GET /api/me` still answers
  `sees_sensitive: false` until the device's switch is on. A library at version 20 whose
  owner is not granted has the owner granted after migrating, and no other user; a grant
  withdrawn afterwards stays withdrawn when the library is opened again.
- [x] `crates/hoard-api/openapi.json` is regenerated, with both answers documented for
  each of the seven operations.
- [x] The core's client reads a range's IDs from each kind of grid, and `hoard-dev`
  prints them with `--ids`.

## Out of scope

- The core's grid state and records (`GridItem::sensitive`, `GridState::unseen` in
  `hoard-core`): `vm-selection`.
- `PATCH /api/items`, `hoard_api::Selection`, `SELECTION_IDS`, `many`: `change-items`.
- The Trash as a search's scope: `trash-scope`. A search has no `unseen`.
- Measuring a range of 10,000 IDs at scale: `change-items`, with its own measurements.
- Any screen. Issue #316 stays open.

## Plan

1. **Types** (`crates/hoard-api/src/lib.rs`).
   - `GridItem.sensitive: bool`, `#[serde(default)]`, after `has_original` and documented
     as that field is: only a caller who sees sensitive items is answered a true one.
   - `GridRange.unseen: Option<bool>`, `#[serde(default, skip_serializing_if =
     "Option::is_none")]`.
   - `pub struct GridIds { pub total: u64, pub offset: u32, pub until: Option<i64>, pub
     ids: Vec<ItemId> }`.
   - `pub enum GridOnly { Ids }`, snake case, for the query's `only`.
   - `GridQuery`, `SearchQuery` and `CollectionItemsQuery` gain `only: Option<GridOnly>`,
     left out when `None`, and their `limit` becomes `Option<u32>`, left out when `None`,
     since its default depends on `only`. Fix every literal of the three (core, dev client,
     tests) mechanically with `Some(…)` and `only: None`.
   - `#[serde(untagged)] pub enum GridAnswer { Range(GridRange), Ids(GridIds) }`, the body
     each handler answers, so that the OpenAPI document shows `oneOf`.
2. **The grid** (`crates/hoard-server/src/items/grid.rs`).
   - `MAX_LIMIT` stays 500; add `DEFAULT_LIMIT` 100, `MAX_IDS` 10,000, `DEFAULT_IDS` 1,000.
     One function turns the query's `only` and `limit` into a checked limit or
     `Error::Invalid`, used by `grid` and by `search`.
   - `GridRequest` and `SearchRequest` take `limit: Option<u32>` and `only:
     Option<GridOnly>`, and `grid` and `search` answer `GridAnswer`. The snapshot, the
     count, the conditions and the ordering are the same code for both; only the last
     query's columns differ, and an IDs-only range never calls `grid_items`. An empty place
     answers `until: null` and no IDs.
   - The range's query also reads `items.sensitive`, passed to `grid_items` with each row.
   - `pub fn unseen(connection: &Connection, actor: Actor) -> rusqlite::Result<bool>`:
     false at once for an actor who sees sensitive items; otherwise whether any item
     satisfies the Trash's condition (spelled as `Place::Trash` spells it, so that the
     index serves it) with `sensitive = 1`. It is not bounded by `until`: it says what
     an emptying would delete. A processing item does not count, as no place holds one.
3. **Handlers** (`api/items.rs`, `api/tags.rs`, `api/collections.rs`, `api/search.rs`).
   They answer `Json<GridAnswer>` with `body = GridAnswer`. Only `trash` sets `unseen`, in
   the same `database.read` as its range, when `principal.can(Capability::EmptyTrash)` and
   the answer is a `Range`. An empty Trash returns early inside `grid`, so `unseen` is set
   outside it: that is the case the field exists for.
4. **Owner's grant.** Migration `0021-owner-sees-sensitive.sql`: `UPDATE users SET
   sensitive_granted = 1 WHERE owner = 1;`, listed in `MIGRATIONS`. Migration 0003 writes
   the owner of every new library, so this one statement serves new libraries and old.
   Tests that took an ungranted owner for granted (`accounts/users.rs`, `tests/auth.rs`,
   others that fail) are changed to say what is now true, keeping what each one checks: a
   test of "opted in and not granted" withdraws the grant first.
5. **Core and developer client.** `ApiClient` (`hoard-core/src/api/calls.rs`) gains
   `grid_ids(place, GridQuery)`, `tag_item_ids(id, GridQuery)`, `collection_item_ids(id,
   CollectionItemsQuery)` and `search_ids(SearchQuery)`, each `-> Result<GridIds,
   ClientError>`, setting `only` themselves; the four calls beside them set `only: None`.
   `hoard-dev`'s `items`, `tag-items`, `collection-items` and `search` gain `--ids`; their
   `--limit` loses its default and is left to the server when not given.
6. **Tests**, written first, beside the ones they extend:
   - `items/grid.rs` unit tests: `sensitive` on an item; `unseen` in its four cases; the
     IDs equal to the whole range's in a default, a field, a random and a collection's own
     sort, with an `until`; both limits; the query plan of the IDs-only range and of
     `unseen` uses the place's index, as the existing plan tests check.
   - `tests/items.rs`, `tests/search.rs`, `tests/collections.rs`, `tests/tags.rs`: the JSON
     keys of an IDs-only answer, `unseen` by role (admin, editor) and in an empty Trash,
     and the refusals.
   - `db/migrations.rs` or where the earlier migrations' data is tested: the grant.
   - `hoard-core/tests/api_client.rs` or `api_organising.rs`: the four calls against a real
     server, as those files do. `operations_cover_the_api.rs` needs no new operation.
7. **Documents.** `server.md`: rewrite the "Designed … and not built" list under Grids as
   built, `limit` and `only` in the table of Grids and of Search, "The IDs of a range" as
   built, and the next free migration's mention if there is one. `auth.md`, "Sensitive
   items" point 1, as built. Regenerate with `cargo xtask openapi`.

## Decisions made here

None yet. Two details of the design are fixed by this plan: `unseen` counts ready items
only and is not bounded by the snapshot.

## State

Approved by the owner, 2026-12-29.

Built (commits d76d69a2 to 55390982). finish-slice, 2026-12-29:

- Step 1 done: the tests of every check run and pass; on a scratch library `hoard-dev items
  all --ids`, `search --ids`, `items trash` with `unseen: true` over an empty range and the
  refusal of a limit of 10,001 were seen by hand.
- Step 3 done: every changed file is the plan's.
- Step 4 done: server.md and auth.md match; no decision beyond 0115, 0117 and 0118.
- Step 5: the review ran on 55390982 and found no wrong behaviour. Its findings are the
  round under Next step.
- Step 2 (CI) waits for that round.

## Next step

One round for the implementer, from the review; nothing else changes:

1. server.md: the rows of `GET /api/tags/{id}/items` and `GET /api/collections/{id}/items`
   and the opening of Search say they answer a `GridRange`; they answer that or, with
   `only=ids`, a `GridIds`.
2. auth.md, "Sensitive items": add the Trash's `unseen` (an admin's, decision 0117) to the
   list of accepted small channels. Rewrap the paragraph of point 1.
3. server.md ("A Trash not all seen") and the doc comment of `grid::unseen`: an emptying
   also deletes processing items, which `unseen` does not count. Say it is not bounded by
   `until` because an emptying is not, and that a processing item is not counted because no
   place shows one yet. Reflow the doc comment of `grid_items`.
4. hoard-dev: a parsing test of `--ids` on its four commands, and of `--limit` being `None`
   when left out, after `a_search_reads_its_scope_and_a_negative_offset`.
5. `items/grid.rs`: a test over more than 1,000 items that an IDs-only range answers 1,000
   with no limit and more than 500 when asked, and one of the search doing the same (insert
   rows in bulk, so that it stays fast); a custom-field sort in
   `the_ids_of_a_range_are_the_whole_ranges`.
6. `tests/collections.rs`: assert which item is the sensitive one. `tests/tags.rs`: `unseen`
   is absent. `hoard-core/tests/api_organising.rs`: the new test also reads a smart
   collection's IDs, and ends with `harness.stop().await`.
