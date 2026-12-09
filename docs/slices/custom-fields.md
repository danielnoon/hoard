# Slice: custom-fields

- Track: organising, milestone M1
- Design areas: [data-model.md](../design/data-model.md#fields) (fields, the decisions
  below), [server.md](../design/server.md) (HTTP API, items, events, errors, adding an
  endpoint, adding to the schema; `tags` and `collections` as the pattern),
  [auth.md](../design/auth.md) (capabilities), [search-and-viewing.md](../design/search-and-viewing.md#the-line-with-validation)
  (keys), [README.md](../design/README.md#open-questions) (custom field types)
- Model: medium (the roadmap's size). The hardest part left to the implementer is the
  value storage and its checks (one typed column per kind of value, a choice held by
  ID so that a rename follows and a removal in use is refused by the schema); the API
  shape, the keys and every rule are fixed below.

## Goal

An admin defines typed custom fields, items carry values for them, and every field edit
is an operation on one field of one item, the editable built-in fields' included, each
field named by its key.

## Acceptance checks

- [ ] `POST /api/fields` defines a field with a key, a name and a type (text, number,
      date, URL, single choice with its choices, yes/no) and answers it (201); a key
      that is not one the query language can write, is a built-in key or a query
      keyword, or another field's key, compared as names are, is refused
      (`invalid_request` or `name_taken`); a name another field has is `name_taken`
      (tests).
- [ ] `GET /api/fields` answers every custom field with its key, name, type and choices
      (`view`) (test).
- [ ] `PATCH /api/fields/{id}` renames, changes the key, changes the type while no item
      has a value for the field (`in_use` otherwise), adds, renames and removes choices,
      all or none; renaming a choice changes what every item using it reads; removing a
      choice an item uses is `in_use` (tests).
- [ ] `DELETE /api/fields/{id}` deletes the field and every item's value for it (test).
- [ ] `PATCH /api/items/{id}/fields` with `set` (key and value) and `clear` (keys)
      applies all or none and answers 204; a value is checked against its field's type
      (a number for a number, an integer of milliseconds for a date, an absolute URL for
      a URL, one of the choices by name for a choice, a boolean for yes/no, 1 to 5 for
      the rating); an unknown key, a built-in field that cannot be edited, and a value
      of the wrong type are `invalid_request` (tests).
- [ ] The built-in fields title, description, artist, source, rating and date are set
      and cleared through the same operation, and `GET /api/items/{id}` answers them as
      before (tests).
- [ ] `GET /api/items/{id}` answers the item's custom field values with their keys,
      only those that have one (test).
- [ ] A field edit that changes something sets the item's changed date and changed by
      and publishes `items_changed` with the device; one that changes nothing does
      neither (tests).
- [ ] An item the caller does not see is `not_found` for a field edit (test).
- [ ] Capabilities: `GET /api/fields` needs `view`; defining, changing and deleting a
      field `define_fields`; editing an item's fields `edit_items`. Each operation's
      refusals are tested: no token (401), a role without the capability (403).
- [ ] `crates/hoard-api/openapi.json` is regenerated; data-model.md, server.md,
      search-and-viewing.md and the open-questions table describe what was built.
- [ ] `cargo xtask check` passes.

## Out of scope

- Searching, sorting and filtering by a field, and the indexes that serves:
  `search-execution`, which names no key of its own beyond those fixed here.
- Listing the built-in fields with their types for a client's suggestions:
  `core-query-editing`, with `search-execution`'s reading of values.
- Multi-value fields: not in v1 (owner, 2026-12-09).
- Change notices for field definitions (defined, renamed, retyped, deleted): issue #80.
- Editing fields over a selection: M3.
- Fields filled from a file's metadata: `probe-and-metadata`.
- Ordering fields by hand for display: an issue if a screen needs it.
- The core's calls and the developer client's commands: the track's step 4.

## Plan

Follow `tags` and `collections`: their modules, handlers, all-or-none writes,
`write_and_publish` and tests are the pattern.

### Keys

`hoard-api` gains the fixed keys, as constants beside the types:

```rust
/// The keys of the built-in fields (data-model.md), in the order the design lists them.
pub const BUILT_IN_KEYS: &[&str] = &["title", "description", "artist", "source", "rating",
    "date", "added", "added_by", "changed", "changed_by", "kind", "type", "size", "width",
    "height", "duration", "pages"];
/// Those an operation may set or clear.
pub const EDITABLE_KEYS: &[&str] = &["title", "description", "artist", "source", "rating", "date"];
/// Keys the query language keeps for itself.
pub const QUERY_KEYWORDS: &[&str] = &["is", "in", "text"];
```

A custom field's key passes `hoard_query::is_valid_key` (add `hoard-query` as a
dependency of `hoard-server`; it is the workspace's own crate), is at most 64
characters, and neither it nor its fold is a built-in key or a query keyword. Keys are
compared by `names::fold`, and unique by that fold; the key is stored as given.

### Schema: migration `0010-fields.sql`

```sql
-- A field an admin defined. AUTOINCREMENT, so an ID is never given again.
CREATE TABLE fields (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    key TEXT NOT NULL,
    key_folded TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    name_folded TEXT NOT NULL UNIQUE,
    type TEXT NOT NULL CHECK (type IN ('text', 'number', 'date', 'url', 'choice', 'yes_no')),
    created_at INTEGER NOT NULL
) STRICT;

-- The choices of a single-choice field, in the order given.
CREATE TABLE field_choices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    field_id INTEGER NOT NULL REFERENCES fields (id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    folded TEXT NOT NULL,
    position INTEGER NOT NULL,
    UNIQUE (field_id, folded)
) STRICT;

-- An item's value for a custom field; no row is an empty value. Exactly one of the
-- value columns is set, the one the field's type uses.
CREATE TABLE item_fields (
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    field_id INTEGER NOT NULL REFERENCES fields (id) ON DELETE CASCADE,
    text_value TEXT,                 -- text, url
    number_value REAL,               -- number
    integer_value INTEGER,           -- date (milliseconds), yes/no (0 or 1)
    -- A choice in use cannot be deleted: removing it is refused while items use it.
    choice_id INTEGER REFERENCES field_choices (id) ON DELETE RESTRICT,
    PRIMARY KEY (item_id, field_id),
    CHECK ((text_value IS NOT NULL) + (number_value IS NOT NULL)
           + (integer_value IS NOT NULL) + (choice_id IS NOT NULL) = 1)
) STRICT, WITHOUT ROWID;
CREATE INDEX item_fields_by_field ON item_fields (field_id);
CREATE INDEX item_fields_by_choice ON item_fields (choice_id);
```

Deleting a field deletes its `item_fields` rows first, in the same write, so the
`RESTRICT` on a choice never meets a cascade in the wrong order; a test covers a field
whose choices are in use.

### The API (`hoard-api`)

```rust
pub struct FieldId(pub i64);
pub struct ChoiceId(pub i64);
pub enum FieldType { Text, Number, Date, Url, Choice, YesNo, Unknown }   // snake case; `yes_no`
pub struct Choice { pub id: ChoiceId, pub name: String }
pub struct Field { pub id: FieldId, pub key: String, pub name: String, pub r#type: FieldType,
                   pub choices: Vec<Choice> }           // in order; empty unless a choice field
#[serde(deny_unknown_fields)]
pub struct NewField { pub key: String, pub name: String, pub r#type: FieldType,
                      #[serde(default)] pub choices: Vec<String> }
#[serde(deny_unknown_fields)]
pub struct FieldChange {
    pub key: Option<String>, pub name: Option<String>, pub r#type: Option<FieldType>,
    #[serde(default)] pub add_choices: Vec<String>,
    #[serde(default)] pub rename_choices: Vec<Choice>,
    #[serde(default)] pub remove_choices: Vec<ChoiceId>,
}
/// A field's value in JSON: a string (text, URL, a choice's name), a number, an integer
/// (a date's milliseconds, the rating) or a boolean (yes/no).
#[serde(untagged)]
pub enum FieldValue { Bool(bool), Integer(i64), Number(f64), Text(String) }
pub struct ItemField { pub key: String, pub value: FieldValue }
#[serde(deny_unknown_fields)]
pub struct ItemFieldsChange {
    #[serde(default)] pub set: Vec<ItemField>,
    #[serde(default)] pub clear: Vec<String>,
}
```

`Item` gains `fields: Vec<ItemField>`, the custom values it has, ordered by the field's
name folded. A `FieldValue` holding an `f64` cannot derive `Eq`: drop `Eq` from the
types that hold one (`Item` among them) and keep `PartialEq`. `ErrorCode` gains `in_use`
(409): "the field's type cannot change, or the choice cannot be removed, while items use
it"; its row goes into server.md's table and its status into `ApiFailure::status`.
Strings for the new code go into the strings catalog if error codes have copy there.

### `hoard_server::fields`

A module like `tags`, with `fields::Error` (`NotFound`, `NoSuchItem`, `Invalid(String)`,
`NameTaken`, `InUse`, `Database`).

```rust
pub fn valid_key(text: &str) -> Result<String, Error>;
pub fn list(connection) -> rusqlite::Result<Vec<Field>>;          // by name folded
pub fn define(tx, new: &NewField, now: i64) -> Result<FieldId, Error>;
pub fn find(connection, id: FieldId) -> rusqlite::Result<Option<Field>>;
pub fn change(tx, id: FieldId, change: &FieldChange) -> Result<(), Error>;
pub fn delete(tx, id: FieldId) -> Result<(), Error>;
/// The field with this key, by fold, for search-execution and the edits.
pub fn by_key(connection, key: &str) -> rusqlite::Result<Option<Field>>;
/// Applies `clear`, then `set`; answers whether anything changed, and sets the item's
/// changed date and changed by when it did.
pub fn change_item(tx, item: ItemId, change: &ItemFieldsChange, actor: Actor,
                   may_triage: bool) -> Result<bool, Error>;
/// The item's custom values.
pub fn of_item(connection, item: ItemId) -> rusqlite::Result<Vec<ItemField>>;
```

Rules:

- **Defining.** `name` by `names::valid_name`, unique by fold (`NameTaken`); `key` by
  `valid_key`, unique by fold (`NameTaken`); a choice field needs at least one choice,
  and choices are names by `names::valid_name`, unique within the field by fold; another
  type with choices is `Invalid`.
- **Changing.** Applied as `remove_choices`, `rename_choices`, `add_choices`, `name`,
  `key`, `type`, in one write; any failure rolls back all. A type that differs is
  `InUse` when any item has a value for the field; changing to `choice` needs the
  choices after this change to be at least one; changing away from `choice` deletes its
  choices. Removing a choice an item uses is `InUse` (the schema's `RESTRICT`, mapped,
  or a check first). A choice ID that is not this field's is `Invalid`.
- **Values.** By the field's type: text, a string (an empty string clears it); number,
  a finite number (an integer is accepted); date, an integer of milliseconds since the
  epoch; URL, a string that is an absolute URL by the hand-written rule below (no new
  dependency); choice, a string matched by fold against the field's choices; yes/no, a
  boolean. Built-ins: title, description, artist, strings (an empty string clears);
  source, a URL; rating, an integer 1 to 5; date, an integer of milliseconds (the
  item's `content_at`). A key no field has, one of the built-in keys not in
  `EDITABLE_KEYS`, a key given twice in one request, and a value of the wrong type are
  `Invalid`. Clearing a field without a value changes nothing; setting the value the item
  has changes nothing.
- **An absolute URL**: a scheme (an ASCII letter, then letters, digits, `+`, `-` or
  `.`), a `:`, and at least one more character, with no whitespace or control
  characters; at most 2048 characters.
- **The item** is found under the actor's sensitive filter, and a trashed one only when
  `may_triage`, as `collections::change_items` does; otherwise `NoSuchItem`, which the
  handler answers as `not_found`.

### Handlers: `api/fields.rs`, and `api/items.rs`

| Operation | Requires | Does |
|---|---|---|
| `GET /fields` | `view` | `fields::list`, whole (bounded by what an admin defines) |
| `POST /fields` | `define_fields` | `fields::define`; 201 with the `Field` |
| `PATCH /fields/{id}` | `define_fields` | `fields::change`; 200 with the `Field` |
| `DELETE /fields/{id}` | `define_fields` | `fields::delete`; 204 |
| `PATCH /items/{id}/fields` | `edit_items` | `fields::change_item` through `state.write_and_publish`; 204; publishes `items_changed` with the item's places, the device and `hidden` as the item's sensitivity, when something changed |

`GET /items/{id}` fills `fields` with `fields::of_item` in its read.

### Tests

- Integration tests in `crates/hoard-server/tests/fields.rs`, one or more per
  acceptance check, as `tests/tags.rs` and `tests/collections.rs` do.
- Unit tests in `fields` on a migrated in-memory database: `valid_key` (the query
  language's rule, built-in keys and keywords by fold, length); each type's values,
  right and wrong; the URL rule; choice rename following and removal refused while
  used; type change refused while used and allowed when not; delete with choices in
  use; `by_key` by fold; built-in edits writing the item's columns.

### Documentation

- data-model.md, Fields: the six types with what a value is, the built-in keys and which
  are editable, a field's key rules, the decisions below; "Proposed custom field types"
  becomes settled.
- search-and-viewing.md: the keys were written with the plan; check that it agrees with
  what was built.
- server.md: a "Fields" section under "HTTP API" with the endpoints and value rules;
  "Items": edits to built-in fields are built; "Events": field edits are announced,
  field definitions not yet (#80); "Errors": `in_use`; "Where code goes":
  `fields` and `api::fields`.
- README.md's open questions: done with the plan (the custom field types row removed;
  the `search-execution` row no longer asks for the keys to be named).

## Decisions made here

Owner's answers, 2026-12-09, written into data-model.md's Fields section and
search-and-viewing.md in this commit:

- The custom field types are text, number (a decimal), date (a moment in milliseconds,
  like every time in the API, shown by clients in local time), URL, single choice and
  yes/no; each value may be empty; no multi-value fields in v1.
- The built-in fields' keys are named now: title, description, artist, source, rating,
  date (the content date), added, added_by, changed, changed_by, kind, type (the media
  type), size, width, height, duration, pages; title, description, artist, source,
  rating and date are editable. A custom key may not be one of these or a query keyword
  (`is`, `in`, `text`). `search-execution` uses them unchanged.
- A choice has an ID: renaming it changes every item using it; removing a choice items
  use is refused until they are changed.
- A field's type changes only while no item has a value for it; its name and key change
  at any time.

Orchestrator's choices, within those, for the owner's approval with the plan: keys and
field names are compared as tag names are and unique by that; keys at most 64
characters; an empty string clears a text value; the URL rule is hand-written, with no
dependency; a field edit sets the item's changed date; a new error code `in_use`;
definitions are not announced yet (#80).

## State

Approved by the owner, 2026-12-09. Built: the keys and types in `hoard-api`, migration
`0010-fields`, `hoard_server::fields` with unit tests, `api::fields` and
`PATCH /api/items/{id}/fields`, `tests/fields.rs`, the regenerated OpenAPI document,
data-model.md and server.md. README's open questions and search-and-viewing.md already
agreed. `cargo xtask check` passes.

Finish-slice: 1 acceptance checks shown by the orchestrator's own check run (the
integration tests in `tests/fields.rs` and the `fields` unit tests; 692 tests in all
passing); for "Not verified": a trashed item refused to a caller without `triage` is
unit-tested only (no role has `edit_items` without `triage`); the tests were written
with the code, not seen failing first. 2 `cargo xtask check` passes. 3 scope matches
the plan (Cargo.lock and hoard-server's Cargo.toml for the hoard-query path
dependency, `api/error.rs` for `in_use`). 4 design files compared with the code: they
match. 5 review done on Opus: the defects below go to the implementer; the rest is an
issue (key matching trims, `in_use` counts unseen items, choices read for every lookup)
and a note for `search-execution` (a smart collection's query naming a renamed or
deleted key).

## Next step

Implementer: fix the review's defects, test-first, then run `cargo xtask check`.

1. A choice field must keep at least one choice: a change that leaves a `choice` field
   with none (removing every choice) is `invalid_request`, as defining one with none
   is. Test.
2. Request bodies refuse members they do not know, nested ones included: `Choice` in
   `FieldChange.rename_choices` and `ItemField` in `ItemFieldsChange.set` accept unknown
   members today. Give those positions request-only types with
   `deny_unknown_fields` (the response types stay as they are). Tests:
   `{"rename_choices":[{"id":1,"name":"A","bogus":1}]}` and
   `{"set":[{"key":"title","value":"t","bogus":1}]}` are `invalid_request`.
3. `FieldValue`'s OpenAPI schema is a `oneOf` whose integer and number branches both
   match an integer, so a validating client refuses every date and rating. Make it an
   `anyOf` (or an equivalent schema both an integer and a decimal satisfy exactly
   once); regenerate the document.
4. A number field stores a REAL: an integer beyond plus or minus 2^53 loses precision
   silently, and an integer written reads back as a decimal (`3` as `3.0`). Refuse a
   number field's integer value outside plus or minus 2^53 (`invalid_request`), and
   write in data-model.md's value table that a number is answered as a decimal. Tests.
5. `valid_key` also refuses control characters, which no design file says: keep the
   rule and add it to data-model.md and server.md's key rule.
6. `hoard-server/Cargo.toml` names `hoard-query` by path; add it to the workspace's
   `[workspace.dependencies]` and use `hoard-query.workspace = true`, as `hoard-api` is.
