# Slice: source-text

- Track: source-text, milestone M2
- Design areas: [data-model.md](../design/data-model.md#fields),
  [server.md](../design/server.md#fields), [core.md](../design/core.md),
  [decision 0077](../decisions/0077-an-items-source-is-any-text.md)
- Issues taken: none (no open issue names this code)
- Model: medium (Sonnet). The hardest decision left is where the rename reaches; every
  part follows a pattern already in the code (a rename migration, a built-in text field
  like `artist`, a migration test like `an_item_made_before_processing_existed_is_ready`).

## Goal

An item's source is any text: the server takes and stores it under the name `source`
in the API and the database, and the core, the developer client and both apps read it
by that name, showing an `http` or `https` source as a link and any other as text.

## Acceptance checks

- [ ] `PATCH /api/items/{id}/fields` with `{"set":[{"key":"source","value":"Scanned artwork"}]}`
      answers 204 and `GET /api/items/{id}` then has `"source": "Scanned artwork"`; the
      empty string, and a blank one, clear it; a non-string value is `invalid_request`
      (test in `crates/hoard-server/tests/fields.rs`).
- [ ] `git grep -n -i 'source_url\|sourceUrl'` finds nothing outside
      `migrations/0006-items.sql`, the new migration, its test and `docs/decisions/`.
- [ ] A database at version 15 holding an item with `source_url` set keeps that value as
      `source` after migrating (test in `crates/hoard-server/src/db/migrations.rs`).
- [ ] `crates/hoard-api/openapi.json` names `source` and not `source_url`, and matches
      `hoard-server openapi` (`cargo xtask openapi` regenerated it; CI's `openapi` check).
- [ ] The core's viewer gives `source` as `DetailsValue::Url` when it is an `http` or
      `https` address (case ignored, surrounding space ignored) and as
      `DetailsValue::Text` otherwise: a link without the space around it, text as stored (tests in
      `crates/hoard-core/src/viewer/tests.rs`).
- [ ] The core's sort kind for `source` is `SortKind::Text`, so both apps offer "A to Z"
      and "Z to A" for it (test in `crates/hoard-core/src/grid/`).
- [ ] `source:` in a search still matches a source's text (an existing or new test in
      `crates/hoard-server/tests/search.rs` passes against the renamed column).
- [ ] The Android unit tests' item JSON says `"source"`; CI's Android and Flatpak jobs
      pass on the track's head commit.
- [ ] The design files say what is built: data-model.md's and server.md's "until
      `source-text` is built" wording is gone, and core.md's viewer paragraph says how
      `source` is typed.

## Out of scope

- A source with its scheme left off ("example.org/red-panda") opening as a link, and
  `DetailsField::link`: `vm-item-editing`, which builds core.md's "Editing an item".
- A custom field of the URL type taking an address with its scheme left off:
  `vm-item-editing` (the core adds the scheme before sending); the server's rule for a
  URL field is unchanged.
- Any change to how either app draws a link or a text row: each already draws a
  `DetailsValue::Url` as a link and a `Text` as text.
- A length limit on a source: none, as for `artist`.

## Plan

1. **Migration.** Add `crates/hoard-server/migrations/0016-item-source.sql`:
   `ALTER TABLE items RENAME COLUMN source_url TO source;` and list it last in
   `MIGRATIONS` (`crates/hoard-server/src/db/migrations.rs`). Test beside
   `an_item_made_before_processing_existed_is_ready`: migrate to 15, insert an item with
   `source_url`, migrate the rest, read `source`.
2. **Server.** Rename the column everywhere it is read or written:
   `items/mod.rs` (the `Item` struct's field, its `SELECT`, its tests),
   `api/items.rs`, `search/validate.rs` (`Key::Text(Of::Item("source"))`),
   `fields.rs`. In `fields.rs`'s `built_in_value`, `source` joins `title`,
   `description` and `artist`: a string, blank clears, stored as given; drop the
   `is_absolute_url` arm for it (the function stays, for URL fields).
   `built_in_column("source")` is `"source"`. Update the unit test there: "nope" is now
   a good source; a non-string value is the refusal.
3. **API.** `hoard_api::Item::source_url` becomes `source`. Regenerate
   `crates/hoard-api/openapi.json` with `cargo xtask openapi`. Server integration tests
   in `crates/hoard-server/tests/fields.rs` read `got["source"]`; add the
   any-text case of the first acceptance check there.
4. **Core.** `crates/hoard-core/src/viewer/records.rs` `fields_of`: `item.source` gives
   `DetailsValue::Url` when, trimmed and lowercased, it starts with `http://` or
   `https://`, else `DetailsValue::Text`; the value is the stored text in both. Tests in
   `viewer/tests.rs` for an `https` source, an `HTTP://` one, and "Scanned artwork".
   `grid/records.rs`: `"source" => SortKind::Text`, with its test updated or added.
5. **Developer client.** `hoard-dev` prints `hoard_api::Item` by serde and sends
   `ItemFieldsChange` as given, so the rename reaches it through step 3; check its help
   text and any example names `source`, and that it builds (`cargo build -p hoard-dev`).
6. **Apps.** Android: the item JSON in `ViewerLogicTest.kt` and
   `ViewerViewModelTest.kt` says `"source":null`. GNOME: nothing names `source_url`;
   confirm with a grep. Neither is built locally; CI's jobs check them.
7. **Documents.** data-model.md "Editing": the source is set by any string; drop the
   "until `source-text`" clause. server.md's `PATCH /api/items/{id}/fields` row: same.
   core.md: line 132's "once `source-text` has made the source text" says the server
   takes it as it is; the viewer paragraph says `source` is `Url` when an `http` or
   `https` address and `Text` otherwise. server.md's migrations list, if it lists them,
   gains 0016.

Locally, run only: `cargo test -p hoard-server` for the touched tests by name or file
(`--test fields`, `--test search`, `db::migrations`, `fields::`), `cargo test -p
hoard-core viewer grid`, `cargo clippy -p` on the changed crates, `cargo fmt`, `cargo
xtask openapi`. One build at a time, each with a time limit. No workspace-wide run and
no app build.

## Decisions made here

- Sorting by Source offers text's words, "A to Z" and "Z to A" (owner, 2026-12-17):
  written into gnome-screens.md and android-screens.md, "Direction".

## State

Approved by the owner, 2026-12-17, with a medium (Sonnet) implementer.

Built by the implementer (commit 511acc9). finish-slice:
- 1, acceptance checks: re-run here, all pass (`--test fields` 18, `--test search` 28,
  `--lib db::migrations fields::` 38, core `--lib viewer` 9, core `--test grid
  the_orders_offered` 1); the grep finds only the migrations, their test, the roadmap
  line and this file. Android unit tests and both app builds: CI only.
- 2, CI: running on the pushed head.
- 3, scope: every changed file is in the plan.
- 4, documents: compared; core.md's viewer paragraph re-wrapped.
- 5, review (Opus, one pass): no blocking defects. Fixed here by the orchestrator, not
  reviewed again: the core's `Url` for a source is the address without the space around
  it (Android opened an untrimmed one with no effect); `change_item_fields`' doc comment
  names the source, openapi.json regenerated; the GNOME sort test's stand-in sorts
  `source` as text; the server unit test accepts "nope" as a source; two design lines
  re-wrapped. Plan's acceptance check on the viewer amended: a link is trimmed.

## Next step

Read the CI run on the head; then close out.
