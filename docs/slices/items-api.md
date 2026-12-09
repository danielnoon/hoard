# Slice: items-api

- Track: items, milestone M1
- Design areas: [server.md](../design/server.md) (HTTP API, errors, adding an endpoint,
  adding to the schema), [search-and-viewing.md](../design/search-and-viewing.md#browsing),
  [interaction.md](../design/interaction.md#a-grid) (what a grid needs, and the
  `items-api` row of "What this asks of other slices"), [auth.md](../design/auth.md)
  (capabilities, sensitive items), [data-model.md](../design/data-model.md#state),
  [dependencies.md](../design/dependencies.md); issue #19
- Model: medium. The hardest part left to the implementer is choosing the indexes and
  writing the grid query so each place is served by an index, and measuring it at 1M
  items; the API shape, the snapshot rule and the orders are fixed below.

## Goal

Items are read and changed over HTTP: the grids of All, the Inbox and the Trash fetched
by position with their total, held still by a snapshot; one item by its ID; the state
operations; and the sensitive filter on every response, with positional fetching
measured at 1M items.

## Acceptance checks

- [ ] `GET /api/places/all/items`, `/api/places/inbox/items` and
      `/api/places/trash/items` answer a range (`offset`, `limit`) of their place in the
      requested order, with `total`, `order`, `orders` and `until`; All holds every item
      not in the Trash, the Inbox every untrashed item in the Inbox, the Trash every
      trashed item (integration tests over the socket).
- [ ] Each grid item carries its ID, kind, title, the file name of its first page's
      default version, duration, page count and the value it is sorted by (test).
- [ ] With `until` from an earlier range, items that arrived in the place after it (added
      later, or trashed later for the Trash) are left out of both the range and the
      total; without it they are in (test).
- [ ] A user who does not see sensitive items never gets a sensitive item from any of
      these endpoints, nor counted in `total`, nor shaping `until`; one who does, gets
      them (tests with an owner who has and has not opted in, and a paired editor).
- [ ] `GET /api/items/{id}` answers the item with its pages, versions, attachments,
      fields and state; `not_found` for no such item, a sensitive one the caller does not
      see, and a trashed one for a caller without `triage` (tests).
- [ ] `PATCH /api/items/{id}` with any of `inbox`, `sensitive`, `trashed` applies them all
      or none and answers 204; an unknown field, or a body that does not parse, is
      `invalid_request`; an item the caller does not see is `not_found` (tests).
- [ ] Capabilities: the All and Inbox grids and `GET /api/items/{id}` require `view`; the
      Trash grid and the PATCH require `triage`. Each operation's refusals are tested: no
      token (401), a viewer where `triage` is needed (403).
- [ ] A query string that does not parse, a `limit` of 0 or over 500, and an order the
      place does not offer, are `invalid_request` (tests).
- [ ] For each place, with and without the sensitive filter, `EXPLAIN QUERY PLAN` of the
      range query and of the count shows an index serving it: no full scan of `items`,
      no temporary B-tree for the order (unit test on the plans).
- [ ] The 1M-item measurement is run in release mode and its numbers are written into
      `server.md` with the date, the machine and SQLite's version (ignored test, run by
      hand; output in the report).
- [ ] `crates/hoard-api/openapi.json` is regenerated; server.md, search-and-viewing.md,
      interaction.md where it names this slice, dependencies.md and the open-questions
      table in docs/design/README.md describe what was built.
- [ ] `cargo xtask check` passes.

## Out of scope

- Orders other than added and trashed date: `search-execution`, which brings sorting
  with queries (owner's choice, 2026-12-09).
- A thumbnail's address in a grid item, and serving files: `media-serving` adds the
  field (an addition, which does not raise the API version).
- Children (folder tiles) of collections and tags, and their places' grids: `tags` and
  `collections`, with the shape this slice writes into search-and-viewing.md.
- Searches: `search-execution`.
- Change notices for these changes: `event-stream`.
- Bulk state operations over a selection: M3.
- Editing built-in fields: `custom-fields`.
- A faster way to a position than OFFSET, should the measurement call for one: the
  owner chose to measure and record only (2026-12-09); a slow result becomes an issue.
- The core's calls for these endpoints and the developer client's commands:
  `core-api-client`, which is not on `main` yet.

## Plan

Follow "Adding an endpoint" and "Adding to the schema" in server.md, and
`api/users.rs` for handlers.

### The API (`hoard-api`)

Doc comments on every type and field: they become the document's descriptions. Enums
follow `Role`'s pattern (snake case, an `Unknown` that is never sent).

```rust
/// How a grid is ordered.
pub enum Order { AddedNewest, AddedOldest, TrashedNewest, TrashedOldest, Unknown }

/// What a grid request asks for, in the query string.
#[serde(deny_unknown_fields)]
pub struct GridQuery {
    #[serde(default)] pub offset: u32,
    #[serde(default = "...100")] pub limit: u32,      // 1 to 500
    pub order: Option<Order>,                           // the place's default when absent
    pub until: Option<i64>,                             // from an earlier range
}

/// A range of a grid.
pub struct GridRange {
    pub total: u64,                // items in the place, as of `until`
    pub offset: u32,
    pub order: Order,              // the order used
    pub orders: Vec<Order>,        // the orders this place offers, its default first
    /// The snapshot: the newest sort value in the place when the grid was first read, or
    /// the one the request sent. Sent back with every later range of the same grid; a
    /// reload leaves it out. Null when the place was empty.
    pub until: Option<i64>,
    pub items: Vec<GridItem>,
}

pub struct GridItem {
    pub id: ItemId,
    pub kind: Kind,
    pub title: Option<String>,
    pub file_name: Option<String>,   // of the default version of the first page
    pub duration_ms: Option<u64>,
    pub page_count: u32,
    pub sort_value: i64,             // added_at, or trashed_at in the Trash
}

/// One item, with everything known about it.
pub struct Item { id, kind, page_count, title, description, artist, source_url, rating,
                  content_at, inbox, sensitive, trashed_at, added_at, added_by,
                  changed_at, changed_by, pages: Vec<Page>, attachments: Vec<Attachment> }
pub struct Page { pub position: u32, pub versions: Vec<Version> }
pub struct Version { id, blob: String /* "b3:…" */, size, is_default, file_name,
                     media_type, kind, width, height, duration_ms }
pub struct Attachment { id, role: AttachmentRole, blob: String, size, file_name, media_type }

/// A change to an item's state; fields left out stay as they are.
#[serde(deny_unknown_fields)]
pub struct ItemStateChange { pub inbox: Option<bool>, pub sensitive: Option<bool>,
                             pub trashed: Option<bool> }
```

The orders each place offers: All and Inbox `[added_newest, added_oldest]`; Trash
`[trashed_newest, trashed_oldest]`. The first is the default.

### Query strings

Turn on axum's `query` feature (it adds `serde_urlencoded` 0.7.1, MIT OR Apache-2.0, and
`form_urlencoded`, already in `Cargo.lock`; record it in the axum row of
dependencies.md). Add `api::extract::Query<T>` beside `Body` and `Params`, answering
`invalid_request` for what does not parse, and replace server.md's "a query string that
does not parse: no endpoint takes one" with what now happens.

### Schema: migration `0005-grid-indexes.sql`

The indexes the grids need, chosen by the implementer so that the plan test below
passes for every place and both sensitive cases: partial indexes on `(added_at, id)`
and `(trashed_at, id)` with the place's condition (and `sensitive = 0` where it helps)
are the expected shape. A test fails when a query is not served by an index, so an index
that is not needed is not added.

### `hoard_server::items`

Turn `items.rs` into `items/mod.rs` with a `grid` submodule.

```rust
pub enum Place { All, Inbox, Trash }
impl Place { pub fn orders(self) -> &'static [Order]; }

pub struct GridRequest { pub place: Place, pub order: Order, pub offset: u32,
                         pub limit: u32, pub until: Option<i64> }

/// A range of a place's grid as `actor` sees it (sensitive filter applied).
pub fn grid(connection: &Connection, request: &GridRequest, actor: Actor)
    -> Result<hoard_api::GridRange, Error>;
```

- The place's condition: All `trashed_at IS NULL`; Inbox `trashed_at IS NULL AND inbox =
  1`; Trash `trashed_at IS NOT NULL`. Plus `sensitive = 0` when the actor does not see
  sensitive items.
- The sort value is `added_at` (All, Inbox) or `trashed_at` (Trash); ties are broken by
  `id` in the same direction, so the order is total.
- The snapshot: without `until`, read `max(sort value)` under the same conditions,
  first, in the same read transaction; with it, use it. Then the range and the count
  both add `sort value <= until`. A null `until` (empty place) adds nothing.
- An order the place does not offer, or `Order::Unknown`, is `Error::Invalid`; so is a
  `limit` outside 1 to 500.
- Each grid item's kind, file name and duration come from the default version of its
  first page, and its page count from `pages`, read for the range's rows only.
- An offset past the end answers an empty range with the total.

### Handlers: `api/items.rs`

Registered in `api::routes()`:

| Operation | Requires | Does |
|---|---|---|
| `GET /places/all/items` | `view` | `items::grid` for All |
| `GET /places/inbox/items` | `view` | for the Inbox |
| `GET /places/trash/items` | `triage` | for the Trash |
| `GET /items/{id}` | `view` | `items::find`, mapped to `hoard_api::Item`; `not_found` also when trashed and the principal cannot `triage` |
| `PATCH /items/{id}` | `triage` | One write applying `set_inbox`, `set_sensitive`, `trash`/`restore` for the fields given, in that order; 204 |

The three grid handlers share one function; each is its own operation so that each
declares its own capability ([decision 0030](../decisions/0030-capabilities-declared-as-security-requirements.md)).
The path parameter `{id}` is an `ItemId`; one that does not parse is `invalid_request`.
`Actor::from(&principal)` gives the sensitive filter. Map `items::Item` to
`hoard_api::Item` in the handler module (or a `From` impl in `items`).

### Tests

- Integration tests in `crates/hoard-server/tests/items.rs` over the socket, as
  `tests/auth.rs` does, for each acceptance check above. Add to `tests/support/mod.rs` a
  `TestServer::add_item(…)` that writes a small blob through `state.blobs` and calls
  `items::create` in a write as the owner, with options for kind, file name, pages, and
  then sets sensitive, trashed or triaged through the item operations; and a way to set an
  item's `added_at` so orders and snapshots can be tested without sleeping.
- Unit tests in `items::grid` for the conditions, the snapshot, the orders' tie-break,
  and the query plans (`EXPLAIN QUERY PLAN` on `accounts::new_database()`, asserting
  each line names an index and none says `SCAN items` without one or `USE TEMP B-TREE`).
- `crates/hoard-server/tests/grid_at_scale.rs`, `#[ignore]`: fills a database with 1M
  items (one page, one version each, about 5 % sensitive, 2 % trashed, 30 % in the
  Inbox; rows written directly with SQL in one write, blobs as rows only), then times
  `items::grid` for All (not seeing sensitive items, `added_newest`) at offsets 0,
  500 000 and the last full range of 200, each with its count, five runs each, and
  prints the medians. Run it as
  `cargo test --release -p hoard-server --test grid_at_scale -- --ignored --nocapture`.

### Documentation

- `server.md`, "HTTP API": the grid's shape (offset, limit up to 500, order, the snapshot
  `until` and what it holds still and what it does not: an item that leaves a place, a
  restore, two items in one millisecond), the endpoints' table, the measured numbers
  under a heading of their own with the date, machine and SQLite version; "Errors": the
  query-string row; "Where code goes": `items::grid` and `api::items`.
