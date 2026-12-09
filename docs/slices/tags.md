# Slice: tags

- Track: organising, milestone M1
- Design areas: [data-model.md](../design/data-model.md#tags) (tags, the decisions
  below), [server.md](../design/server.md) (HTTP API, grids, events, errors, adding an
  endpoint, adding to the schema), [auth.md](../design/auth.md) (capabilities, sensitive
  items), [search-and-viewing.md](../design/search-and-viewing.md#browsing) (a tag as a
  place, its children), [interaction.md](../design/interaction.md#a-grid) (what a grid
  needs; the tag manager)
- Model: medium. The hardest part left to the implementer is the SQL of the tree:
  the recursive subtree query that implies ancestors, refusing a move that makes a
  cycle, and the tag place's grid on the existing grid code; the API shape, the schema's
  constraints and every rule are fixed below.

## Goal

Tags exist as a tree with aliases: items are tagged and untagged by add and remove
operations, a tag implies its ancestors when items are matched, an admin renames,
moves, aliases and deletes tags, and a tag is a place with its child tags and its items
fetched by position.

## Acceptance checks

- [ ] `POST /api/tags` makes a tag at the root or under a parent and answers it (201);
      a name already used by any tag's name or alias, compared by Unicode lowercase, is
      `name_taken`; an empty, over-long or control-character name is `invalid_request`
      (integration tests).
- [ ] `GET /api/tags/{id}` answers the tag with its name, aliases, parent, path from the
      root and item count; `not_found` for no such tag (tests).
- [ ] `GET /api/tags` answers the top-level tags by position (`offset`, `limit`) with
      their total, ordered by lowercase name; `?parent={id}` the children of a tag; each
      with its aliases and item count; with `until` from an earlier range, tags made
      after it are left out of the range and the total (tests).
- [ ] An item count is the number of untrashed items the caller sees that carry the tag
      or any tag beneath it, each item once (tests, with a sensitive item, a trashed item
      and an item carrying both a tag and its child).
- [ ] `GET /api/tags/{id}/items` answers a range of the untrashed items carrying that tag
      itself (not its descendants), in `added_newest` or `added_oldest`, with the grid's
      shape and snapshot as the places of `items-api` have them, and the sensitive filter
      (tests).
- [ ] `PATCH /api/items/{id}/tags` with `add` (tag IDs or names) and `remove` (tag IDs)
      applies all or none and answers the item's tags; a name is matched against names
      and aliases ignoring case, and a name no tag has makes a tag at the root; adding a
      tag the item carries, or removing one it does not, changes nothing (tests).
- [ ] A change of an item's tags sets its changed date and changed by and publishes
      `items_changed` for it, with the device; one that changes nothing does neither
      (tests, the event over `TestServer::events`).
- [ ] `GET /api/items/{id}` answers the item's tags (ID and name), ordered by lowercase
      name (test).
- [ ] `PATCH /api/tags/{id}` renames, moves (`parent`, null for the root), adds and
      removes aliases, all or none, and answers the tag; renaming to one of the tag's own
      aliases makes that alias the name; a name or alias another tag uses is
      `name_taken`; a parent that is the tag itself or beneath it, or no tag, is
      `invalid_request` (tests).
- [ ] A move takes effect for matching at once: an item carrying a tag is matched by its
      new ancestors and no longer by its old ones (unit test on the subtree query).
- [ ] `DELETE /api/tags/{id}` removes the tag from every item and moves its children to
      its parent, or the root (test).
- [ ] Capabilities: reading tags and a tag's items need `view`; making a tag
      `create_tags_and_collections`; changing an item's tags `edit_items`, and also
      `create_tags_and_collections` when a name makes a new tag (403 otherwise, and
      nothing is applied); `PATCH` and `DELETE` of a tag `manage_tags`. Each operation's
      refusals are tested: no token (401), a role without the capability (403).
- [ ] An item the caller does not see (sensitive, or trashed for a caller without
      `triage`) is `not_found` when its tags are changed (test).
