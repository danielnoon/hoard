# Slice: server-organising

- Track: backlog-server-organising, milestone M2
- Design areas: [server.md](../design/server.md) (Grids, Items, Fields, Tags,
  Collections), [data-model.md](../design/data-model.md) (Collections, Fields),
  [auth.md](../design/auth.md) (Sensitive items)
- Issues taken: #50, #55, #74, #78, #83, #91, #178
- Model: medium. The hardest decision left to the implementer is rewriting saved sorts
  inside a field's key change in the same write; it follows existing patterns
  (`fields::change`, `collections::check_sort`) and needs no new design.

## Goal

The hardening the reviews of items, tags, collections and custom fields found is done
or recorded, a smart collection's saved sort survives its field key's rename, and
`hoard-api`'s doc comments say what the server does.

## Acceptance checks

Each is a named test passing under `cargo test -p hoard-server <name>` (or
`-p hoard-api`), or a named line in a design file.

**Saved sorts (#91)**

- [ ] Renaming a custom field's key (`PATCH /api/fields/{id}` with `key`) rewrites, in
      the same write, every smart collection's saved sort whose key folds to the old
      key, to the new key: `GET /api/collections/{id}` then shows the new key in `sort`,
      and its grid's `default_sort` and order are still by that field (test over the
      socket in `tests/collections.rs` or `tests/sorting.rs`).
- [ ] A smart collection's sort is stored in the library's spelling, the one a grid
      answers in `sort` (`order::Resolved::sort`): made with `sort: "MOOD:DESC"` for a
      field keyed `Mood`, `GET` answers `Mood:desc` (test).
- [ ] `fields::valid_key` refuses `random` and `trashed` (folded, so `Random` too) as
      the sort's own words: `POST /api/fields` with either is `invalid_request` (unit
      test in `fields.rs`); `data-model.md`'s and `server.md`'s lists of refused keys
      name them.