- `search-and-viewing.md`, "Browsing": the **Open** point on folder tiles becomes
  settled: a place's children are fetched by position on their own and counted apart
  from its items, so the items' positions and total never include folder tiles (the
  interaction model already shows them so); remove its row from README's open
  questions, and say the grid-keeps-its-place half is settled by the snapshot.
- `interaction.md`: nothing to change unless a sentence there now disagrees.
- `dependencies.md`: axum's `query` feature.

## Decisions made here

Owner's answers, 2026-12-09, written into server.md's "HTTP API" in this commit; the slice fills in the detail:

- A grid is held still by a snapshot: the first range answers `until`, later ranges
  send it back, and items that arrived in the place after it are left out. Removals
  still shift positions; the event stream will say a grid may have changed. (The owner
  chose "snapshot by newest ID"; since items arrive in the Trash when trashed, the
  snapshot is the place's newest sort value, which in All and the Inbox is when the
  newest item was added.)
- Orders in this slice: added date, newest or oldest first, in All and the Inbox;
  trashed date in the Trash. The rest come with `search-execution`.
- State changes are `PATCH /api/items/{id}` with `inbox`, `sensitive`, `trashed`.
- Positional fetching at 1M items is measured and recorded, with no budget set now.

## State

Approved by the owner, 2026-12-09. Built (becdbdb, 132dccc).