- [ ] `crates/hoard-api/openapi.json` is regenerated; data-model.md, server.md, auth.md,
      search-and-viewing.md and the open-questions table in docs/design/README.md
      describe what was built.
- [ ] `cargo xtask check` passes.

## Out of scope

- Merging tags: deferred by the owner (2026-12-09), issue #67.
- Change notices for the tag tree (made, renamed, moved, aliased, deleted): issue #68.
  Only a change of an item's tags is announced.
- Unicode normalization of names: issue #69.
- Finding tags by a prefix of a name or alias, for suggestions: `core-query-editing`,
  which needs it.
- Searching by tag, and validating a query's tags: `search-execution`, which uses
  `tags::resolve` and `tags::carries_sql` from this slice.
- Tags named when adding files: `ingest-commit`.
- Tagging a selection: M3.
- The time an item count or a large tag's grid takes at the full library size: not
  measured here; an issue if a client finds it slow.
- The core's calls for these endpoints and the developer client's commands:
  `core-api-client` is not on `main`; the track adds them before its pull request if
  it is by then.

## Plan

Follow "Adding an endpoint" and "Adding to the schema" in server.md, `api/items.rs` for
handlers, `items::grid` for ranges, and `accounts::name` for name rules.

### Schema: migration `0008-tags.sql`

Follow the schema conventions (STRICT, `*_at` milliseconds, written-out `ON DELETE`).

```sql
-- AUTOINCREMENT, so an ID is never given again: the children's snapshot relies on it.
CREATE TABLE tags (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent_id INTEGER REFERENCES tags (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX tags_by_parent ON tags (parent_id);

-- Every name of a tag: its one name and its aliases, in one namespace.
CREATE TABLE tag_names (
    folded TEXT PRIMARY KEY,          -- the name in Rust's Unicode lowercase
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    tag_id INTEGER NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    alias INTEGER NOT NULL CHECK (alias IN (0, 1))
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX tag_names_one_name ON tag_names (tag_id) WHERE alias = 0;
CREATE INDEX tag_names_by_tag ON tag_names (tag_id);

-- Which items carry which tags, with who added each pair and when.
CREATE TABLE item_tags (
    tag_id INTEGER NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL,
    added_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    PRIMARY KEY (tag_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX item_tags_by_item ON item_tags (item_id);
CREATE INDEX item_tags_by_added_by ON item_tags (added_by);
```

The implementer may change index choices where a test shows a query needs it; the
constraints above stay.

### The API (`hoard-api`)

Doc comments on every type and field. `TagId` follows `ItemId`'s pattern (a transparent
newtype, here over `i64`).

```rust
pub struct TagId(pub i64);

/// A tag as an item carries it, or a step of a tag's path.
pub struct TagRef { pub id: TagId, pub name: String }

/// One tag.
pub struct Tag {
    pub id: TagId,
    pub name: String,
    pub aliases: Vec<String>,          // ordered by lowercase
    pub parent: Option<TagId>,
    pub path: Vec<TagRef>,             // its ancestors, from the root; empty at the root
    pub item_count: u64,               // see "Item counts"
}

/// One tag as a list of children shows it.
pub struct TagSummary { pub id: TagId, pub name: String, pub aliases: Vec<String>, pub item_count: u64 }

/// What a request for a range of tags asks for, in the query string.
#[serde(deny_unknown_fields)]
pub struct TagsQuery { pub parent: Option<TagId>, offset: u32 (default 0),
                       limit: u32 (default 100, 1 to 500), until: Option<i64> }

/// A range of a tag's children, or of the top-level tags.
pub struct TagRange { pub total: u64, pub offset: u32,
                      /// The greatest tag ID among them when first read; null when there were none.
                      pub until: Option<i64>, pub tags: Vec<TagSummary> }

#[serde(deny_unknown_fields)]
pub struct NewTag { pub name: String, #[serde(default)] pub parent: Option<TagId> }

/// What `PATCH /api/tags/{id}` changes; each field present is one change.
#[serde(deny_unknown_fields)]
pub struct TagChange {
    pub name: Option<String>,
    /// Absent: stays. Null: to the root. An ID: under that tag.
    pub parent: Option<Option<TagId>>,  // a small deserialize_with helper tells absent from null
    #[serde(default)] pub add_aliases: Vec<String>,
    #[serde(default)] pub remove_aliases: Vec<String>,
}

/// A tag named by its ID, or by a name or alias (a JSON number or string).
#[serde(untagged)]
pub enum TagChoice { Id(TagId), Name(String) }

/// What `PATCH /api/items/{id}/tags` changes.
#[serde(deny_unknown_fields)]
pub struct ItemTagsChange { #[serde(default)] pub add: Vec<TagChoice>,
                            #[serde(default)] pub remove: Vec<TagId> }
```

