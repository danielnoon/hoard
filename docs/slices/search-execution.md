# Slice: search-execution

- Track: organising, milestone M2
- Design areas: [search-and-viewing.md](../design/search-and-viewing.md#the-line-with-validation)
  (Values), [server.md](../design/server.md#grids) (Grids, Collections, Errors),
  [data-model.md](../design/data-model.md#collections), [interaction.md](../design/interaction.md#what-this-asks-of-other-slices)
  (its `search-execution` row)
- Model: large (Opus). The hardest decision left to the implementer is compiling an
  untrusted query to SQL: every value bound as a parameter, never spliced in; no
  condition evaluating to NULL, so that a negation includes items with no value; and the
  sensitive filter and the scope applied to the range, the total and the snapshot alike.

## Goal

A query runs on the server within a scope, `GET /api/search`, answering its results by
position, or every mistake in it with its span and typed reason; and a smart
collection's items and count are its query's matches.

## Acceptance checks

- [ ] `GET /api/search?q=…` answers a `GridRange` of the untrashed items the caller sees
      that match, newest added first, by `offset`, `limit` and `until`, with `total`;
      an empty `q` matches every item in the scope. Shown by an integration test.
- [ ] Each key of [Values](../design/search-and-viewing.md#values) matches as written
      there, one integration test per kind of key at least: text contains ignoring case
      (Unicode, `title:ÉCOLE` finds "école"); `text:` word prefixes ignoring accents;
      date prefixes and the five operators, in a given `utc_offset`; sizes and durations
      with units; ranges with open ends; lists; `key:""` and `-key:""`; `in:` paths;
      `is:` inbox, sensitive, untagged; tags with descendants; custom fields of every
      type; `added_by`.
- [ ] A negated term includes items with no value: `-rating:>3` finds unrated items.
      Shown by a test.
- [ ] A query with mistakes answers 400 `invalid_query` with `mistakes`, each with its
      byte span, reason and `unfinished`, in order of position, syntax errors included;
      one test per reason.
- [ ] The scope: `tag:{id}` and `collection:{id}` (a regular collection) match that tag
      or collection and everything beneath it, `inbox` the Inbox, `all` (the default)
      everything; a scope that is no tag or collection is `not_found`, a smart
      collection `invalid_request`. Shown by tests.
- [ ] A value from the query never reaches the SQL text: a test runs queries holding
      `'`, `"`, `;`, `--`, `%`, `_` and `*` as text values, tag names and `text:` words,
      and each finds exactly the items holding them literally.
- [ ] `GET /api/collections/{id}/items` for a smart collection answers its query's
      matches (`added_newest` default, `added_oldest`), or `invalid_query` when the
      stored query has mistakes now; its `item_count` in `GET /api/collections` and
      `GET /api/collections/{id}` is its match count as the caller sees it, null while
      its query has mistakes. Shown by tests.
- [ ] Making or changing a smart collection with a query that has mistakes is
      `invalid_query`; naming or renaming a collection with `/` is `invalid_request`.
      Shown by tests.
- [ ] `text:` stays right through edits: a test changes a title, a description, an
      artist and a custom text value, deletes a field and an item, and searches after
      each.
- [ ] `openapi.json` is regenerated and `cargo xtask check` passes.

## Out of scope

- Every sort but `added_newest` and `added_oldest` in a search or smart collection, and
  a smart collection's saved sort: the `sorting` slice. The stored `sort` stays
  unchecked text.
- Searching inside a smart collection (a smart collection as a scope), and `in:` naming
  a smart collection: a new issue.
- A key for the Trash, and searching in the Trash: as the design says, none yet.
- The strings catalog's copy for each mistake: the slice whose app first shows one
  (`vm-library`).
- Suggestions, chips and the core's query editing: `core-query-editing`.
- Time measured at 1M items for a search, and indexes for searches: a new issue,
  measured when an app shows it slow.
- Saving a search as a collection: M3.

## Plan

Follow the patterns of `items::grid` (a range, its total and its snapshot read in one
transaction, the sensitive filter applied to all three) and of `api/items.rs`'s grid
handlers (`Query` extraction, `#[utoipa::path]` with its security, `GridRange` out).

1. **Types, `hoard-api`.**
   - `ErrorCode::InvalidQuery` (`invalid_query`, 400), its status in
     `ApiFailure::status`.
   - `ApiError` gains `mistakes: Vec<QueryMistake>`, left out of the JSON when empty
     (`skip_serializing_if`, `default`), so every other error is unchanged.
   - `QueryMistake { start: u32, end: u32, reason: MistakeReason, unfinished: bool }`:
     a byte span of `q` (or of the stored query, for a smart collection).
   - `MistakeReason` (snake case, with `#[serde(other)] Unknown` as `Order` has): the
     seven syntax kinds of `hoard_query::SyntaxErrorKind`, and `unknown_key`,
     `no_such_tag`, `no_such_collection`, `smart_collection` (`in:` naming one),
     `no_such_user`, `no_such_choice`, `not_a_value` (the value does not read for the
     key's type, its vocabulary included: `is:`, `kind:`, yes/no), `operator_not_allowed`
     (a comparison or a range on a key without an order, or with a range or list),
     `list_not_allowed` (`text:`), `empty_not_allowed` (`text:""`, `is:""`, `in:""`).
     A syntax error's span and `unfinished` are the parser's; every other mistake is
     wrong, never unfinished, and spans the whole field term (key to value), or the
     tag's word.
   - `SearchScope` for the query string: `all`, `inbox`, `tag:{id}`,
     `collection:{id}` (a string form, parsed by hand; anything else is
     `invalid_request`).
2. **Migration `0011-search.sql`.** An FTS5 table `item_text(title, description,
   artist, fields)`, `tokenize = 'unicode61 remove_diacritics 2'`, its rowid the item's
   rowid; filled from existing items; triggers keeping it right after an insert, an
   update of title, description or artist, and a delete on `items`, and after an
   insert, update or delete on `item_fields` (rebuilding that item's `fields` column
   from its text-type values, space-joined). FTS5 is compiled into rusqlite's bundled
   SQLite; check it is, and stop with a question if not. If a schema check requires
   `STRICT` of every table, exempt virtual tables there, not this one by hand.
3. **A fold function in SQL.** Enable rusqlite's `functions` feature (no new crate;
   record it in `docs/design/dependencies.md`), and register a deterministic scalar
   function `hoard_fold(text)` = `names::fold` on every connection the database opens.
   Text contains is `instr(hoard_fold(column), ?n) > 0`, the needle folded in Rust.
4. **`search` module, `crates/hoard-server/src/search/`.**
   - `values.rs`: pure readers, each with unit tests: date prefixes to a span `[start,
     end)` in ms for a UTC offset in minutes (civil-to-days by hand; no time crate);
     sizes and durations to a span by the precision written (`10MB` is from 10,000,000
     to 11,000,000 bytes, `1.5GB` from 1.5 to 1.6 GB, `5m` from 300 to 360 seconds,
     `1:30` from 90 to 91), as a date prefix names a span; ranges `a..b` with open ends;
     lists `a,b`. A quoted value is never a range or list.
   - `validate.rs`: `pub fn validate(connection, parsed: &hoard_query::Parsed) ->
     Result<Checked, Vec<QueryMistake>>` resolves every term against the library (tags
     with `tags::resolve`, collections by path, users by name ignoring ASCII case,
     fields with `fields::list` once, choices by folded name) and reads every value;
     all mistakes, in order of position, syntax errors first merged by position.
   - `compile.rs`: `Checked` to a SQL condition over `items` and a parameter list
     (`Vec<rusqlite::types::Value>`), every value bound. Each condition is 0 or 1, never
     NULL (`coalesce`, `IS`, `EXISTS`), so `NOT` includes items with no value. Tags use
     `tags::carries_sql`, `in:` `collections::holds_sql`, custom fields an `EXISTS` on
     `item_fields`; `kind`, `type`, `width`, `height`, `duration` and `size` read the
     default version of the item's first page (and its blob's size); `pages` counts
     pages; `text:` is `rowid IN (SELECT rowid FROM item_text WHERE item_text MATCH ?)`
     with each word quoted for FTS5 and given `*`. An empty quoted tag is dropped as
     decision 0025 says.
   - `mod.rs`: `pub struct SearchRequest { query: String, scope: Scope, utc_offset:
     i32, order: Order, offset: u32, limit: u32, until: Option<i64> }` and `pub fn
     search(connection, request, actor) -> Result<GridRange, Error>` with `Error::
     Mistakes(Vec<QueryMistake>)`; `pub fn count(connection, query, actor) ->
     Result<Option<u64>, rusqlite::Error>` for a smart collection's tile (`None` while
     its query has mistakes; read in UTC). Untrashed only; orders `added_newest`
     (default) and `added_oldest`; the snapshot the newest `added_at` among the
     matches; the statements prepared with `prepare`, not cached, as their text varies.
     A `q` over 4096 bytes is `invalid_request`; `utc_offset` is minutes, −1080 to
     1080, default 0.
5. **Endpoint.** `GET /api/search` (`view`) in `api/search.rs`: `q`, `scope`,
   `utc_offset`, `order`, `offset`, `limit`, `until`; answers `GridRange`, or 400
   `invalid_query` with `mistakes`. Registered in the OpenAPI document.
6. **Smart collections.** `GET /api/collections/{id}/items` runs a smart collection's
   stored query through `search` with the scope `all` and the request's `utc_offset`
   (add it to that endpoint's query). `item_count` of a smart collection comes from
   `search::count`. Creating or changing a smart collection's `query` validates it and
   answers `invalid_query` with its mistakes. A collection name holding `/` is refused
   on create and rename.
7. **Tests**, in `crates/hoard-server/tests/search.rs` (and `collections.rs` for step
   6), one for each acceptance check; `values.rs` unit tests; a test that a caller who
   does not see sensitive items gets no sensitive item, total or snapshot from a
   search, `is:sensitive` included.
8. **Docs.** `server.md`: a Search section (the endpoint, scopes, mistakes,
   `invalid_query` in the errors table, the FTS table and its triggers, the fold
   function), and Collections updated for smart collections, `/` and counts;
   `docs/design/dependencies.md` for the rusqlite feature; regenerate `openapi.json`.

## Decisions made here

The owner's, 2026-12-09, written into
[search-and-viewing.md](../design/search-and-viewing.md#values) and
[data-model.md](../design/data-model.md#collections):

- Dates are ISO prefixes in the client's time zone, UTC when none is sent; `a..b`
  ranges with open ends and `a,b` lists; sizes in powers of 1000 and durations with
  units; `key:""` is "has no value".
- The snapshot is the newest added date; `text:` matches word prefixes ignoring case
  and accents; text keys match a value that contains the text, ignoring case.
- An unknown tag is a mistake; validation runs on the server.
- `in:` is a path with `/`, which collection names may not contain.
- The sort form is `<key>:asc|desc`, `random:<seed>`, `collection`, built by `sorting`,
  split off as the track's fifth slice ([ROADMAP](../ROADMAP.md)).

The orchestrator's, approved by the owner with this plan:

- Sizes and durations name a span by the precision written, as dates do.
- Yes/no fields read `yes` and `no`; `added_by` and `changed_by` read a user's name.
- An item's `size`, like its kind, media type, width, height and duration, is its first
  page's default version's.
- A query's mistakes are a 400 `invalid_query` whose error body carries them.
- `text:` searches the artist as well as title, description and custom text fields.

## State

Approved by the owner, 2026-12-09, with the orchestrator's choices above as written.

- Step 1 done: `hoard-api` has `ErrorCode::InvalidQuery`, `ApiError::mistakes`,
  `QueryMistake`, `MistakeReason`, `SearchScope`, `SearchQuery` and
  `CollectionItemsQuery` (the smart collection's `utc_offset`);
  `ApiFailure::invalid_query`.
- Step 2 done: migration `0011-search` (`item_text` and its triggers), rusqlite's
  `functions` feature, `db::add_functions` registering `hoard_fold` on every connection
  (and on the tests' `new_database`).
- Steps 4 and 5 done: `search::{values, validate, compile}`, `search::search`,
  `search::count`, `GET /api/search` in `api/search.rs`; `items::grid::grid_items` split
  out for both grids. `tests/search.rs` passes; `TestServer::sql` and `sql_integer` were
  added to the test support for what no endpoint sets.

- Step 6 done: a smart collection's items come from `search::search` (scope `all`, the
  request's `utc_offset`), its `item_count` from `search::count`; its query is checked
  on create and change (`collections::Error::Mistakes`, `invalid_query`); a name with
  `/` is refused. Existing collection tests that stored the query `cats` (no such tag)
  now store `title:cats`, and expect a smart collection's count where they expected
  null. `openapi.json` regenerated.

- Step 8 done: `server.md` (Search, Collections, errors, where code goes, database
  access), `search-and-viewing.md` (keys, Values, browsing), `data-model.md`
  (collections), `interaction.md` (the `search-execution` row), `dependencies.md` (the
  `functions` feature). `collections.rs`'s unit tests store `title:cats` and
  `title:dogs` where they stored `cats` and `dogs`.

- `cargo xtask check` passed on 2026-12-09 after step 8. Every acceptance check is shown
  by a test in `tests/search.rs` or `tests/collections.rs`.

Checking (orchestrator, finish-slice), 2026-12-09:

- Steps 1 and 2: the orchestrator's own `cargo xtask check` passed (732 tests, none
  failed; `tests/search.rs` 22, `tests/collections.rs` 24); each acceptance check maps to
  a named test in the implementer's report, and every one passed in that run.
- Step 3: every changed file is accounted for by the plan.
- Step 4: the design files read against the code; they match.
- Step 5: reviewed on the extra-large model. Two defects, back to the implementer:
  1. A query of about 250 or more tag or `in:` terms (`a a a …`, 499 bytes; `in:Reg` ×
     250; `(a or -a)` × 400) answers 500: SQLite refuses the statement, "VIEWs and/or
     subqueries nested too deep", since each term is a recursive-CTE subquery
     (`compile.rs` 42-45). Making a smart collection with such a query answers 500 too.
     `server.md` "Search" implies the balanced tree protects against this; it does not.
  2. A `text:` word holding a NUL (`q=text:a%00b`) answers 500: FTS5 reads the bound
     MATCH text cut at the NUL, an unterminated string (`validate.rs` 451-455). Also on
     making a smart collection.
- For "Not verified": nothing in a GUI; time at 1M items; FTS rowids after a `VACUUM`
  (nothing runs one).

## Next step

The implementer fixes the two defects under State, step 5, each test-first:

1. No query within the 4096-byte limit answers 500. Prefer compiling a tag or `in:` term
   without a subquery per term (for instance, resolve a tag's or collection's subtree to
   its IDs during validation and bind them in one `IN` list per term, or gather the
   terms' trees into one CTE for the statement), and prove it with tests of the worst
   4096-byte queries of tags, `in:`, and `(a or -a)` groups, through `GET /api/search`
   and through making a smart collection. If no such compilation holds, cap the number
   of terms instead, answering `invalid_request` with the cap in `server.md`, and say so
   in the report. Correct `server.md` "Search" on what the balanced tree protects.
2. A `text:` word holding a control character (NUL included) is the mistake
   `not_a_value`, never a 500; a test through `GET /api/search` and one making a smart
   collection. Then run `cargo xtask check` and report.
