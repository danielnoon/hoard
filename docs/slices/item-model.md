# Slice: item-model

- Track: items, milestone M1
- Design areas: [data-model.md](../design/data-model.md),
  [server.md](../design/server.md) (schema conventions, adding to the schema, where code
  goes, the blob store's "what the code around the store must hold to"),
  [auth.md](../design/auth.md#sensitive-items), [dependencies.md](../design/dependencies.md)
- Model: medium. The hardest decisions left to the implementer are how to keep "one
  default version per page" and "time-ordered IDs" true in SQL and code; the schema,
  the types and the operations are fixed below, and the patterns are
  `accounts::users` and migration 0003.

## Goal

Items, with their pages, versions, attachments, built-in fields, attribution and state
(Inbox, sensitive, Trash), are tables in the database with UUIDv7 IDs, and
`hoard_server::items` creates an item, reads one through the sensitive filter, and
changes its state.

## Acceptance checks

- [ ] Migration `0004-items.sql` creates `blobs`, `items`, `pages`, `versions` and
      `attachments` as below; the existing migration tests (STRICT, numbering, list)
      pass with it.
- [ ] `items::create` makes an item from one or more pages (one version each) and any
      attachments, records each blob in `blobs`, and the item starts in the Inbox, not
      sensitive, not trashed, with `added_*` and `changed_*` set to the creator and now
      (unit test).
- [ ] `items::find` returns the item with its pages in order, each page's versions with
      the default marked, its attachments, its kind (the default version of its first
      page), its page count and every built-in field (unit test).
- [ ] An item ID is a version-7 UUID whose time is the creation's millisecond, so IDs of
      items made in later milliseconds sort after earlier ones, as values and as the
      16 bytes stored (unit test on `ItemId::new_v7` with given times, and on two
      created items).
- [ ] A sensitive item is `None` from `find` and `NotFound` from every state operation
      when the actor does not see sensitive items, and is found and changed when they
      do (unit test).
- [ ] `set_inbox`, `set_sensitive`, `trash` and `restore` change the state and set
      `changed_at` and `changed_by`; `trash` records `trashed_at`, `restore` clears it;
      an operation that changes nothing writes nothing, `changed_at` included (unit
      tests).
- [ ] The schema refuses: a second default version on a page, a rating outside 1 to 5,
      a blob ID not of the form `b3:` + 64 hex digits, an item ID not 16 bytes, two
      pages at one position of an item, an attachment role outside the five (unit
      tests that write the bad row directly).
- [ ] Removing a user clears `added_by` and `changed_by` on their items, and the items
      remain (unit test).
- [ ] Deleting an item's row deletes its pages, versions and attachments; a `blobs` row
      still referenced by a version or attachment cannot be deleted (unit test).
- [ ] `items::create` with no pages is `Error::Invalid` and writes nothing (unit test).
- [ ] `hoard-api` has `ItemId`, `Kind` and `AttachmentRole`, with serde round-trip
      tests; `ItemId` is written as the lowercase hyphenated UUID.
- [ ] `docs/design/data-model.md`, `server.md` and `dependencies.md` describe what was
      built.
- [ ] `cargo xtask check` passes.

## Out of scope

- Any HTTP endpoint, the grid, listing and its indexes, and the measurement at 1M
  items: `items-api` (issue #19).
- Editing built-in fields (title, description, artist, source URL, rating, content
  date): `custom-fields`, whose field edits as operations cover built-in fields too
  (the roadmap line says so after this slice).
- Setting extracted values (media type, width, height, duration, content date, artist):
  `probe-and-metadata`, which adds the update it needs.
- Purging (deleting an item for good, and blob rows nothing references): `trash-purge`.
- Alternate versions after creation, attaching files later, combining and splitting:
  M3, with their screens.
- Bulk state operations over a selection: M3.
- Committing an upload into an item, duplicates: `ingest-commit`.
- Tags, collections, custom fields on items: their slices.
- Hiding built-in fields a library does not use: an issue for M3's Library Settings,
  filed by the orchestrator.

## Plan

### Dependency

Add `uuid = { version = "1.29.3", default-features = false, features = ["std", "v7", "serde"] }`
to `[workspace.dependencies]` and use it from `hoard-api` and `hoard-server`. Turn on
utoipa's `uuid` feature in the workspace entry so a `Uuid` documents as
`format: uuid`. The random bits come from the `getrandom` 0.4 the server already has:
do not enable uuid's `rng` features. Record it in `dependencies.md` (Server table, new
row "IDs": uuid 1.29.3, released 2026-11-17, MIT OR Apache-2.0, owner's choice
2026-12-09 over hand-rolling and over a 53-bit integer, no required dependencies).

### `hoard-api`

Beside `Role`, following its pattern (doc comments, serde snake case, `Unknown` with
`#[serde(other, skip_serializing)]` for the enums):

```rust
/// An item's ID: a version-7 UUID, time-ordered to the millisecond.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct ItemId(pub uuid::Uuid);

impl ItemId {
    /// A new ID for an item made at `unix_ms`, with `random` as its 74 random bits
    /// (only the bits the layout has room for are used).
    pub fn new_v7(unix_ms: u64, random: [u8; 10]) -> ItemId; // uuid::Builder::from_unix_timestamp_millis
    pub fn as_bytes(&self) -> &[u8; 16];
    pub fn from_bytes(bytes: [u8; 16]) -> ItemId;
}
impl fmt::Display for ItemId; // lowercase hyphenated
impl FromStr for ItemId;       // what uuid parses

pub enum Kind { Image, Animation, Video, Audio, Other, Unknown }
pub enum AttachmentRole { Subtitles, Cover, Lyrics, Notes, Other, Unknown }
```

Each enum gets a `pub fn as_str(self) -> &'static str` / `from_str`-style pair only if
the server needs it for the column; otherwise the server maps them as
`accounts::users` maps `Role` (`role_column`, `role_from_column`).

### Migration `crates/hoard-server/migrations/0004-items.sql`

Add its line to `db::migrations::MIGRATIONS`. Comments in the file say what each table
is, as 0003's do. Exactly this shape:

```sql
-- Stored bytes the items refer to; the files themselves are the blob store's.
CREATE TABLE blobs (
    id TEXT PRIMARY KEY
        CHECK (length(id) = 67 AND substr(id, 1, 3) = 'b3:'
               AND substr(id, 4) NOT GLOB '*[^0-9a-f]*'),
    size INTEGER NOT NULL CHECK (size >= 0)
) STRICT, WITHOUT ROWID;

CREATE TABLE items (
    -- A version-7 UUID's 16 bytes: byte order is time order.
    id BLOB NOT NULL UNIQUE CHECK (length(id) = 16),
    title TEXT,
    description TEXT,
    artist TEXT,
    source_url TEXT,
    rating INTEGER CHECK (rating BETWEEN 1 AND 5),
    content_at INTEGER,
    inbox INTEGER NOT NULL DEFAULT 1 CHECK (inbox IN (0, 1)),
    sensitive INTEGER NOT NULL DEFAULT 0 CHECK (sensitive IN (0, 1)),
    trashed_at INTEGER,
    added_at INTEGER NOT NULL,
    added_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    changed_at INTEGER NOT NULL,
    changed_by INTEGER REFERENCES users (id) ON DELETE SET NULL
) STRICT;
-- A rowid table, not WITHOUT ROWID: a description makes rows too wide for one.

CREATE TABLE pages (
    id INTEGER PRIMARY KEY,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    UNIQUE (item_id, position)
) STRICT;

CREATE TABLE versions (
    id INTEGER PRIMARY KEY,
    page_id INTEGER NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
    blob_id TEXT NOT NULL REFERENCES blobs (id) ON DELETE RESTRICT,
    is_default INTEGER NOT NULL CHECK (is_default IN (0, 1)),
    file_name TEXT,
    media_type TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'animation', 'video', 'audio', 'other')),
    width INTEGER CHECK (width > 0),
    height INTEGER CHECK (height > 0),
    duration_ms INTEGER CHECK (duration_ms >= 0),
    added_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX versions_one_default ON versions (page_id) WHERE is_default = 1;
CREATE INDEX versions_by_page ON versions (page_id);
CREATE INDEX versions_by_blob ON versions (blob_id);

CREATE TABLE attachments (
    id INTEGER PRIMARY KEY,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('subtitles', 'cover', 'lyrics', 'notes', 'other')),
    blob_id TEXT NOT NULL REFERENCES blobs (id) ON DELETE RESTRICT,
    file_name TEXT,
    media_type TEXT,
    added_at INTEGER NOT NULL
) STRICT;
CREATE INDEX attachments_by_item ON attachments (item_id);
CREATE INDEX attachments_by_blob ON attachments (blob_id);
CREATE INDEX items_by_added_by ON items (added_by);
CREATE INDEX items_by_changed_by ON items (changed_by);
```

The last two indexes keep `ON DELETE SET NULL` from scanning every item when a user is
removed. Grid indexes are `items-api`'s. "At least one version per page" and "a page has
a default" are kept by `items::create` (the only code that writes pages in this slice)
and tested there, not by the schema.

### `hoard_server::items` (`crates/hoard-server/src/items.rs`, or `items/mod.rs` if it grows)

Follows `accounts`: queries take `&Connection` to read and `&Transaction` to write, run
inside `Database::read`/`write`; its own `Error` with `From<Error> for ApiFailure`
(`NotFound` → `not_found`, `Invalid` → `invalid_request`, `Database` → `internal`
through the existing conversion). Times from `accounts::now()` (move it to a shared
place such as `crate::time::now` if that reads better; keep one function).

```rust
/// Who is acting, as far as items care.
#[derive(Clone, Copy, Debug)]
pub struct Actor { pub user: i64, pub sees_sensitive: bool }
impl From<&auth::Principal> for Actor;

pub struct NewItem { pub pages: Vec<NewVersion>, pub attachments: Vec<NewAttachment> }
// One NewVersion per page, in page order; it is that page's default and only version.
pub struct NewVersion { pub blob: blobs::Stored, pub file_name: Option<String>,
                        pub media_type: Option<String>, pub kind: Kind }
pub struct NewAttachment { pub role: AttachmentRole, pub blob: blobs::Stored,
                           pub file_name: Option<String>, pub media_type: Option<String> }

pub struct Item {
    pub id: ItemId,
    pub kind: Kind, pub page_count: u32,
    pub title: Option<String>, pub description: Option<String>, pub artist: Option<String>,
    pub source_url: Option<String>, pub rating: Option<u8>, pub content_at: Option<i64>,
    pub inbox: bool, pub sensitive: bool, pub trashed_at: Option<i64>,
    pub added_at: i64, pub added_by: Option<i64>,
    pub changed_at: i64, pub changed_by: Option<i64>,
    pub pages: Vec<Page>, pub attachments: Vec<Attachment>,
}
pub struct Page { pub position: u32, pub versions: Vec<Version> } // default first, then by id
pub struct Version { pub id: i64, pub blob: BlobId, pub size: u64, pub is_default: bool,
                     pub file_name: Option<String>, pub media_type: Option<String>, pub kind: Kind,
                     pub width: Option<u32>, pub height: Option<u32>, pub duration_ms: Option<u64> }
pub struct Attachment { pub id: i64, pub role: AttachmentRole, pub blob: BlobId, pub size: u64,
                        pub file_name: Option<String>, pub media_type: Option<String> }

pub fn create(tx: &Transaction, new: &NewItem, by: i64) -> Result<ItemId, Error>;
pub fn find(connection: &Connection, id: ItemId, actor: Actor) -> rusqlite::Result<Option<Item>>;
pub fn set_inbox(tx: &Transaction, id: ItemId, inbox: bool, actor: Actor) -> Result<(), Error>;
pub fn set_sensitive(tx: &Transaction, id: ItemId, sensitive: bool, actor: Actor) -> Result<(), Error>;
pub fn trash(tx: &Transaction, id: ItemId, actor: Actor) -> Result<(), Error>;
pub fn restore(tx: &Transaction, id: ItemId, actor: Actor) -> Result<(), Error>;
```

- `create`: `Invalid` when `pages` is empty. Each blob gets
  `INSERT INTO blobs (id, size) VALUES (?, ?) ON CONFLICT (id) DO NOTHING`. The ID is
  `ItemId::new_v7(now, random)` with the random bytes from `getrandom`; a failure of
  `getrandom` is an `Error` variant that maps to `internal`, as `accounts::Error::Random`
  does. Pages get positions 0, 1, 2…; each version is the default; `added_at` of
  versions and attachments is the item's.
- `find` returns `None` for no such item and for a sensitive item the actor does not
  see. A trashed item is returned with `trashed_at`; whether a caller shows it is the
  caller's. The blob's `size` comes from `blobs`.
- The four state operations: `NotFound` for no item or one the actor does not see.
  A change sets the column and `changed_at = now`, `changed_by = actor.user`. When the
  item is already in the asked state (`trash` of a trashed item, `restore` of one not in
  the Trash, `set_inbox(true)` of an item in the Inbox…) nothing is written. Trash and
  the other states are independent: an item keeps its Inbox and sensitive state while
  in the Trash, and the operations work on a trashed item.

### Tests

Unit tests in the module, against `accounts::new_database()` (migrated, foreign keys
on), one per acceptance check above, test-first. Write bad rows with plain SQL for the
schema checks. Use a user made by `accounts::users::create` for attribution and
removal. `hoard-api` gets serde round-trip tests for `ItemId` (string form), `Kind` and
`AttachmentRole` (an unknown word reads as `Unknown`).

### Documentation

- `data-model.md`: the structure is settled (drop the **Proposed** paragraph, cite
  decision 0006 and say it was confirmed on 2026-12-09); IDs are UUIDv7; the built-in
  field list as settled, with where each lives (item, version, blob, counted) and that
  every editable one may be empty; the state columns (`inbox`, `sensitive`,
  `trashed_at`) and that the Trash records when; attribution cleared when a user is
  removed. Keep it at the design file's level: the SQL stays in the migration.
- `server.md`: `hoard_server::items` in "Where code goes"; "The `blobs` table is
  `item-model`'s" becomes a statement of what exists (the `blobs` table, its size
  column, written by `items::create`).
- `dependencies.md`: the uuid row above.

## Decisions made here

Owner's answers, 2026-12-09, written into [data-model.md](../design/data-model.md) and
[dependencies.md](../design/dependencies.md) in this commit:

- The page-and-version structure is confirmed as drawn
  ([decision 0006](../decisions/0006-multi-file-items.md)).
- Item IDs are UUIDv7 (over the recommended 53-bit integer and over AUTOINCREMENT),
  from the `uuid` crate 1.29.3 (over hand-rolling).
- The built-in fields are as proposed plus **artist**, a single text value; rating is
  unset or 1 to 5. Every editable built-in field may be empty and none is needed to add
  an item; hiding fields a library does not use is for M3.
- When a user is removed, their items' `added_by` and `changed_by` become nobody.

## State

Approved by the owner, 2026-12-09.

Built: migration 0004, `hoard_api` types, `hoard_server::items`, design files. `cargo xtask check` passes.

Finish-slice: 1 acceptance checks shown (items 14 tests, hoard-api 10 tests pass); 2 `cargo xtask check` passes; 3 scope matches the plan; 4 docs compared, decision 0034 written; 5 review done on Opus; three defects go back to the implementer (below), the rest are filed or dropped.

## Next step

Implementer, fix the review's three defects, test-first where a test can show it, then run `cargo xtask check`:

1. The plan asked for uuid's `v7` feature and also for none of its randomness, but in uuid 1.29.3 `v7 = ["rng"]`, so getrandom comes in through uuid. Drop `v7` from the workspace entry's features (`std`, `serde` stay); `Builder::from_unix_timestamp_millis` and `get_version_num` are not behind it. Show with `cargo tree -p hoard-server -i uuid -e features` that no `rng` feature is on. (`dependencies.md` already says `std` and `serde`.)
2. The `blobs.id` CHECK accepts `'b3:' || 64 hex || char(0) || 'junk'`, because `length()` and `GLOB` stop at a NUL. Add `length(CAST(id AS BLOB)) = 67` to the CHECK in `0004-items.sql` (not merged yet, so edit it in place) and a schema test with that value.
3. In `items::create`, `record_blob` can return `Invalid` (size over `i64::MAX`) after the item and page rows are written, against the comment that everything refusable is checked first. Do the size conversion in the pre-check loop, with a test that a too-large size writes nothing.
