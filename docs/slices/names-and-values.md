# Slice: names-and-values

- Track: backlog-server-organising, milestone M2
- Design areas: [data-model.md](../design/data-model.md) (Tags, Collections, Fields),
  [server.md](../design/server.md) (Grids' sorts, Fields, Tags' suggestions, Search),
  [search-and-viewing.md](../design/search-and-viewing.md) (Values, Errors),
  [dependencies.md](../design/dependencies.md) (Server)
- Issues taken: #69, #87, #92, #103
- Model: medium. The hardest decision left to the implementer is the migration that
  renormalizes stored names without failing on a collision; its rule is set below.

## Goal

Names, keys and values fold and compare one way: names are stored and compared in NFC
without invisible characters, word starts in tag suggestions follow what a name shows,
text sorts put an accented letter with its base letter, a blank text value is no value,
and reading search values has no silent edges left.

## Acceptance checks

Each is a named test passing under `cargo test -p hoard-server <name>` (or
`-p hoard-query`), a migration test, or a named line in a design file.

**Names (#69)**

- [ ] `names::fold` normalizes to NFC and removes the invisible characters U+200B,
      U+2060, U+FEFF, U+202A to U+202E and U+2066 to U+2069, before trimming and the
      case fold: `fold("Pok\u{e9}mon") == fold("Poke\u{301}mon")` and
      `fold("Cats\u{200b}") == fold("Cats")` (unit tests in `names.rs`). U+200C and
      U+200D are kept.
- [ ] `names::valid_name` stores a name in NFC with those characters removed (a name
      that is empty once they are gone is refused as empty), and `fields::valid_key`
      stores a key the same way: a tag made as `"Poke\u{301}mon"` is answered as
      `"Pok\u{e9}mon"`, and making `"Pok\u{e9}mon"` beside it is `name_taken` (socket
      test in `tests/tags.rs`; unit tests for a collection's name and a field's key).
- [ ] Migration `0013-names-normalized` rewrites every stored tag name and alias,
      collection name, field key and name and choice name to the stored form above and
      its folded column to the new fold, with `UPDATE OR IGNORE`, so that a row whose
      new form collides with another keeps its old text; a test opens a library at
      version 12 holding a decomposed tag name, a collection named with a zero-width
      space, and two tags that would collide, migrates it, and finds the first two
      rewritten and both colliding rows still there (`db::migrations` tests).

**Tag suggestions (#103)**

- [ ] A combining mark (Unicode general category M) counts as part of a word when
      suggestions look for word starts: `stanbul` does not match `İstanbul` as a later
      word, and `mon` does not match `Pokémon` (unit tests in `tags.rs`); the matched
      run of `ist` on `İstanbul` is the `İ` and `st`.

**Text order (#92)**

- [ ] `order::sort_key` compares letters by their base letter first: its key is the
      folded text decomposed with its combining marks removed (digit runs encoded as
      now), then a separator and the folded text as the tie-breaker; text that is all
      ASCII skips the decomposition. `Émile` sorts between `Eli` and `Fay`, and `Émile`
      after `Emile` (unit tests in `order.rs`; a socket test of a title sort in
      `tests/sorting.rs`).
- [ ] A text value that is blank once trimmed (`"   "`) is no value wherever one is
      written: `PATCH /api/items/{id}/fields` clears `title`, `description`, `artist` and
      a custom text field given one, and `probe` fills none from blank metadata (tests in
      `tests/fields.rs` and `probe.rs`). Migration `0013` also clears existing blank
      values (`items.title`, `description`, `artist`; `item_fields` text rows), tested
      with the names.

**Search values (#87)**

- [ ] A text key's value keeps its surrounding spaces: `title:" cat"` finds "the cat"
      and not "bobcat" (socket test in `tests/search.rs`). The value is folded by a
      `names::fold_value` that is `fold` without the trim; keys and names keep trimming.
- [ ] A `text:` word with no letter or digit is the mistake `not_a_value`, spanning the
      term (`text:---`, `text:*`, `-text:---`); `text:c++` still searches the prefix
      `c` (tests in `search/validate.rs` or `tests/search.rs`).
- [ ] An empty value for a key every item has a value for (`added:""`, `changed:""`,
      `pages:""`, `kind:""`) is the mistake `empty_not_allowed` (tests beside the
      existing `empty_not_allowed` tests).
- [ ] Tests over the socket for a search's extremes: `offset` at `u32::MAX` answers no
      items and the total; `until` at `i64::MIN` answers no items, and at `i64::MAX` the
      whole scope; a value holding a control character in a text key (`title:"a\u{1}b"`)
      and in a custom text field answers 200 with no match, not an error (or a mistake,
      if validation already refuses it: name which in the report).

**Documentation**

- [ ] data-model.md (Tags: "Names are not normalized otherwise" replaced; Fields, a
      blank value), server.md (Grids' text order; Tags' suggestions; Search, the text
      keys and `text:`; Migrations list if one exists), search-and-viewing.md (Values and
      Errors: the new mistakes and `title:" cat"`), dependencies.md (Server: a row for
      `icu_normalizer` and `icu_properties`, 2.4.0, "already in `Cargo.lock` through
      `url`'s `idna`", Unicode-3.0, owner's choice 2026-12-11) say what the code does.

## Out of scope

- A language-aware collation (icu_collator): the owner chose base-letter-first.
- Renaming collections whose names hold `/` from before 2026-12-09 (#87): the owner's
  choice, nothing; they can be renamed by hand.
- `utc_offset` on a regular collection's items (#87): already documented as read only
  for a smart one; no change.
- Users' names, compared ignoring ASCII case: unchanged.
- Measuring the new sort key's cost: `search-cost`.

## Plan

Work test-first. Run only aimed commands: `cargo test -p hoard-server <name or file>`,
`cargo test -p hoard-query`, `cargo clippy -p hoard-server`, `cargo fmt --all`; no
`cargo xtask check`, no workspace-wide build, lint or test (CI runs those), one cargo
command at a time. No test waits a fixed time (`docs/design/tooling.md`, "Tests and
time").

1. **Dependencies.** `icu_normalizer` and `icu_properties` at 2.4.0, the versions in
   `Cargo.lock` already, as direct dependencies of `hoard-server` with default
   features (compiled data). `Cargo.lock` must gain no new package: check with
   `git diff Cargo.lock` that only `hoard-server`'s dependency list changed.
2. **`names`** (`src/names.rs`): a private `clean(text) -> String` (NFC, then the
   invisible characters removed); `fold(name)` = `clean`, trim, uppercase, lowercase;
   `fold_value(value)` = the same without the trim; `valid_name` cleans before its
   checks. `fields::valid_key` cleans too. `hoard_fold` (db functions) stays `fold`.
3. **Migration `0013-names-normalized`.** SQL that calls two functions registered on
   the writer before migrating (`db::add_functions`): `hoard_fold`, and a new
   `hoard_clean(text)` that is `names::clean` (null for null). `UPDATE OR IGNORE`
   each table's text and folded columns; then the blank values cleared with a new
   `hoard_blank(text)` (1 when the text trims to empty), or in plain SQL if `trim`'s
   ASCII spaces are judged enough (they are not: use the function). Add it to
   `MIGRATIONS`. Follow server.md, "Adding to the schema".
4. **Suggestions** (`src/tags.rs`): word starts treat a character of general category
   M as part of the word (`icu_properties`), on the folded text and when finding the
   matched run.
5. **Sort key** (`src/items/order.rs`): as the acceptance check says.
6. **Blank values**: wherever a title, description, artist or custom text value is
   written (`fields::change_item`, the probe's metadata, ingest if it writes any), a
   value blank once trimmed is no value.
7. **Search values** (`src/search/validate.rs`, `values.rs`, `compile`): the needle by
   `fold_value`; the two mistakes; the tests.
8. **Design text**, as the documentation check lists.

## Decisions made here

Owner's choices, 2026-12-11, through the question tool:

- Names are stored and compared in NFC (#69), with `icu_normalizer` 2.4.0, already in
  `Cargo.lock`, over unicode-normalization 0.1.26.
- Invisible characters in names (zero-width spaces, bidi controls) are stripped
  silently, not refused (#69).
- Text sorts by base letter first, then the full fold (#92); the owner asked about
  cost: ASCII text costs what it does now, measured in `search-cost`.
- A blank text value is no value, and existing ones are cleared (#92).
- A search's text value keeps its surrounding spaces (#87).
- `text:` with no letter or digit is `not_a_value`; an empty value for a key every item
  has is `empty_not_allowed` (#87).
- Collections named with `/` before the rule: nothing (#87).

Orchestrator's calls:

- Keys are cleaned as names are, so a key and a name fold the same way.
- A migration collision keeps the old text (`UPDATE OR IGNORE`) rather than failing the
  server's start; no release has had such names.

## State

Approved by the owner, 2026-12-11.

Built 2026-12-11 (518528f..1c5030d). Finish-slice, 2026-12-11:

- Step 1, acceptance checks: shown by the implementer's named tests; the orchestrator
  reruns them after the review round. One check changed with the owner: the suggestion
  of `ist` for `İstanbul` is not met (a typed `İst` is), and accent-insensitive
  suggestions are issue #215 (owner's choice, 2026-12-11).
- Step 2, CI: pushed 1c5030d; the review round follows.
- Step 3, scope: every file is the plan's. The ICU crates take
  `default-features = false, features = ["compiled_data"]` rather than default features,
  so that `Cargo.lock` gains no package, as the plan required (dependencies.md says so);
  `migrate` registers the SQL functions itself; `hoard_fold_value` is new. Accepted.
- Step 5, review: done on the large model. The findings below are fixed in one round and
  not reviewed again ("Not verified"). Dropped: blank values cleared by the migration
  leave `changed_at` alone, as reading a file does not edit an item; a migration is not
  an edit either.

## Next step

The review round, for the implementer. Fix each, test-first where it is a test; then
run the touched tests, `cargo clippy -p hoard-server --all-targets` and `cargo fmt --all`:

1. **Migration 0013 writes what the validators would store.** Names (tag names and
   aliases, collection names, field names, choice names): `trim(clean(x))` by Rust's
   trim, through the SQL function (make `hoard_clean` trim, or add one that does); a row
   whose new form is empty keeps its old text. Field keys: the same, and a row whose new
   key would be empty, fail `hoard_query::is_valid_key`, or fold to a built-in key or a
   query keyword keeps its old key. Simplest: one SQL function per kind that answers the
   new stored form or NULL when the row is to be left, and `WHERE` it is not NULL.
2. **The migration test** covers, with real rows: a field key and name, a choice name,
   an alias, a name `"Cats \u{200b}"` (stored as `"Cats"`), a name that would become
   blank (left as it was), a key `"title\u{200b}"` and `"\u{200b}-x"` (both left), and
   a collision where both rows change. Then a tag left old by a collision still answers
   by ID and can be renamed (`tags::find` and `tags::change`).
3. **Design text and comments name `hoard_fold_value`** where a search's text keys
   compare: server.md, Search, "Folding" (about line 1102) and the list of
   `db::add_functions` (about line 1614); dependencies.md's rusqlite row; the doc comment
   of `add_functions` in `src/db/mod.rs` (rewrap it to the file's width).
4. **An empty value after a comparison stays `not_a_value`** (`added:>""`, `kind:>""`,
   `pages:>""`, `changed:>""`), as server.md says: in `src/search/validate.rs` about line
   524, the operator guard comes before the new `empty_not_allowed` arms. A test of each.
5. **`a_control_character_in_a_text_value_finds_nothing_and_is_no_error`**
   (`tests/search.rs` about line 1142): give an item the memo value `"ab"` so the custom
   field's half compares against a stored value; remove the dead `let _ = memo;`.
6. **A search value of only spaces** (`title:" "`, `title:"\u{3000}"`) now matches
   every title containing that space: pin it with a test and say it in
   search-and-viewing.md, Values.
7. **`sort_key` and NUL**: escape the byte 0x00 in both parts of the key (0x00 as
   0x01 0x01, 0x01 as 0x01 0x02), so that a NUL in text cannot order against the
   separator. A unit test with `"e\0x"` and `"é"`.
8. **`text:` word check** (`validate.rs` about line 461): a character of general
   category M counts with letters and digits (`names::is_mark`), as unicode61 counts it.
   A unit test.
9. In `src/tags.rs`'s test module, move the new test below the module's `use` lines.

Commit, update State, and report.
