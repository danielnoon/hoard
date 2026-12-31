# Slice: vm-selection-edits

- Track: core-selection, milestone M3
- Design areas: [core.md](../design/core.md#a-selection) ("Edits over a selection", rule 3; "Editing an item", rules 5 and 8; "Bindings"), [server.md](../design/server.md#many-items-at-once) ("Edits over a selection", "What a selection has in common")
- Issues taken: #415
- Model: large; a summary's read must never answer for a selection, or a library, that has changed since it began

## Goal

The grid's state says what the selected items have in common, kept right as the selection
and the library change, and the core edits a whole selection's tags and fields and undoes
exactly that.

## Acceptance checks

- [ ] `summarise_selection(true)` over items and over "everything", in a place, a tag, a
  smart collection and a search, against a real server, ends `Ready` with the count, the tags
  every item carries with their paths, and a `SummaryField` for each field a person sets, in
  the order of one item's details, `held` as `None`, `Same` and `Mixed`; `false` ends it, as
  does the end of the selection.
- [ ] The summary is read again when the selection changes (`Reading` meanwhile), and at this
  device's edit over a selection, another device's change of an item, `tags_changed`,
  `fields_changed` and `reset` (the one it has stays shown until the new one answers).
- [ ] One read is out at a time, and one more follows however many reasons came meanwhile.
  An answer to a read begun before the selection last changed, or before an edit of this
  device was answered, is never shown. Shown by a test that goes through random sequences of
  calls, edits, notices and answers against a plain model.
- [ ] It waits for the ranges still being read. A range whose read failed, a summary that
  could not be read and fields that could not be read each give `Failed`; `retry_summary`
  reads what failed again, and a range that fails again is still held. `TooMany` and nothing
  selected give `None`.
- [ ] `edit_selected` adds a tag by ID and by a new name, removes one, sets and clears a
  built-in and a custom field, over items and over "everything", against a real server, and
  answers an `Edited` with the count the library changed and, for a tag, the tag. The
  selection stays as it was, and the grid reloads in place.
- [ ] `undo_edit` puts back exactly what the edit changed: an item that already carried the
  tag keeps it, and each item gets back the value it held, none included. Of an `Edited` that
  cannot be undone it answers `Failed` and sends nothing; of one whose tag, field or choice is
  no more, `Refused`, with nothing changed.
- [ ] A value the library would refuse for its form answers `NotValid`, by the check one
  item's edits have, with nothing changed; `title` and `description` are `WrongType`. A
  `TooMany` selection answers `TooMany` with nothing sent, and a smart collection whose query
  is another by now `ResultChanged`.
- [ ] An edit over a selection is in order with every command of that library, one item's
  edits from the viewer included; edits to different items still do not wait for each other.
- [ ] `a_panic_in_a_send_fails_the_items_edits_and_a_later_one_is_sent` waits for the second
  read before it counts (#415), and passes 200 runs in a row.
- [ ] Both apps build and behave as before.

## Out of scope

- The pane, the sheet, the toasts and the Undo: `gnome-selection-details`.
- Filing into a collection: `vm-filing`.
- A text's length checked before it is sent: #404, whose message is the apps' too.
- A `hoard-dev items-edit`: `items-change` sends every edit and undo as the server takes it,
  so core.md's line that names it goes.

## Plan

1. **The library's answer.** `hoard_api::SelectionSummary::tags` becomes `Vec<ItemTag>`, which
   adds each tag's `path`; `tags::on_all` fills it as `of_item_with_paths` does. The API's
   description is regenerated; server.md says it. Additive: an older client ignores it.
2. **Records** (`grid/records.rs`), spelled as core.md has them: `SelectionSummaryState`,
   `SelectionSummary`, `SummaryField`, `Held`, `SelectionState::summary`. An answer of a field
   the core does not know, or a `held` of `Unknown`, leaves the field out. The rows are made
   from the custom fields by the code `viewer::details_fields` uses for the kind, the name,
   the choices, the value and the link, not by a copy of it.
3. **The summary, pure** (new `grid/summary.rs` with its tests): what is asked, whether a read
   is out, whether one more is wanted, and a number that rises with each change of the
   selection and each answer to this device's edits, by which an answer is kept or dropped.
   With "everything" a reload's first read that answers is a reason too: it names a new
   snapshot. Its read is a detached task of the grid's: the `Selected`, its ranges (slice
   `vm-selection-commands`), then `summarise_items`; the custom fields first where they are
   not known or were changed.
4. **`retry_summary`** reads the failed ranges of the selection again under rule 3's proof. A
   failure here is not the second try that gives a range up.
5. **`ShellModel::edit_selected` and `undo_edit`**, `SelectionEdit`, `Edited`, beside
   `change_selected` and through the same order in `states.rs`. A built-in field and a tag's
   name are checked when the edit is taken; a custom field when its turn comes, against the
   fields read then. The value is sent as `viewer/edit.rs` makes it; `SelectionChange` is
   built from it.
6. **`EditError`** gains `TooMany` and `ResultChanged`. A 404 to an edit over a selection is
   `Refused`: a tag or a collection that is no more, not an item.
7. **One order.** The viewer's edits of an item take a place in the library's order. Among
   themselves, and beside changes of state, they are sent as today; an edit or a change over
   a selection waits for those taken before it, and they for it.
8. **The grid at the answer** of an edit over a selection: a reload in place as for any change
   of this device's, with no item taken out of the selection.
9. **The apps**: exhaustive matches and literals, nothing shown.
10. **Tests** first: the pure rules and the random sequences in `grid/summary`; against a
    server in `tests/selection.rs`, with its `GatedClient`; the order in `states.rs` and
    `viewer/tests.rs`.
11. **Documents**: core.md, "Edits over a selection" and "Editing an item" as built;
    server.md, the summary's tags.

## Decisions made here

- The summary's tags carry their paths, answered by the library (the owner, 2026-12-30).

## State

Approved by the owner, 2026-12-30. Held against what `vm-selection-commands` built (e29c1dcc)
and what `main` brought (78c63f23, filing): nothing in the plan changes. Where to begin:
`ItemStates::take_change` and `take_over` (`states.rs`) are the order, `shell/selection.rs` the
commands and `Changed`, `grid/selection.rs` the `Selected`, its library's name and its
ranges' shared reads.

Built, 2026-12-30: every step of the plan, its tests and its documents.

finish-slice, 2026-12-31, on d6f44bc8:

- Step 1: the orchestrator ran `--test selection` (26 pass). Android's build is CI's to show.
- Steps 3 and 4 done: every changed file is the plan's; the departures are in core.md.
- Step 5: the review ran and found no defect in behaviour. What is hardened is under Next step.
  The pace of the summary's reads during an import is an issue of its own.

## Next step

The implementer makes the review's fixes, and commits:

1. **A summary's read that panics** leaves `out` true for good (`run_summary`): a guard clears it
   and wants a read again, as the viewer's `ReadOut` does; the read must not repeat without end.
2. **An edit over a selection that panics** tells no observer (`Sending::drop` in `states.rs`):
   tell them as for an edit whose answer is not known.
3. **A poisoned viewer lock** keeps the places of its edits in the library's queue
   (`Sending::drop` in `viewer/mod.rs`), so every later command over a selection waits for
   good: let the places go.
4. **Tests missing**: a viewer's edit has the grid read its summary again (no test fails without
   the call in `send_edits`); `me_changed`, and with "everything" a reload's first answer,
   against a server.
5. **Tests that could pass too early**: the "nothing was sent" lines at
   `tests/selection.rs` 1696 and 2073 and `viewer/tests.rs` 987 are asserted before the
   task that would send has surely run. Have each wait for something that comes after it.
6. **interaction.md**, "Edits over a selection", says "not built": the core's part is.

Then the orchestrator pushes, reads CI, and closes the slice.