`Item` gains `tags: Vec<TagRef>`, ordered by lowercase name. `GridRange` is reused for
a tag's items. `name_taken`'s doc and server.md's row become "another user, or another
tag's name or alias, has the name".

### `hoard_server::tags`

A new module, `src/tags.rs` (or `tags/mod.rs`), with its own `tags::Error` (`NotFound`,
`Invalid(String)`, `NameTaken`, `Forbidden`, `Database`) converting to `ApiFailure` as
`items::Error` does. Every function takes `&Connection` to read or `&Transaction` to
write.

```rust
/// A name as the namespace compares it: trimmed, Rust's `to_lowercase`.
pub fn fold(name: &str) -> String;
/// Trimmed, not empty, at most 128 characters, no control characters.
pub fn valid_name(text: &str) -> Result<String, Error>;

/// The tag whose name or alias is `name`, ignoring case.
pub fn resolve(connection: &Connection, name: &str) -> rusqlite::Result<Option<TagId>>;

/// SQL that is true when the item in `item_column` carries the tag bound to
/// `tag_parameter` or any tag beneath it: ancestors are implied here, never copied.
/// `search-execution` compiles a tag term to this.
pub fn carries_sql(item_column: &str, tag_parameter: &str) -> String;

pub fn create(tx, name: &str, parent: Option<TagId>, now: i64) -> Result<TagId, Error>;
pub fn find(connection, id: TagId, actor: Actor) -> Result<Option<Tag>, Error>;   // hoard_api::Tag
pub fn children(connection, request: &ChildrenRequest, actor: Actor) -> Result<TagRange, Error>;
pub fn change(tx, id: TagId, change: &TagChange) -> Result<(), Error>;
pub fn delete(tx, id: TagId) -> Result<(), Error>;

/// Applies `add` then `remove` to the item's tags, making tags for unknown names when
/// `may_create`; answers whether anything changed. Sets the item's changed date and
/// changed by when it did.
pub fn change_item(tx, item: ItemId, change: &ItemTagsChange, actor: Actor,
                   may_create: bool) -> Result<bool, Error>;
/// The tags an item carries itself, ordered by lowercase name.
pub fn of_item(connection, item: ItemId) -> rusqlite::Result<Vec<TagRef>>;
```

Rules:

- **Names.** A name or alias is stored as given after trimming, with `folded` beside it;
  `folded` is unique across every tag's names and aliases. One that another tag holds is
  `NameTaken`. Adding an alias the tag already has, or its own name, changes nothing;
  removing one it does not have changes nothing. Renaming to the tag's own alias makes
  that alias the name (the alias row becomes the name row); renaming to a different case
  of its own name changes the name's spelling. `PATCH` applies `remove_aliases`, then
  `name`, then `add_aliases`, then `parent`, in one write; any failure rolls back all.
- **Moving.** `parent: null` moves to the root. A parent that does not exist, the tag
  itself, or a tag beneath it, is `Invalid`. Moving touches one row: what an item
  implies changes at once, because ancestors are computed when matching.
- **Deleting.** The tag's children get its parent (null at the root), then the tag is
  deleted, which removes its names and every `item_tags` row with it. Items' changed
  dates do not change.