**Items (#50, #55)**

- [ ] `items::trash` reads the clock once: `trashed_at` and `changed_at` of a trashed
      item are equal (unit test).
- [ ] `items::create` with a version of `Kind::Unknown`, and with an attachment of
      `AttachmentRole::Unknown`, is `Error::Invalid` and writes no row of `items`,
      `pages`, `versions`, `attachments` or `blobs` (unit tests).
- [ ] `PATCH /api/items/{id}` with `{"sensitive": true}` by a device that does not see
      sensitive items answers 204, and the item is then `not_found` for that device
      (test over the socket in `tests/items.rs`).
- [ ] Over the socket: a grid range whose `offset` is past the end answers no items and
      the total; `?sort=` with an empty value is `invalid_request`; the Trash in
      `trashed:asc` answers the oldest trashed first. Each is a test in `tests/items.rs`
      or `tests/sorting.rs`, unless one exists already (name it in the report).

**Tags and collections (#74, #78)**

- [ ] The added-order snapshot of a collection's grid is tested: with a first range read
      in `added:desc`, an older item filed into the collection afterwards appears in a
      later range sent with that `until` (test in `tests/collections.rs`).

**Fields (#83)**

- [ ] `fields::change_item` reads only the fields its edit names, with their choices,
      and no other field's (a unit test with two fields shows the result unchanged;
      the code reads by the edit's folded keys, e.g. `key_folded IN (...)` through
      `json_each`, not `by_key` per key or `list`).

**Documentation (#178 and the recorded outcomes)**

- [ ] `hoard_api::SmartQuery`'s comment says the sort is checked when given (it parses,
      names a field, and is one a search offers); `ErrorCode::NameTaken`'s names every
      case of server.md's error table; `ErrorCode::NotSharing`'s says closed, or open
      with no address to report. `crates/hoard-api/openapi.json` is regenerated
      (`cargo xtask openapi`) and its diff is only those descriptions.
- [x] `server.md`, `data-model.md` and `auth.md` carry the outcomes listed under
      "Decisions made here" (written with the plan, 2026-12-11).

## Out of scope

- Keys keep being trimmed in item edits and sorts (`" Title "` edits `title`): the
  owner's choice, documented here, no code change (#83, #91).
- Stored queries that name a renamed tag, collection or field key keep being reported as
  mistakes: a new issue, "Smart collections: stored queries follow renames", filed by the
  orchestrator.
- Timing `GET /api/tags` and `GET /api/collections`' per-tile counts (#74, #78): joins
  `search-cost`'s measured run, at a scale the owner sets with that slice's plan.
- Zero-width and other unnormalized names (#78's last bullet, #69): `names-and-values`.
- A test-only role or capability grant (#74): not built; see Decisions.
- `migrations/0008-tags.sql`'s comment on `tag_names.folded` (#178): left as it is,
  since a merged migration is never edited (server.md, Migrations); the fold is described
  correctly in data-model.md and `names::fold`.
- Closing the sensitive side channels in code (#78, #83): accepted, see Decisions.

## Plan

Work test-first. Run only `cargo test -p hoard-server <name or file>`,
`cargo test -p hoard-api`, `cargo clippy -p hoard-server -p hoard-api`, `cargo fmt --all`
and `cargo xtask openapi`; no `cargo xtask check` and no workspace-wide build, lint or
test (CI runs those). No test waits a fixed time (`docs/design/tooling.md`, "Tests and
time"); tests use the socket helpers in `tests/support/mod.rs`, whose time-setting
helpers (`set_added_at`, `trash_item_at`) stand in for clocks.

1. **Saved sorts follow a key rename** (`src/fields.rs`, `src/collections.rs`).
   - `collections::check_sort` returns the resolved `Sort` (`order::Resolved::sort`);
     making and changing a smart collection store `resolved.to_string()` instead of the
     text given. Rows stored before keep their text; nothing rewrites them except a
     rename.
   - Add `collections::rename_sort_key(tx, old_folded: &str, new_key: &str)
     -> rusqlite::Result<()>`: for every smart collection with a non-null `sort` that
     parses as `Sort::Field` whose key folds (`names::fold`) to `old_folded`, write
     `Sort::Field { key: new_key, descending }` in the library's spelling. Rows whose
     sort does not parse are left alone.
   - `fields::change` calls it in the same transaction when the key changes (beside the
     `UPDATE fields SET key = ...` at about line 424), after the new key is checked.
   - Tests: over the socket, a smart collection sorted by a custom field, the key
     renamed, then `GET /api/collections/{id}` (`sort`) and its items' `default_sort`;
     a unit test that a sort naming another key, and one naming a built-in key, are
     untouched.
2. **Reserved sort words** (`src/fields.rs`): `valid_key` refuses a key folding to
   `random` or `trashed`, with a message saying it is a sort word. Unit test; doc lines
   in data-model.md ("A custom field's key may not be ...") and server.md's
   `POST /api/fields` row.
3. **Items** (`src/items/mod.rs`): `trash` reads `now()` once and passes it to `change`
   for both columns (give `change` the time as a parameter, or a variant that takes it).
   Unit tests for `trash`'s equal times and `create`'s `Unknown` kind and role. Socket
   test for marking sensitive without seeing it. Socket tests for the three grid edges.
4. **Collections' added-order snapshot** (`tests/collections.rs`): the test above,
   following the tag grid's snapshot test in `tests/tags.rs`.
5. **Fields read by key** (`src/fields.rs`): `change_item` loads the fields its `set`
   and `clear` name in one query, by `key_folded` (a JSON array bound through
   `json_each`, as search binds tag IDs), and only their choices; `by_key` stays for its
   other callers. The existing `change_item` tests must pass unchanged.
6. **Doc comments** (`crates/hoard-api/src/lib.rs`): `SmartQuery`, `ErrorCode::NameTaken`,
   `ErrorCode::NotSharing`, each saying what server.md's error table and Collections
   section say. Then `cargo xtask openapi`.
7. **Design text.** The decisions below are already written into server.md,
   data-model.md and auth.md by the plan's commit. Add step 2's reserved words, and
   bring any other line the code makes untrue to what it now does.

## Decisions made here

Owner's choices, 2026-12-11, through the question tool:

- **A saved sort follows a key rename** (#91): renaming a field's key rewrites the saved
  sorts that name it, and a saved sort is stored in the library's spelling. A deleted
  field's sort still falls back to `added:desc`. Into server.md, Collections ("A smart
  collection's query", and the `PATCH /api/fields/{id}` row) and data-model.md,
  Collections.
- **Keys keep being trimmed** (#83, #91): an item edit's key and a sort's key are matched
  by `names::fold`, which trims, so surrounding whitespace is ignored; a space after a
  sort's direction is still refused. Into server.md, Fields (`PATCH /api/items/{id}/fields`
  row) and Grids (the `sort` row).
- **Sensitive is a viewing preference, not a security boundary** (#78, #83): it hides
  what someone may not want to see. Small side channels that only say some hidden item
  exists are accepted: the gaps a hidden item leaves between visible neighbours'
  positions in a collection's own order (`sort_value` numbers only; the grid shows no
  gap), a move to the end that writes only when a hidden item sits after the last
  visible one, and `PATCH /api/fields/{id}` answering `in_use` for values on hidden or
  trashed items (an admin's operation). Into auth.md, Sensitive items, as one paragraph
  naming the three.
- **Measuring the tag and collection lists' counts** (#74, #78) goes with `search-cost`,
  at a smaller library than 1M items, extrapolated (the owner doubts a library reaches
  1M); that slice's plan sets the size.

Orchestrator's calls under the design as it stands, shown to the owner with the plan:

- **A wall clock stepping back** (#55): no guard. Server.md's snapshot list of accepted
  shifts gains "an item added while the wall clock stood behind an earlier add".
- **Query plans and statistics** (#55): nothing runs `ANALYZE` or `PRAGMA optimize`;
  server.md's Indexes paragraph says the plan tests assume no `sqlite_stat1`, and a slice
  that adds either checks the plans again on a filled library.
- **A page with no version** (#50): `items::find` keeps its inner join; server.md, Items,
  says it relies on data-model.md's rule that every page has a default version, which
  M3's version operations must keep.
- **Capability splits no role has** (#74): every role with `edit_items` also has
  `create_tags_and_collections` and `triage`, so the 403 for a new tag name and the
  `not_found` for a trashed item cannot be reached over HTTP; the unit test stays, and a
  test-only role is not built. A role that splits them (custom roles are not planned)
  brings its HTTP test.
- **#55's other bullets** need nothing: `PATCH /api/items/{id}` already reads one row
  (`items::state`), and the 1M-item grid timing is recorded in server.md, "Measured at 1M
  items".

## State

Approved by the owner, 2026-12-11.

Built (772c77e, 07b0666, 3773ef9). Finish-slice, 2026-12-11:

- Step 1, acceptance checks: shown by the orchestrator's runs of the named tests
  (`--lib` 5 passed; `--test collections` 3, `--test sorting` 2, `--test items` 1, each
  filtered to the slice's tests). The offset-past-end and empty `sort=` checks were
  already covered (`tests/items.rs` `offset=50`; `tests/sorting.rs`
  `a_sort_a_place_does_not_offer_or_that_does_not_parse_is_refused`). The OpenAPI diff
  is the `SmartQuery` descriptions only (`NameTaken` and `NotSharing` carry no
  description there). The "untouched" cases of a rename are shown over the socket, not
  in a unit test. `trashing_reads_the_clock_once` cannot force a millisecond tick; the
  code passes one time to both columns.
- Step 2, CI: pushed with `origin/main` merged in (33628ad); run in progress.
- Step 3, scope: every changed file is the plan's.
- Step 4, documentation: server.md, data-model.md, auth.md match (written with the plan
  and by the implementer for the reserved words).
- Step 5, review: done on the large model, 2026-12-11. Every finding below is fixed in
  one round and is not reviewed again ("Not verified").

## Next step

The review round, for the implementer. Fix each, test-first where it is a test, then
run the touched tests, `cargo clippy -p hoard-server -p hoard-api --all-targets`,
`cargo fmt --all` and `cargo xtask openapi`:

1. `crates/hoard-api/src/lib.rs` about line 738, `Collection::sort`: say "A smart
   collection's sort, in the library's spelling; null for the default and for a regular
   collection" (or what it now is). Regenerate the OpenAPI document.
2. `crates/hoard-server/src/api/codes.rs` about lines 95 and 123: the route
   descriptions say `not_sharing` "when the network listener is closed"; make them
   "closed, or open with no address to report". Regenerate.
3. server.md, Grids, the snapshot's list of accepted shifts: add "an item filed into a
   collection after the first read, in any sort but `collection` (its added date is
   old)".
4. `tests/collections.rs`, `renaming_a_field_key_rewrites_the_saved_sorts_that_name_it`:
   the smart collection matches one item, so no order is shown. Give it two or three
   items with different values of the field, added in an order unlike the field's, and
   assert the titles' order after the rename.
5. `tests/collections.rs`,
   `an_older_item_filed_after_a_first_range_is_inside_its_added_order_snapshot`: as
   written it passes with `until` ignored. Also file an item added after `until` (at 40)
   after the first read; assert it is absent from the `until=30` range and total, and
   present after a reload.
6. `items::trash`'s clock: add `trash_at(tx, id, actor, at)` that `trash` wraps with one
   `now()`, and replace `trashing_reads_the_clock_once` with a test of `trash_at` at a
   fixed time showing `trashed_at == changed_at == at`.
7. Unit tests of `collections::rename_sort_key`: a stored sort that does not parse is
   left alone; a non-canonical row written directly (`" mood :DESC"`) is rewritten to
   `Feeling:desc`; a case-only rename (`Mood` to `MOOD`); a built-in key's and another
   field's sort untouched.
8. A test that `PATCH /api/collections/{id}` with `sort: null` clears the stored sort
   (the `Some(None)` branch).
9. A test that a field `PATCH` carrying `key` that is refused (e.g. `name_taken` on its
   `name`) leaves saved sorts unchanged.
10. A test that `change_item` refuses an unknown key while another field exists (the
    path through `by_keys`).
11. data-model.md, where the refused keys are listed: a field made with `random` or
    `trashed` before this rule keeps its key, and cannot be sorted by.

Commit, update this file's State, and report.
