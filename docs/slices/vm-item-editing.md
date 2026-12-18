# Slice: vm-item-editing

- Track: gnome-editing, milestone M2
- Design areas: [core.md, "Editing an item"](../design/core.md#editing-an-item) and the
  viewer under "Bindings"; [interaction.md, "Editing in the details"](../design/interaction.md#editing-in-the-details);
  [data-model.md, "Fields"](../design/data-model.md#fields) for the server's value rules;
  decisions [0066](../decisions/0066-gnome-details-are-edited-in-m2.md),
  [0076](../decisions/0076-the-gnome-details-pane-while-it-is-edited.md),
  [0077](../decisions/0077-an-items-source-is-any-text.md)
- Issues taken: #193 (narrowly: a failed re-read stays owed)
- Model: large. The hardest decision left to the implementer is the edit engine's
  concurrency: an edit taken at its first poll and then owned by the core, per-item
  ordering, pending edits holding their part against every read, and reads begun
  before an answer being dropped, all under the viewer's one lock and step counter.

## Goal

The core's `ItemViewer` edits the item it shows (add and remove a tag, set and clear a
field, by item id, with typed failures), its details list every field with what an
editor needs, the shell says who may edit and make tags, and a grid under an open
viewer meets this device's own edit in place, as core.md "Editing an item" gives it.

## Acceptance checks

Each test named here is in `crates/hoard-core/tests/viewer.rs` (against a real server)
unless it says otherwise, and passes in the pull request's CI run.

- [ ] `add_tag`, `remove_tag`, `set_field` and `clear_field` exist on `ItemViewer` with
      the signatures of core.md; `EditError`, `ValueProblem` and `FieldKind` are
      exported records as given there; `TagToAdd` is the upload list's type, reused.
- [ ] Test: a tag added by name that does not exist is made, and shows in `details.tags`
      after the read that follows the answer, not before; one added by `Existing { id }`
      shows likewise; `remove_tag` removes it from `details` at once, before the answer.
- [ ] Test: `set_field` for `title`, `description`, `rating`, `artist`, `source`, `date`
      and a custom field of each type (text, url, number, date, yes/no, choice) changes
      `details` at once and is on the server after; `clear_field` likewise; a text or
      web address that is blank after trimming clears the field.
- [ ] Unit tests (in `viewer/`) of the core's check, one per `ValueProblem`: blank tag
      name `Empty`; 129-character tag name and 2049-character web address `TooLong`;
      control character `ControlCharacter`; `not a url` as `Url`
      `NotAWebAddress`; `NaN` `NotANumber`; rating 0 and 6 `OutOfRange`; a choice the
      field lacks, a value of the wrong kind and the key `added` `WrongType`. And the
      scheme rule: `example.com/a` sets `https://example.com/a`; `example` and `a b.com`
      are `NotAWebAddress`. Nothing is sent for a value the check refuses (the test
      counts requests on a scripted server).
- [ ] Test: two `set_field`s of one item are sent in the order taken, one request each
      (a scripted server records the bodies); an edit to a second item is not held
      behind a slow first one.
- [ ] Test: dropping the command's future after its first poll does not stop the edit:
      the server has the value afterwards.
- [ ] Test: while an edit is not answered, a read of the item (another device's change
      to another field, which the viewer reads) leaves the pending part as the edit set
      it and takes the rest from the read.
- [ ] Test: an edit the server refuses (a 403 for a viewer-role device: `NotAllowed`; a
      404 for a deleted item: `Gone`; a choice deleted after the fields were read:
      `Refused`) puts back what the last read gave for the part and answers the error;
      the custom fields are read again after `Refused`.
- [ ] Test: a step to another item while an edit is out does not cancel it: its command
      answers, the server has the value, and the new item's details are untouched.
- [ ] Test: with `NoLibrary` when the core has no active library.
- [ ] Test: `Details::fields` lists every field: `rating`, `artist`, `source`, `date`,
      the custom fields in `GET /api/fields`' order, then `added`, `changed`; `value`
      `None` where the item has none; `editable` true for the first four and for read
      custom fields, false for `added`, `changed` and a custom value typed from JSON;
      `choices` for a choice field; `link` for `source` = `https://x.org`, for
      `source` = `x.org/a` (as `https://x.org/a`) and for a url field, and none for
      `source` = `Scanned artwork`; `source`'s kind is `Text`.
- [ ] Test: the custom fields are read again at a `fields_changed`.
- [ ] Test (shell, in `crates/hoard-core/tests/shell.rs` or where the abilities are
      tested now): `abilities.edit` and `abilities.make_tags` are true for an editor,
      false for a viewer, and follow a `me_changed` role change.
- [ ] Test (grid): with a viewer open and every named item loaded, this device's own
      `set_field` refreshes the loaded pages in place (the tile's title changes) and
      does not set `may_have_changed`; this device's `tags_changed` from a tag made by
      typing leaves `may_have_changed` false; an own edit that moves an item out of the
      place (a tag removed in that tag's grid) sets it.
- [ ] Test (#193): a re-read that fails (server stopped) keeps the old details, and the
      item is read again at `retry()` once the server is back.
- [ ] GNOME details (`crates/hoard-gnome/src/viewer/details.rs`, `details_pane.rs`)
      and Android details (`ui/viewer/Details.kt`) show only fields whose `value` is
      `Some`, in the new order, and open a field by its `link` only; their unit tests
      (`details.rs` tests, `DetailsTest.kt`) cover a source that is plain text with no
      link and one with its scheme left off that opens with `https://`.
- [ ] `hoard-dev details <item>` and `hoard-dev edit <item> add-tag|remove-tag|set|clear`
      exist as core.md "In the developer client" gives them, with a test in
      `crates/hoard-dev/src/main.rs`'s tests against the scripted server for one edit
      and one refused check.
- [ ] core.md: "Editing an item" no longer says "not built yet"; what was built is
      described under "Bindings" beside the viewer (the commands, the listing, the
      rules by reference), the viewer's paragraph's `fields` sentence is the new one,
      and the `ShellState::abilities` sentence names `edit` and `make_tags`.

## Out of scope

- Any editing UI in either app: `gnome-details-tags`, `gnome-details-text`,
  `gnome-details-picks`; Android's in M4.
- Retrying a failed edit, or keeping edits across a restart (rule 10: nothing is kept).
- Issue #168 (the thumbnail after a re-read) and #241 (smart collections in details):
  not needed by editing.
- The original file in the viewer's item and details: `vm-formats`, running now in its
  own track. Whichever merges second takes `main` in and merges `viewer/records.rs`.

## Plan

Follow the shape of `ShellModel::make_collection` (`shell/mod.rs`) for the async,
typed-error command, and of the viewer's own `update`/`settle`/`run` for state changes.

1. **Records** (`viewer/records.rs`): `DetailsField` gains `kind: FieldKind`,
   `value: Option<DetailsValue>`, `editable`, `choices: Vec<String>`, `link:
   Option<String>`; add `FieldKind`. `EditError` (`uniffi::Error`, with `Display`) and
   `ValueProblem` (`uniffi::Enum`) as in core.md, in a new `viewer/edit.rs`.
   `fields_of` becomes the listing core.md gives: every built-in field, the custom
   fields as `GET /api/fields` orders them, then `added` and `changed`; values typed as
   now except `source`, now always `Text`; `link` by the scheme rule below. Make it
   `pub fn details_fields(item: &Item, fields: &[Field]) -> Vec<DetailsField>` for the
   developer client.
2. **The check** (`viewer/edit.rs`): `pub fn check_tag_name(&str) -> Result<String,
   ValueProblem>` (reuse the upload list's or the shell's name check if one fits the
   server's tag rules; trim; 128 chars), `pub fn link_of(text: &str) -> Option<String>`
   (the scheme rule of core.md), and `pub fn change_for(key, value: Option<DetailsValue>,
   fields: &[Field]) -> Result<ItemFieldsChange, ValueProblem>` building the one-change
   body for `PATCH /api/items/{id}/fields` (trim text and url; blank clears; url with
   the scheme added or absolute by data-model.md's rule, 2048 max; number finite;
   rating 1 to 5; choice among the field's; key editable). `title` and `description`
   are keys of the same endpoint (server.md, the API table's `PATCH
   /api/items/{id}/fields` row), so every field edit is one `change_item_fields` call
   with one `set` or one `clear`; a tag edit is one `change_item_tags` call.
3. **The engine** (`viewer/mod.rs`, `viewer/edit.rs`). In `Data`: `pending:
   HashMap<ItemId, ItemEdits>` where `ItemEdits` holds a FIFO of edits not yet answered
   and, per part (`Part::Title | Description | Field(key) | Tag(id)`), the value the
   edit put there. Each command, synchronously in the first poll (do the taking before
   the first `.await`, so it happens when the future is first polled): check
   (`NotValid`), find the active library's client (`NoLibrary`, as `make_collection`),
   append the edit to the item's queue and, when the state shows that item, apply it to
   `details` at once (rule 4; a tag added is not applied). Then spawn the sending as a
   core task (`core.spawn_detached`) that owns the edit and answers through a
   `oneshot`; the command awaits the oneshot, so dropping the future does not stop the
   edit (rule 2). One sender per item drains the queue in order (rule 5), sending each
   edit as its own request, and edits of different items run apart. On an answer:
   remove the edit from pending; on failure put back the part from the last read's
   details (keep the last read's `Details` in `Data` for this) and map the error
   (`ClientError::Refused` 403 → `NotAllowed`, 404 → `Gone`, 400 → `Refused`; transport,
   timeout, 5xx → `NoAnswer`; else `Failed`); after `Refused` drop `data.fields`; then,
   if the state shows that item, set `reread` (rule 6). A read's answer is dropped when
   an edit of its item was answered after the read began (count answers per item, or
   bump `reads`); when taken, each pending part is laid back over the read's details
   (rule 7). `ViewerItem::title` follows `details.title` (falling back to the file name
   as now).
4. **#193**: in `run`, a failed read when `read == Done` sets an `owed` flag; the next
   event in `follow_events` and `retry()` set `reread` when it is owed.
5. **Abilities** (`shell/records.rs` and where they are computed): `edit` from
   `edit_items`, `make_tags` from `create_tags_and_collections`, following `me_changed`
   as `add` and `make_collection` do. Update the GNOME and Android code that builds an
   `Abilities` literal (e.g. `sidebar.rs` tests) so they compile.
6. **Grid** (`grid/mod.rs` `apply`, `grid/data.rs` `react`, `react_to_notice`): with a
   viewer open, an `items_changed` from this device reacts as another device's
   (`RefreshLoaded` when all named are loaded, else `MayHaveChanged`), keeping the
   existing check that a refreshed page holds the same items (`same_items`) and sets
   `may_have_changed` when one moved or left. A notice with no items (`Tags` etc.) from
   this device with a viewer open: `Tags` is ignored; the others keep setting
   `may_have_changed` as now. Update the comment and the unit tests in `grid/` that
   pin today's behaviour.
7. **Apps**: GNOME `viewer/details.rs` and `details_pane.rs`, Android
   `ui/viewer/Details.kt`: skip fields whose value is `None`; a field is a link when its
   `link` is `Some`, opened at that address; remove the app-side trimming of a link
   that `link` now does. Regenerate the Kotlin bindings by the usual build only if the
   Android build needs a checked-in file (check `docs/design/tooling.md`); add to their
   unit tests as the acceptance check says.
8. **Developer client** (`crates/hoard-dev/src/main.rs`): `Details { id }` reads the
   item and the fields and prints `details_fields` as JSON; `Edit { id, action }` with
   subcommands `add-tag <id or name>` (`TagToAdd`: a number is an id), `remove-tag
   <id>`, `set <key> <value>` (the value parsed by the field's kind, which needs the
   fields read first), `clear <key>`; each runs the shared check and sends the request,
   printing the `EditError`. One test for an edit and one for a refused check.
9. **Docs**: core.md as the acceptance check says. No new strings unless a test needs
   one.

Local runs: only `cargo test -p hoard-core --test viewer <name>`, `cargo test -p
hoard-core --lib viewer`, the grid's named unit tests, `cargo test -p hoard-dev`, and
`cargo test -p hoard-gnome --lib viewer::details` (with the time limits and container
the tooling doc gives). Never the workspace. The Android unit tests run in CI.

## Decisions made here

- The developer client's commands are `details` and `edit`, sharing the core's listing,
  check and request; it opens no viewer (owner, 2026-12-18; core.md, "In the developer
  client").
- Issue #193 is taken narrowly: a failed re-read stays owed and is made at the next
  event and at `retry()` (owner, 2026-12-18; core.md, the viewer's "What may have
  changed").

- A web address is any absolute address by the server's rule (`ftp:x` is taken), as
  core.md has it; the plan's `ftp:x` example was dropped (owner, 2026-12-18).

## State

Approved by the owner, 2026-12-18. Built by the implementer (8272d118..55682133).
finish-slice: step 1 (each named test exists; run in CI), step 3 (scope matches the
plan) done; step 2 CI running on the pushed head; step 5 review (extra-large model)
running. Not verified: Android unit tests until CI; both apps' details on screen;
`hoard-dev details`/`edit` against a real server.

## Next step

The review (extra-large model, 2026-12-18) found no defect in the edit engine. The
implementer fixes these, in this slice's files, then reports (paths as of 65da5896):

1. `tests/viewer.rs` `a_choice_deleted_after_the_fields_were_read_is_refused_and_the_fields_read_again`
   passes without the `Refused` -> `fields_stale` line, because the viewer hears the
   `fields_changed`. Keep the viewer from hearing the choice's removal (e.g. hold the
   stream with `hold_opens`) so the test fails without that line; confirm it does.
2. Tag-added test (~928): hold the PATCH at `At::Send`, not `At::Answer`, so the server
   has not committed and no notice's read can show the tag; likewise the "at once"
   checks (~950, ~1016-1080) and title/description "at once" (~1041-1061) look while
   the request is held at `At::Send`. In code a tag added may show with any read that
   lands after the server commits: change core.md's rule 4 to say a tag added shows
   with the first read that has it, at the latest the one after its answer.
3. #193 test (~1626): make the read's failure certain before `harness.resume()` (wait
   for the viewer to have failed the read, e.g. an observable counter or the gate's
   answer, not a fixed time), drop the vacuous immediate asserts or replace them with a
   sentinel, and isolate `retry()` from the `Connection` path (or test both paths
   separately). Confirm the test fails with `data.owed = true` removed.
4. Grid test's own-`tags_changed` part (~1563) uses `Place::All`, which tags never
   touch: use a tag grid or a smart collection so it fails without the new branch.
5. `grid/mod.rs` ~603 with `grid/data.rs` `note_notice_during_search`: an own
   `tags_changed` while a viewer is open still marks `after_install.reload` during a
   search's first read. Leave it alone there too, as core.md says; add a unit test.
6. `ViewerItem::title` after a step back to an item with a title edit out shows the
   tile's old title until the read answers (`from_tile`): take the pending title.
   Add a test.
7. Missing tests: a dropped viewer with an edit out (the edit lands, the command
   answers); a read begun before an edit's answer is dropped; a step back to an item
   with an edit out keeps the pending part; two edits of one part where the first
   fails (the second's value stays); a tag added then removed before the add answers.
   `Gone` test (~1308): use an item the viewer shows, deleted, and check the put-back.
8. `hoard-dev`: the stray `/// A call with no body to print.` above `edit` goes back to
   `done`; print `EditError` with `Display`, not `Debug` (update the test); remove the
   unused `impl From<TaskFailed> for EditError` in `viewer/edit.rs`.

Not to fix here (filed as an issue): the core's tag-name and key/choice matching lack
the server's NFC, invisible-character stripping and `fold`, which need the server's
`icu_normalizer` in the core (a new dependency).