- **Tagging.** `add` resolves each choice: an ID that is no tag is `Invalid`; a name is
  `resolve`d, and one no tag has is created at the root when `may_create`, `Forbidden`
  otherwise. Choices that resolve to the same tag count once. A pair already present
  stays as it was (its `added_at` and `added_by` unchanged); a new pair records the
  actor and now. `remove` deletes the pairs present; IDs that are no tag, or not carried,
  change nothing. The item is found with `items::state` under the actor's sensitive
  filter (`NotFound` otherwise); the handler also answers `not_found` for a trashed item
  when the principal cannot `triage`, as `GET /api/items/{id}` does.
- **Item counts.** The number of distinct items, not in the Trash and passing the
  actor's sensitive filter, that carry the tag or any tag beneath it.
- **Children.** Ordered by `folded` of the name, then ID. The snapshot is the greatest
  tag ID among the children at the first read (`until`), and later ranges, and their
  total, leave out IDs greater than it. A `parent` that is no tag is `NotFound`. `limit`
  outside 1 to 500 is `Invalid`.

### A tag's items: `items::grid`

Add `Place::Tag(TagId)` to `items::grid::Place`: condition "not trashed and carries this
tag itself" (`trashed_at IS NULL AND id IN (SELECT item_id FROM item_tags WHERE tag_id
= ?)`), sort value `added_at`, orders `added_newest` (default) and `added_oldest`, the
same snapshot and sensitive filter. The query-plan unit test covers it: `item_tags`'s key
serves the tag's condition and no full scan of `items` is made; a temporary B-tree for
the order is accepted for this place and said so in server.md. A tag that does not exist
is `not_found`.

### Handlers: `api/tags.rs`, and `api/items.rs`

Registered in `api::routes()`:

| Operation | Requires | Does |
|---|---|---|
| `GET /tags` | `view` | `tags::children`: `?parent=` or the top level |
| `POST /tags` | `create_tags_and_collections` | `tags::create`; 201 with the `Tag` |
| `GET /tags/{id}` | `view` | `tags::find` |
| `PATCH /tags/{id}` | `manage_tags` | `tags::change`; 200 with the `Tag` |
| `DELETE /tags/{id}` | `manage_tags` | `tags::delete`; 204 |
| `GET /tags/{id}/items` | `view` | `items::grid` for `Place::Tag`, query `GridQuery` |
| `PATCH /items/{id}/tags` | `edit_items` | `tags::change_item` with `may_create = principal.can(CreateTagsAndCollections)`, through `state.write_and_publish`; 200 with the item's tags |

`PATCH /items/{id}/tags` publishes, when something changed,
`ItemsChange { items: [id], places: state.places(), device: Some(device), hidden:
state.sensitive }`, from the item's state read in the same write. `GET /items/{id}`
fills `tags` with `tags::of_item` in its read. Give each operation an `operation_id`
where utoipa's default would collide with another (as `change_item` did).

### Tests

- Integration tests in `crates/hoard-server/tests/tags.rs` over the socket, one or more
  per acceptance check, using `TestServer::add_item`, `pair` and `events`. Add to
  `tests/support/mod.rs` only what the tests need (for example a helper that makes a
  tag by `POST` and returns its ID).
- Unit tests in `tags` against `accounts::new_database()` (or a migrated in-memory
  database): `fold` and `valid_name`; the namespace across names and aliases; the
  subtree match through `carries_sql` (an item carrying a grandchild matches the
  grandparent; after a move, the new ancestors and not the old); a move into the tag's
  own subtree refused; delete moving children up; counts with trashed and sensitive
  items and an item carrying a tag and its child.
- The query-plan test in `items::grid` extended to `Place::Tag`.

### Documentation

- data-model.md, Tags: the decisions below, the namespace's case rule, delete moving
  children up, the pairs kept with who and when, and merging deferred (#67) where the
  **Open** paragraph was.
- server.md: a "Tags" section under "HTTP API" with the endpoints, the children's
  ranges and snapshot, a tag's items and its accepted temporary B-tree; "Events": an
  item's tags changing is announced, the tree's changes are not yet (#68), and a client
  showing a tag's items reads every `items_changed` as maybe changing them; "Errors":
  `name_taken`'s row; "Where code goes": `hoard_server::tags` and `api::tags`.
- auth.md: tagging with a name that makes a tag also needs
  `create_tags_and_collections`; the API table gains nothing (it lists account
  operations only).
- search-and-viewing.md, Browsing: a tag's children and items are built, and what its
  tile counts.
- README.md's open questions: the tags row is settled, except merging (#67).

## Decisions made here

Owner's answers, 2026-12-09, written into data-model.md's Tags section and the
open-questions table in this commit:

- Merging tags is deferred to issue #67; the M3 tag manager's design keeps it, and what
  it does stays open there.
- Deleting a tag with children moves them to its parent, or the root.
- A tag as a place shows the items carrying that tag itself; its count, on a tile and in
  the tag manager, is everything a search for it finds: items carrying it or any tag
  beneath it.
- Names and aliases are compared by Unicode lowercase (Rust's `to_lowercase`), kept as
  a folded column with one unique key.
- Tagging operations are not kept once applied: the database holds the current pairs,
  each with who added it and when; a remove deletes the pair.

Orchestrator's choices, within those, for the owner's approval with the plan: names at
most 128 characters; changing an item's tags sets its changed date; tagging with a name
that makes a tag needs `create_tags_and_collections` as well as `edit_items`; a tag's
children held still by the greatest tag ID.

## State

Approved by the owner, 2026-12-09. Built, and `cargo xtask check` passes: schema
`0008-tags`, `hoard_api` types, `hoard_server::tags`, `Place::Tag`, `api::tags`,
`PATCH /api/items/{id}/tags`, unit and integration tests (`tests/tags.rs`), the
regenerated OpenAPI document and the design files.

Finish-slice: 1 acceptance checks shown by the orchestrator's own check run (17
integration tests in `tests/tags.rs`, the `tags` and `items::grid` unit tests); for "Not
verified": tagging with a new name by a role with `edit_items` but not
`create_tags_and_collections`, and tagging a trashed item without `triage`, are not
testable over HTTP (no role has those combinations; the first is unit-tested). 2
`cargo xtask check` passes. 3 scope matches the plan file for file. 4 design files
compared; server.md's "owner's choice" for the tag grid's temporary B-tree is to read
"accepted with the slice's plan". 5 review done on Opus: the defects below go to the implementer; the zero-width and
bidi characters that `valid_name` accepts are added to issue #69; the 403 for a new name
without `create_tags_and_collections` stays under "Not verified".

## Next step

Implementer: fix the review's defects, then run `cargo xtask check`.

1. `tags::fold` folds by `to_uppercase()` then `to_lowercase()` of the trimmed name, so
   that "ΟΔΟΣ", "οδος" and "οδοσ" are one name (Rust's `to_lowercase` alone applies the
   final-sigma rule); "ß" and "ss" become one name too, as Unicode case folding has it.
   Unit test with those strings, and an HTTP test that the second is `name_taken`.
   data-model.md and server.md say how names are compared (upper, then lower).
2. `PATCH /api/items/{id}/tags` for an item that is not found (or not seen) answers
   `not_found` with a message about the item, not "no such tag". Test the message.
3. Put `items::Error::NotFound`'s Display back to "no such item"; a missing tag in
   `GET /api/tags/{id}/items` answers `not_found` with a message about the tag (the
   handler or `grid` checks the tag). Remove the unused `From<items::Error> for
   tags::Error`.
4. `Place::Tag`'s condition binds the tag ID as a parameter instead of writing it into
   the SQL, so the cached statements stay a fixed few; keep the query-plan test passing.
5. server.md: under Grids, "The places" names a tag's place, and the snapshot's list of
   what still comes in under `until` names an item tagged after the first read (its
   added date is old); "Children's snapshot" adds that a tag moved in with an ID at or
   below `until` appears, and that a rename reorders the list. The tag grid's temporary
   B-tree is "accepted with the slice's plan", not "owner's choice". data-model.md, Tags:
   remove the stray blank line that splits the bullet list.
