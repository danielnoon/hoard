# Slice: collections

- Track: organising, milestone M1
- Design areas: [data-model.md](../design/data-model.md#collections) (collections, the
  decisions below), [server.md](../design/server.md) (HTTP API, grids, tags as the
  pattern, events, adding an endpoint, adding to the schema),
  [auth.md](../design/auth.md) (capabilities, sensitive items),
  [search-and-viewing.md](../design/search-and-viewing.md#browsing) (a collection as a
  place, its children), [interaction.md](../design/interaction.md) (the shell, a grid,
  "Collections and the tag manager", its **Open** list),
  [gnome-screens.md](../design/gnome-screens.md#making-a-collection) (making a
  collection, the sidebar's order)
- Model: medium (the roadmap's size). The hardest part left to the implementer is the manual order: positions
  with gaps, moving several items before another, renumbering when no gap is left, and
  a collection's grid ordered by its own positions on the existing grid code; the API
  shape, the schema's constraints and every rule are fixed below.

## Goal

Collections exist as a tree: regular ones hold items in a manual order and nest, smart
ones store a query and a sort and have no children; editors make, fill, reorder, rename,
move and delete them, and a collection is a place with its child collections and its
items fetched by position.

## Acceptance checks

- [ ] `POST /api/collections` makes a regular collection, or with `smart` a smart one
      holding its query and sort, at the top level or inside a regular collection, at the
      end of its siblings, and answers it (201); a name a sibling has, compared as tags
      compare names, is `name_taken`; an empty, over-long or control-character name, a
      parent that is no collection, and a smart parent are `invalid_request` (tests).
- [ ] `GET /api/collections/{id}` answers the collection with its name, kind, parent,
      path from the top level and item count, and for a smart one its query and sort;
      `not_found` for no such collection (tests).
- [ ] `GET /api/collections` answers the top-level collections by position (`offset`,
      `limit`) in their manual order with their total; `?parent={id}` the children of a
      collection; each with its kind and item count; with `until` from an earlier range,
      collections made after it are left out of the range and the total (tests).
- [ ] A regular collection's item count is the number of untrashed items the caller sees
      that are in it or in any collection beneath it, each item once; a smart one's is
      null until `search-execution` (tests, with a sensitive item, a trashed item, and
      an item in a collection and its child).
- [ ] `PATCH /api/collections/{id}/items` adds items at the end in the order given,
      removes items, and moves items before another item or to the end, all or none,
      and answers 204; adding an item already there or removing one not there changes
      nothing; an item the caller does not see is as no item (`invalid_request`); a
      smart collection is `invalid_request` (tests).
- [ ] `GET /api/collections/{id}/items` answers a range of the untrashed items in a
      regular collection itself (not its children's), in `collection` (its own order,
      the default), `added_newest` or `added_oldest`, with the grid's shape, snapshot
      and sensitive filter; items filed after the first range, in the collection's
      order, are left out under its `until` (tests).
- [ ] Adding or removing an item sets its changed date and changed by and publishes
      `items_changed` for it with the device; moving publishes `items_changed` for the
      moved items and leaves their changed dates; a request that changes nothing does
      neither (tests over `TestServer::events`).
- [ ] `GET /api/items/{id}` answers the regular collections the item is in (ID and
      name), ordered by lowercase name (test).
- [ ] `PATCH /api/collections/{id}` renames, moves (`parent`, null for the top level;
      at the end of its new siblings unless `before` says where), reorders among its
      siblings (`before`: a sibling's ID, or null for the end), and changes a smart
      collection's query and sort, all or none, and answers the collection; a name a
      sibling has is `name_taken`; a parent that is the collection itself, beneath it,
      smart or no collection, a `before` that is not a sibling, and a query or sort for
      a regular collection are `invalid_request` (tests).
- [ ] `DELETE /api/collections/{id}` deletes the collection and every collection beneath
      it; their items stay in the library and in any other collection (test).
- [ ] Capabilities: reading collections and a collection's items need `view`; making one
      `create_tags_and_collections`; filing and reordering items `edit_items`; `PATCH`
      and `DELETE` of a collection the new `arrange_collections`, which editors and
      admins have. Each operation's refusals are tested: no token (401), a role without
      the capability (403). `GET /api/me` lists `arrange_collections` for an editor.
- [ ] `crates/hoard-api/openapi.json` is regenerated; data-model.md, server.md, auth.md,
      search-and-viewing.md and interaction.md's **Open** list describe what was built.
- [ ] `cargo xtask check` passes.

## Out of scope

- A smart collection's matches and count, and checking its query and sort:
  `search-execution`, which also defines how a sort is written. This slice stores both
  as the text given.
- Saving a search as a regular collection (copying the results), and a collection's
  slideshow settings: M3.
- Change notices for collections themselves (made, renamed, moved, reordered,
  deleted): issue #75, for `vm-shell` to weigh when it is planned (the sidebar's
  top-level collections). Only items filed, unfiled or moved are announced.
- Filing a selection, drag and drop: M3's screens, over these endpoints.
- Collections named when adding files: `ingest-commit`.
- The time an item count or a large collection's grid takes at the full library size:
  not measured here; an issue if a client finds it slow.
- The core's calls and the developer client's commands: as for `tags`, the track's
  step 4.

## Plan

Follow `tags` throughout: `hoard_server::tags` and `api::tags` are the pattern for the
module, the handlers, the children's ranges and snapshot, the counts and the tests.

### Shared names

Move `fold` and `valid_name` (and `MAX_NAME_CHARS`) from `tags` into a small module
`hoard_server::names`, returning its own `names::Invalid(String)` that `tags::Error`
and `collections::Error` convert from; `tags` keeps its behaviour and its tests.

### Schema: migration `0009-collections.sql`

```sql
-- AUTOINCREMENT, so an ID is never given again: the children's snapshot relies on it.
CREATE TABLE collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Deleting a collection deletes everything beneath it.
    parent_id INTEGER REFERENCES collections (id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    folded TEXT NOT NULL,                     -- names::fold(name)
    -- Its place among its siblings; with gaps, ties broken by ID.
    position INTEGER NOT NULL,
    smart INTEGER NOT NULL CHECK (smart IN (0, 1)),
    query TEXT,                               -- a smart collection's query, as given
    sort TEXT,                                -- a smart collection's sort, as given; null for the default
    created_at INTEGER NOT NULL,
    CHECK ((smart = 1) = (query IS NOT NULL)),
    CHECK (smart = 1 OR sort IS NULL)
) STRICT;
-- One name per parent; the top level is parent 0, which no collection has.
CREATE UNIQUE INDEX collections_one_name ON collections (coalesce(parent_id, 0), folded);
CREATE INDEX collections_by_parent ON collections (parent_id, position);

-- The items of a regular collection, in its order.
CREATE TABLE collection_items (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    added_at INTEGER NOT NULL,
    added_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    PRIMARY KEY (collection_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX collection_items_in_order ON collection_items (collection_id, position);
CREATE INDEX collection_items_by_item ON collection_items (item_id);
CREATE INDEX collection_items_by_added_by ON collection_items (added_by);
```

That a smart collection has no children is checked by `collections`, in the same write
as the change. The implementer may change index choices where a test shows a query needs
it; the constraints above stay.

### The order

Positions are integers with gaps (`collections::GAP`, 1024). An item added, or a
collection made or moved to the end, takes the greatest position plus the gap. Items
moved before another take positions between it and the one before it, spaced evenly;
when the space is too small, the collection's items (or the siblings) are renumbered
with the gap, in order, first, in the same write. Moving keeps the moved items in the
order the request gives them.

### The API (`hoard-api`)

Doc comments on every type and field. `CollectionId` follows `TagId`.

```rust
pub struct CollectionId(pub i64);
pub enum CollectionKind { Regular, Smart, Unknown }    // as Role's pattern
pub struct CollectionRef { pub id: CollectionId, pub name: String }
pub struct Collection {
    pub id: CollectionId, pub name: String, pub kind: CollectionKind,
    pub parent: Option<CollectionId>,
    pub path: Vec<CollectionRef>,          // its ancestors from the top level
    pub item_count: Option<u64>,           // null for a smart one, until search-execution
    pub query: Option<String>, pub sort: Option<String>,   // a smart one's
}
pub struct CollectionSummary { pub id, pub name, pub kind, pub item_count: Option<u64> }
#[serde(deny_unknown_fields)]
pub struct CollectionsQuery { parent: Option<CollectionId>, offset (0), limit (100, 1 to 500), until: Option<i64> }
pub struct CollectionRange { pub total: u64, pub offset: u32, pub until: Option<i64>,
                             pub collections: Vec<CollectionSummary> }
#[serde(deny_unknown_fields)]
pub struct SmartQuery { pub query: String, #[serde(default)] pub sort: Option<String> }
#[serde(deny_unknown_fields)]
pub struct NewCollection { pub name: String, #[serde(default)] pub parent: Option<CollectionId>,
                           #[serde(default)] pub smart: Option<SmartQuery> }
#[serde(deny_unknown_fields)]
pub struct CollectionChange {
    pub name: Option<String>,
    pub parent: Option<Option<CollectionId>>,   // absent: stays; null: top level
    pub before: Option<Option<CollectionId>>,   // absent: stays (or the end, when moved); null: the end
    pub query: Option<String>,                   // smart only
    pub sort: Option<Option<String>>,            // smart only; null: the default
}
#[serde(deny_unknown_fields)]
pub struct ItemsMove { pub items: Vec<ItemId>, pub before: Option<ItemId> }   // null: the end
#[serde(deny_unknown_fields)]
pub struct CollectionItemsChange {
    #[serde(default)] pub add: Vec<ItemId>,
    #[serde(default)] pub remove: Vec<ItemId>,
    #[serde(default, rename = "move")] pub move_items: Option<ItemsMove>,
}
```

`Order` gains `Collection` (`collection`): a regular collection's own order, whose
`sort_value` is the item's position in it. `Item` gains `collections:
Vec<CollectionRef>`. `Capability` gains `ArrangeCollections` (`arrange_collections`):
"Rename, move, reorder and delete collections; change a smart collection's query", in the
editor and admin bundles of `auth::capabilities`.

### `hoard_server::collections`

A module like `tags`, with `collections::Error` (`NotFound`, `Invalid(String)`,
`NameTaken`, `Database`).

```rust
pub const GAP: i64 = 1024;
pub fn create(tx, new: &NewCollection, now: i64) -> Result<CollectionId, Error>;
pub fn find(connection, id: CollectionId, actor: Actor) -> Result<Option<Collection>, Error>;
pub fn children(connection, request: &ChildrenRequest, actor: Actor) -> Result<CollectionRange, Error>;
pub fn change(tx, id: CollectionId, change: &CollectionChange) -> Result<(), Error>;
pub fn delete(tx, id: CollectionId) -> Result<(), Error>;
/// Applies `remove`, then `add`, then `move`; answers which items were added or
/// removed and which were moved, for the notice. Sets added and removed items' changed
/// dates.
pub fn change_items(tx, id: CollectionId, change: &CollectionItemsChange, actor: Actor)
    -> Result<ItemsChanged, Error>;
/// The regular collections an item is in, ordered by lowercase name.
pub fn of_item(connection, item: ItemId) -> rusqlite::Result<Vec<CollectionRef>>;
/// SQL true when the item in `item_column` is in the collection bound to
/// `collection_parameter` or any collection beneath it, for search-execution's scope.
pub fn holds_sql(item_column: &str, collection_parameter: &str) -> String;
```

Rules:

- **Names.** Validated and folded by `names`; unique among siblings (`NameTaken`).
  Renaming to another case of the same name changes its spelling.
- **Kind.** Fixed when made. Every collection's parent, if it has one, is regular: a
  smart collection has no children. A query and a sort are only a smart
  collection's; `query` is required when `smart` is given, stored as given (an empty
  query is allowed and will match everything).
- **Moving and reordering.** `parent` that is no collection, the collection itself, one
  beneath it, or a smart one, is `Invalid`; a moved collection goes to the end of its
  new siblings unless `before` names one of them. `before` that is not a sibling (after
  any move) is `Invalid`. `PATCH` applies `name`, then `parent` and `before`, then
  `query` and `sort`, in one write; any failure rolls back all. The new parent is
  checked against the name's uniqueness.
- **Deleting.** Deletes the collection; the schema's cascade deletes its subtree and
  their `collection_items`. Items' changed dates do not change.
- **Items.** Each ID is found with the actor's sensitive filter, and a trashed item
  only when the principal can `triage` (passed in `Actor`-like form or checked by the
  handler); one not found is `Invalid("no such item")`. `remove` deletes the pairs
  present. `add` appends the items not already in, in the order given, each recording
  the actor and now. `move` places its items, all of which must be in the collection,
  before `before` (which must be in it and not among them), or at the end when null,
  in the order given. IDs repeated count once. A smart collection is `Invalid`.
- **Item counts.** For a regular collection, distinct items, not in the Trash and
  passing the actor's sensitive filter, in it or in any collection beneath it (smart
  collections hold no `collection_items`). Null for a smart one.
- **Children.** In their manual order (`position`, then ID). The snapshot is the
  greatest collection ID among the children at the first read, as tags' is. A `parent`
  that is no collection is `NotFound`; a smart one has no children (an empty range).

### A collection's items: `items::grid`

Add `Place::Collection(CollectionId)`, as `Place::Tag` was added, with the ID bound as
a parameter: condition "not trashed and in this collection itself", orders
`Collection` (default), `AddedNewest`, `AddedOldest`. In `Collection` order the sort
value and the snapshot are the item's `collection_items.position` (a join, not a column
of `items`); in the added orders, `added_at`. The query-plan test covers it: the
collection's pairs are read by `collection_items_in_order` (or the primary key) and no
full scan of `items` is made; a temporary B-tree is accepted for the added orders, as
for a tag. A collection that does not exist is `not_found`; a smart one is
`invalid_request` ("a smart collection's items come from its query"), until
`search-execution`.

### Handlers: `api/collections.rs`, and `api/items.rs`

| Operation | Requires | Does |
|---|---|---|
| `GET /collections` | `view` | `collections::children` |
| `POST /collections` | `create_tags_and_collections` | `collections::create`; 201 with the `Collection` |
| `GET /collections/{id}` | `view` | `collections::find` |
| `PATCH /collections/{id}` | `arrange_collections` | `collections::change`; 200 with the `Collection` |
| `DELETE /collections/{id}` | `arrange_collections` | `collections::delete`; 204 |
| `GET /collections/{id}/items` | `view` | `items::grid` for `Place::Collection` |
| `PATCH /collections/{id}/items` | `edit_items` | `collections::change_items` through `state.write_and_publish`; 204 |

`PATCH /collections/{id}/items` publishes, when something changed, `items_changed` for
the items added, removed or moved, with the device, the union of their places, and
`hidden` set when every one of them is sensitive; when some are and some are not, two
notices, one for each. `GET /items/{id}` fills `collections` with
`collections::of_item` in its read. Operation IDs that would collide are given one.

### Tests

- Integration tests in `crates/hoard-server/tests/collections.rs`, one or more per
  acceptance check, as `tests/tags.rs` does; `tests/support/mod.rs` gains only what
  they need.
- Unit tests in `collections` on a migrated in-memory database: the sibling name rule
  at the top level and inside a parent; the order (append, move before, move to the
  end, renumbering when the gap is used up, repeated IDs); a smart parent refused; a
  move under itself or beneath refused; delete removing the subtree and its pairs and
  no items; counts over a subtree with trashed and sensitive items and an item in two
  of its collections; `holds_sql`.
- `items::grid`'s query-plan test extended to `Place::Collection` in each order.
- `tags`' tests pass unchanged after the move of `fold` and `valid_name`.

### Documentation

- data-model.md, Collections: the decisions below; positions are kept apart from items;
  a smart collection's query and sort are stored as given until `search-execution`.
- server.md: a "Collections" section under "HTTP API" (the table above, the order, the
  children's snapshot, the grid's orders and snapshot and its temporary B-tree for the
  added orders, accepted with the plan); "Grids": `collection` among the orders, and the
  collection's place in "The places"; "Events": filing and moving are announced,
  collections' own changes are not (#75); "Where code goes": `names`,
  `collections`, `api::collections`.
- auth.md: `arrange_collections` in the capabilities table; `create_tags_and_collections`
  and `edit_items` rows as they now read.
- search-and-viewing.md, Browsing: a collection's children and items are built, and
  what its tile counts.
- interaction.md: its **Open** point on folder tiles and smart children was settled and
  removed with the plan (a smart collection has no children, so a count and a search's
  scope cover the collections beneath, which are all regular); nothing else to change
  unless a sentence there now disagrees.

## Decisions made here

Owner's answers, 2026-12-09, written into data-model.md's Collections section,
auth.md and interaction.md in this commit:

- Renaming, moving, reordering and deleting collections, and changing a smart
  collection's query, are editors' work: a new capability `arrange_collections`, in the
  editor and admin bundles.
- Deleting a collection deletes every collection beneath it; their items stay in the
  library.
- A smart collection has no children. A regular collection's count is the items in it
  or in any collection beneath it, each once.
- A collection's name is unique among its siblings (the top level counts as one
  parent), compared as tag names are.

Orchestrator's choices, within those, for the owner's approval with the plan: filing
and reordering items is `edit_items`; adding or removing an item sets its changed date,
moving does not; a collection's kind is fixed when made; a smart collection's query
and sort are stored unchecked until `search-execution`; a smart collection's
`/items` answers `invalid_request` until then; collections' own changes are not
announced yet (#75).

## State

Approved by the owner, 2026-12-09. Built: `names`, migration 0009, `collections`, the
API types, `Place::Collection` and the `collection` order, the handlers, the integration
and unit tests, the regenerated OpenAPI document and the design files. `cargo xtask check`
passes.

Finish-slice: 1 acceptance checks shown by the orchestrator's own check run (18
integration tests in `tests/collections.rs`, the `collections`, `names` and
`items::grid` unit tests, 662 tests in all passing). 2 `cargo xtask check` passes. 3
scope matches the plan; `tests/auth.rs` changed for the new capability, `items::grid`'s
SQL builders now take an `Order`, and `items::Error::NoSuchCollection` was added, all
kept. 4 design files compared with the code: they match. 5 review done on Opus: two defects below go to the implementer; the generic name
messages now shared by tags are kept (messages are not stable, server.md "Errors"); the
rest is issue #76.

## Next step

Implementer: fix the review's defects, test-first, then run `cargo xtask check`.

1. **Renumbering must not raise an unmoved row's position.** Today a move that finds no
   gap renumbers the whole scope to `GAP * (index + 1)`, which can lift items that were
   never moved above a grid's snapshot (`position <= until`), so they leave the range and
   the total while a client pages. Shown by: file a, b, x; move x before a, b before a;
   file y; read the grid (`until` 2048); move a before b and b before a until the gap is
   used up; the grid with `until=2048` loses y. New rule: no position ever rises except
   a moved row's. When the rows go before a target and there is no room, renumber only
   the rows before the target, in their new order (the moved rows included), downward
   from the target: the nearest gets `target - GAP`, the next `target - 2 * GAP`, and so
   on; positions may go below zero. Rows after the target are never touched, and a move
   to the end still takes the greatest position plus the gap. Write the integration test
   above (y and every unmoved item stay in the snapshot's range and total across a
   renumber), and a unit test that no unmoved row's position rises. server.md's "The
   order" says the new rule, and that a row renumbered downward may come into a
   snapshot's range, as a moved one does.
2. **Deleting a deep subtree answers 500.** The self-referencing `ON DELETE CASCADE`
   nests past SQLite's trigger depth limit (1000) for a subtree deeper than that. Shown
   by: 1100 nested collections, `DELETE` the top one. Delete the subtree explicitly
   instead: find it with a recursive query, delete its `collection_items`, then its
   collections one level at a time, deepest first, so no cascade nests. Test with a
   chain deeper than 1000 (a unit test on the database is enough).