Finish-slice: 1 acceptance checks shown (13 integration and 24 unit tests pass; the
orchestrator's own 1M run: 47 / 66 / 84 ms at offsets 0, 500 000 and the last range,
against the implementer's 54 / 77 / 95); 2 `cargo xtask check` passes; 3 scope matches
the plan (doc pointers in gnome.md, gnome-screens.md, interaction.md included); 4 docs
compared; 5 review done on Opus: two defects (below) go to the implementer; the doc edits outside the plan's list (gnome.md, gnome-screens.md) only re-point links to the settled question and are kept; suggestions filed as an issue. Found by the orchestrator, a defect: PATCH
`{"sensitive": true, "trashed": true}` from an actor who does not see sensitive items is
`not_found` as a whole, since `trash` no longer finds the item once it is sensitive.

## Next step

Implementer, fix the two defects, then run `cargo xtask check`:

1. **PATCH refuses a change to an item the caller sees.** `{"sensitive": true, "trashed": true}`
   (or `"trashed": false`) from a caller who does not see sensitive items is
   `not_found` as a whole, because `trash`/`restore` re-read the item through the filter
   after `set_sensitive`. The rule: visibility is decided once, at the start of the
   request (the `find` already there); once the item is found, every change in the body
   applies, so apply them with the actor's user but `sees_sensitive: true`. Change the
   test `a_change_that_fails_part_way_changes_nothing` and server.md's "Items" to this
   rule, and keep a test that a request which does fail part way (find another real
   failure, or drop that half if none is reachable over HTTP) changes nothing.
2. **server.md's snapshot text says more than the snapshot holds.** The bound is
   `sort value <= until`, so an item whose sort value is older than the snapshot can
   still come into a place afterwards and shift positions: a restore from the Trash, an
   item put back into the Inbox, an item un-marked sensitive (for one who does not see
   them), and in the Trash two items trashed in one millisecond. Say exactly what it
   holds still (items added, or trashed, after the snapshot) and name those cases as
   what it does not; the event stream tells the client the grid may have changed.
