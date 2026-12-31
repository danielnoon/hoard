# Slice: vm-filing

- Track: core-collections, milestone M3
- Design areas: [core.md](../design/core.md#collections) ("Filing", "The viewer", "In the developer client"), [core.md](../design/core.md#a-selection) ("The commands", "Edits over a selection"), [core.md](../design/core.md#editing-an-item), [server.md](../design/server.md#arranging-and-filing-many)
- Issues taken: none
- Model: medium; every part follows `edit_selected`, `undo_edit` and the viewer's tag edits, and the plan settles where it differs

## Goal

The core files a selection or one item into a regular collection, out of one, or from one
into another as one change, and undoes exactly that; the viewer files the item it shows.

## Acceptance checks

Each against a real `hoard-server`, unless it says otherwise.

- [x] `file_selected` with `Add` puts items picked in an order other than the grid's into the
  collection, at its end, in the order their grid shows them (checked in All by title, in a
  tag, in a smart collection and in a search), passes over one already there, and answers a
  `Filed` whose `count` is what the library changed. The same for "everything".
- [x] `Move` adds and takes out in one request; `Remove` takes out. The selection stays as it
  was after `Add`, `Move` and `Remove`, and the grids that show a changed item, or either
  collection, reload in place.
- [x] `undo_filing` restores both collections exactly, order and membership: after `Add` an
  item that was there before stays; after `Remove` and `Move` each item is back where it was
  between its neighbours. Of a `Filed` of 0 it answers 0 and sends nothing; of one whose
  `can_undo` is false, `Failed`, and sends nothing (the last on a `Filed` made in a unit test).
- [x] `file_item` does each `Filing` to one item. An item the library no longer has answers a
  `Filed` of 0; text that is no ID answers `Gone` with nothing sent.
- [x] Errors: a collection that is no more `CollectionGone`, and so the undo of a filing into
  one; a smart collection `Refused`; a viewer's role `NotAllowed`; a `TooMany` selection
  `TooMany` with nothing sent; a smart collection's "everything" whose query is another by now
  `ResultChanged`; no connection `NoAnswer`. Nothing is changed by any of them.
- [x] A filing is in order with the library's other commands: with a change over a selection
  held at a gate, a filing and its undo taken after it are sent after it, in that order.
- [x] `ItemViewer::file` and `unfile`: `unfile` takes the collection out of `Details` at once
  and a refusal puts it back; `file` shows with the read after the answer. Both are sent in
  the order made with the item's other edits, and an edit given before a step is still sent.
- [x] `hoard-dev items-file <into> <item>… [--out-of <id>] [--before <item>]` and `hoard-dev
  items-unfile <out-of> <item>…` parse as written (unit tests beside those of
  `items-change`) and print the library's answer.

## Out of scope

- `place_items`, `step_items`, and `Filed` of a reorder or of a `file` with `before`:
  `vm-item-order`.
- A collection's own commands: `vm-collections`.
- Any screen, toast or button: `gnome-filing`.
- Telling an item that is gone from one already filed: the owner chose a `Filed` of 0.

## Plan

1. **`hoard-core/src/shell/filing.rs`** (new, declared beside `shell/selection.rs`, whose
   `Edited` and `Edit` are the pattern): `Filing`, `Filed`, `FilingError`, exported from
   `hoard_core::shell`.
   - `FilingError` as core.md spells it, with `detail: String` on `NoAnswer`, `Refused` and
     `Failed` as `EditError` has. From a `ClientError`: the code `ResultChanged`, 403
     `NotAllowed`, 404 `CollectionGone`, 400 `Refused`, 5xx, no address and the
     connection's failures `NoAnswer`, the rest `Failed`. `From<StateError>` as `EditError`
     has it (`NotInTrash` is `Failed`).
   - `Filed` keeps the library, its client, the count and `Option<Refile>`, `None` where the
     library answered null. The `Refile`: `take` of `into` with `added`; `put` of `out_of`
     with `taken`. A part with no items is left out, and a `Refile` with neither is of a
     count of 0.
2. **The order.** `Selected` also gives the grid it was made in, as `hoard_api::GridOrder`
   (place or search, a smart collection's query, and sort), for a selection of items; it is
   taken with the `Names`, from what `Data::everything_of` holds, so it is the order last
   read. `file` over `Selection::Items` is sent with it, over `All` without. Share the making
   of `Within` with `RangeReader::everything`; do not copy it.
3. **`ShellModel::file_selected`, `file_item`, `undo_filing`** through
   `ItemStates::take_over`, exactly as `edit_selected` and `undo_edit` do: `TooMany` before
   anything, the selection resolved in its turn, the library the selection was made in.
   `file_item` acts in the active library and is `Selection::Items` of the one, with no
   `order`. Observers are told by `ItemStates::selection_edited`, by the function
   `shell/selection.rs` has for it, made generic over the error or moved, not copied.
4. **The viewer** (`viewer/edit.rs`, `viewer/mod.rs`): `Change::Collection(CollectionId,
   CollectionItemsChange)` sent by `change_collection_items`; `Effect::RemoveCollection(i64)`
   laid by `apply` as `RemoveTag` is; adding is `Effect::Nothing`. For these a 404 is
   `Refused`, by `EditError::over_selection`.
5. **The developer client** (`hoard-dev/src/main.rs`): the two commands, beside
   `ItemsChange`.
6. **Tests first.** `tests/filing.rs` (new, in hoard-core) for the shell's commands, with the
   harness and gate `tests/selection.rs` uses; `tests/viewer.rs` for the viewer; unit tests in
   `shell/filing.rs` for the errors and the `Refile` made of an answer, nulls included.
7. **Documents.** core.md, "Collections": the introduction says what is built (`vm-filing`)
   and what is not; "Filing" and "The viewer" as built; the developer client's line keeps the
   commands not built apart. core.md, "Editing an item": the viewer's new edits where it
   lists the commands. interaction.md, "Collections" and "Collections (M3)", say "not built"
   of the core's part no longer where this builds it.

## Decisions made here

By the owner on 2026-12-31:

- The roadmap's `vm-filing` is split; `vm-item-order` takes the order changed by hand
  (`docs/ROADMAP.md`).
- One item filed that is no more answers a `Filed` of 0 (core.md, "Filing").
- A reorder with no answer puts the tiles back and shows the pill (core.md, "An order changed
  by hand"; built by `vm-item-order`).

- Items picked one by one are filed though the grid named for their order is gone or
  changed, by their IDs (after the review; server.md, "Arranging, and filing many").

## State

Approved by the owner, 2026-12-31. Built (c199cd5c, a380f8c6).

- Acceptance checks: every one shown by the orchestrator. `cargo test -p hoard-core --test
  filing` (6 passed), `--lib shell::` (31), `--test viewer fil` (4), `cargo test -p hoard-dev
  items_` (3); the output of `items-file`, with `--out-of`, and of `items-unfile` seen
  against a scratch server.
- Scope: every changed file is the plan's.
- Documentation: compared; three passages of core.md corrected.
- CI on a380f8c6: every job but `windows`, which was running.
- Review: run once (Opus, on a380f8c6). Its findings are the round below.

The round after the review is built (2026-12-31), all four points: `cargo test -p
hoard-core`, `-p hoard-server` and `-p hoard-api` and `cargo clippy` of the three pass
here, and `cargo xtask openapi` rewrote the document. Of point 1, the Trash without
`triage` is shown by a unit test in `collections.rs`, since every role that files may
triage. CI has not run on the round.

## Next step

The orchestrator checks the round, pushes and reads CI's run.
