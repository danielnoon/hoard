# Slice: sorting

- Track: organising, milestone M2
- Design areas: [search-and-viewing.md](../design/search-and-viewing.md#query-language)
  (sorting), [server.md](../design/server.md#grids) (Grids, Collections, Search),
  [interaction.md](../design/interaction.md#a-grid) (a grid's order),
  [core.md](../design/core.md) (the API client, `hoard-dev`)
- Model: large (Opus). The hardest decision left to the implementer is the ordering's
  SQL: one total order (missing values last both ways, ties by ID) whose snapshot and
  positions stay right for every key, every place and the sensitive filter, while the
  indexes of All, the Inbox and the Trash keep serving their default sorts.

## Goal

One sort form, `<key>:asc`, `<key>:desc`, `random:<seed>`, `collection` and `trashed`,
orders every grid and search by any field, replacing the `Order` names; and a smart
collection's saved sort is checked and used.

## Acceptance checks

- [ ] Every grid endpoint (`/api/places/{all,inbox,trash}/items`,
      `/api/tags/{id}/items`, `/api/collections/{id}/items`) and `/api/search` take
      `sort` in place of `order`, and answer `sort` (the one in force) and
      `default_sort` in place of `order` and `orders`; `Order` is gone from `hoard-api`.
      Shown by the updated tests.
- [ ] Each built-in key and each custom field type sorts both ways with items lacking a
      value last both ways, ties broken by ID in the same direction; one integration test
      per kind of value (text, number, date, size, duration, choice, yes/no, user, kind).
- [ ] Text sorts ignore case and compare digit runs as numbers: titles "Part 10",
      "part 2", "Part 1" sort `title:asc` as "Part 1", "part 2", "Part 10". A test.
- [ ] A single choice sorts in its choices' order, not by name. A test.
- [ ] `random:<seed>` gives the same order for the same seed on every range and every
      request, a different one for another seed, and every item exactly once across the
      ranges. A test.
- [ ] Each place's default is as the design says (`added:desc`; `collection` in a
      regular collection; the saved sort in a smart one; `trashed:desc` in the Trash);
      `collection` outside a regular collection, `trashed` outside the Trash, an unknown
      key and a sort that does not parse are `invalid_request`. Tests.
- [ ] The snapshot holds in every sort: ranges fetched after an item is added (or, in
      the Trash, trashed; in a collection's own order, filed) do not include it, in a
      field sort and in random. A test per kind of snapshot.
- [ ] `sort_value` is the item's value for the sort key (a string, number, integer or
      boolean as `FieldValue` has them; a date in milliseconds; a choice's or user's
      name), the position in `collection`, and null for no value and in random.
- [ ] A smart collection's `sort` is checked when it is made or changed
      (`invalid_request` for one that does not parse, an unknown key, `collection` or
      `trashed`) and is its default; a saved sort whose field was deleted since falls
      back to `added:desc`. Tests.
- [ ] The `EXPLAIN QUERY PLAN` tests of `items::grid` still show `added:desc`,
      `added:asc` and the Trash's `trashed` sorts served by migration 0007's indexes.
- [ ] The core's grid, tag-items, collection-items and search calls and `hoard-dev`
      take the new sort (`--sort <text>`); the core's tests pass.
- [ ] `openapi.json` regenerated; `cargo xtask check` passes.

## Out of scope

- Indexes for sorts other than the defaults, and their time at 1M items: issue #85
  (a field sort takes a temporary B-tree, accepted).
- Remembering a sort per place on a device: the core's view-models (`vm-library`).
- Slideshow order and shuffle (M3).

## Plan

Follow `items::grid` and `search` as they are: the range, total and snapshot in one
read, the sensitive filter in all three, every value bound.

1. **`hoard-api`.** `Sort` replaces `Order`: `Field { key: String, descending: bool }`,
   `Random { seed: u32 }`, `Collection`, `Trashed { descending: bool }`, written and
   read as its text (`title:asc`, `random:42`, `collection`, `trashed:desc`) by
   `Display` and `FromStr`, serialized as that string with a string schema. `GridQuery`
   and the search and collection-items queries take `sort: Option<String>` parsed on the
   server (a key's existence needs the library). `GridRange` answers `sort: String` and
   `default_sort: String`; `GridItem.sort_value: Option<FieldValue>` (drop `Eq` where
   this forces it). Keys compare ignoring case, as query keys do.
2. **SQL functions** (rusqlite's `functions` feature is already on):
   `hoard_sort_key(text)` answers a blob that orders by bytes as the text sorts:
   folded by `names::fold`, each run of digits written so that runs compare by value
   (for instance its length without leading zeros, then the digits); unit tests for its
   order. `hoard_shuffle(seed, id)` answers a 64-bit integer mixing the seed and the
   item's ID bytes (for example SplitMix64 over a hash of both); unit tests that it is
   stable and spreads.
3. **One ordering module** (`items::order` or beside the grid) used by every grid and
   by search: from a `Sort`, the place and the library's fields, the `ORDER BY` (the
   missing-value term first, `value` and `id` in the direction), the expression for
   `sort_value`, and the snapshot column: `added_at` for every sort except `collection`
   (the position, as now) and `trashed` (`trashed_at`). A key reads its value as search
   reads it (`search::compile`'s value expressions for built-in keys; a custom field
   through a `LEFT JOIN item_fields ... AND field_id = ?`): text through
   `hoard_sort_key`, a choice by its ID, a user by `hoard_sort_key` of the name, `kind`
   by its name, yes/no as 0 and 1. Where a column is never null (`added_at`, and
   `trashed_at` in the Trash) no missing-value term is written, so the 0007 indexes
   still serve those sorts.
4. **Places and search.** `Place::orders` becomes each place's default and its extra
   key (`collection` for a regular collection, `trashed` for the Trash). `search` takes
   any field sort and random. A smart collection's items use its saved sort, else
   `added:desc`; a saved sort whose key no longer exists falls back to `added:desc`.
   Making or changing a smart collection checks its `sort`.
5. **Core and `hoard-dev`.** The calls that take `GridQuery` (and the search and
   collection-items queries) send `sort`; `hoard-dev`'s `--order` becomes `--sort`
   taking the text. Their tests updated.
6. **Tests** in `crates/hoard-server/tests/` (a `sorting.rs` for the new behaviour;
   existing grid, tag, collection and search tests moved to `sort`), unit tests for the
   two functions and the ordering module, the plan tests kept.
7. **Docs.** `server.md` Grids (the `sort` parameter and answer, the snapshot per
   sort, the temporary B-tree), Collections and Search; `search-and-viewing.md` and
   `interaction.md` (a grid's order: the place's default and extras answered with each
   range, the sortable fields from `GET /api/fields` and the built-in keys);
   `data-model.md` (a smart collection's sort is checked); `core.md`; regenerate
   `openapi.json`.

## Decisions made here

The owner's, 2026-12-09, written into
[search-and-viewing.md](../design/search-and-viewing.md#query-language):

- Every place offers every field sort and random; a regular collection adds
  `collection`, the Trash `trashed` (its default).
- Text sorts ignore case and compare numbers as numbers.
- A single choice sorts in its choices' order.

Earlier, for `search-execution`: the form `<key>:asc|desc`, `random:<seed>`,
`collection`; missing values last; split off as this fifth slice.

The orchestrator's, approved by the owner with this plan:

- The Trash's sort is written `trashed:asc` and `trashed:desc`.
- A random seed is a number from 0 to 4294967295.
- A grid answers the sort in force and its default (`sort`, `default_sort`) in place
  of the list of orders; the client knows the fields from `GET /api/fields`.
- The snapshot is the newest added date for every sort but a collection's own order
  (the position) and the Trash's `trashed` (when trashed).
- A smart collection's saved sort that names a deleted field falls back to
  `added:desc`.
- Kind sorts by its name; yes/no puts no before yes; users sort by name.

## State

Approved by the owner, 2026-12-09, with the orchestrator's choices above as written.

Built so far (implementer, 2026-12-09): plan steps 1 to 5. `Sort` in `hoard-api`
replaces `Order`; `hoard_sort_key` and `hoard_shuffle` with unit tests;
`items::order` resolves a sort and writes its SQL, used by `items::grid` and
`search`; places' defaults, smart collections' saved sort checked and used; core and
`hoard-dev --sort`; existing tests moved to `sort`; `openapi.json` regenerated. The
plan tests of `items::grid` pass for `added:desc`, `added:asc` and `trashed`.

## Next step

Plan step 6: `crates/hoard-server/tests/sorting.rs` for the acceptance checks (each kind
of value both ways, natural text, choice order, random, defaults and refusals, the
snapshots, `sort_value`, a smart collection's sort). Then step 7, the docs, and
`cargo xtask check`.
