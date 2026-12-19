# Slice: gnome-details-text

- Track: gnome-editing, milestone M2
- Design areas: [gnome-screens.md, "Details"](../design/gnome-screens.md#details):
  "Title and description", "A row for each type of field" (text, web address, number,
  and Added/Changed), "Saving", "An edit that is not saved" (typed text), "A change
  from another device", "Keys in the details", "Starting copy of the editing form",
  "Reasons in words"; [core.md, "Editing an item"](../design/core.md#editing-an-item)
  (`set_field`, `clear_field`, `link`, what stays in the app); decision
  [0076](../decisions/0076-the-gnome-details-pane-while-it-is-edited.md)
- Issues taken: none
- Model: medium. It follows the approved design on the core's commands and the form
  `gnome-details-tags` built; the hardest decision left is the per-row state of typed
  text (saved, unsaved, not valid, not saved, changed elsewhere) across steps and
  reads, kept in a widget-free model.

## Goal

In the editing form, the title, the description and every field of type text, source,
web address and number have a row that is typed in, saving on Enter and on leaving,
with Escape, notes and Try Again, text dropped when its item is left, and a change from
another device while typing, as gnome-screens.md designs them.

## Acceptance checks

GUI behaviour is the owner's to see; what a check names as a test is a unit test of
`hoard-gnome` that runs in CI.

- [ ] The editing form's untitled group holds a Title `AdwEntryRow` and a Description
      row (an `AdwPreferencesRow` with the caption "Description" over a wrapping
      `GtkTextView`, as tall as its text up to eight lines, then scrolling within; Enter
      a new line, Ctrl+Enter saves, Tab leaves). Title is filled from `Details::title`
      only, never the header's text. Both always there.
- [ ] Fields: every field whose `kind` is `Text` (artist, source, custom text), `Url`
      or `Number` has an `AdwEntryRow` titled with its name, in `Details::fields`'
      order, on every item, empty when the item has no value; a URL row's input purpose
      is URL and it takes 2,048 characters; a number row's purpose is number. Rows of
      the picked types (rating, date, yes/no, choice) still show as the other form shows
      them until `gnome-details-picks`; Added and Changed as property rows. Rows are
      made once and kept; they come and go only when the library's fields or the role
      change, a renamed field's row moving with its text.
- [ ] Source and a URL field have a flat `adw-external-link-symbolic` button, tooltip
      "Open Link", while the state's `link` for the saved value is `Some`, opening that
      address with `GtkUriLauncher`.
- [ ] Saving: Enter, and the focus leaving the row (Tab, a click elsewhere, a step,
      closing the details with F9, leaving the viewer, closing the window), saves the
      row's text trimmed by `set_field` (empty: `clear_field`) to the item it was typed
      on, named by the id the row began from; text equal to what the library holds
      saves nothing; the window losing the keyboard does not save. A number reads back
      as the other form writes it and takes a comma as the decimal mark. Tests: the
      row model's decision (save which value, clear, nothing) for each case, the number
      parse, and that a step saves to the earlier item's id.
- [ ] Escape puts back what the library holds in the focused row, the focus staying;
      with nothing to put back it continues Escape's order. Test: the Escape order with
      a row that has unsaved text.
- [ ] Not valid (the core's `NotValid`, or the app's own number parse): the text stays,
      the row takes `error`, and a note row under it reads the reason ("This is not a
      web address", "This is not a number"); nothing is sent until it changes. Not
      saved (`NoAnswer`, `Failed`): the text stays, marked, with "Not saved: the library
      did not answer" and a flat "Try Again" that sends the row's text as it now is.
      Refused (`Refused`, `Gone`): marked, "The library did not accept this", no Try
      Again; `NotAllowed`: "You can no longer edit items in this library". The note goes
      when the text is saved or put back. Test: the note (text, button) as a pure
      function of the outcome.
- [ ] A save taking more than a second shows an `AdwSpinner` at its row's end until
      answered (the per-item slow count `gnome-details-tags` built).
- [ ] Leaving the item (a step, leaving the viewer) with text not saved (not valid or
      not saved) drops it with a toast: "“Source” of “Red panda, study 3” was not
      saved", or "3 changes to “Red panda, study 3” were not saved"; the item named by
      its title, else its file name. An edit still on its way that fails after its item
      was left says the same. Tests: the toast text for one row and for several, and
      for an item with no name.
- [ ] A change from another device: a row nobody is typing in shows the new value in
      place; a row being typed in keeps its text and, when the library's value changed
      from the one the row began from, a note "Changed on another device"; saving puts
      the typed text, Escape shows the new value, and the note goes either way; with a
      not-saved note both sentences show. A field deleted takes its row (unsaved text
      dropped with the toast), one defined gets a row, one whose type changes drops
      its unsaved text with the toast; a role change to one that may not edit drops
      unsaved text with the toast and turns the form. Tests of the row model: began-from
      vs state comparison, and the drop on delete or type change.
- [ ] The viewer's header follows the Title row once it is saved (from the state's
      `ViewerItem::title`).
- [ ] Quitting saves text being typed as the window closes, and that save is among the
      edits the quit wait waits for.
- [ ] New strings in `strings/catalog.toml`, regenerated; gnome-screens.md describes
      what is built.

## Out of scope

- The rating's stars, the date and its popover, yes/no and choice rows, and the narrow
  sheet's check: `gnome-details-picks`.
- Undo beyond Escape (none in M2). Android.

## Plan

1. **Row model** (widget-free, new `crates/hoard-gnome/src/viewer/text_rows.rs` or
   inside `editing.rs` if small): per row, the key, the item id it began on, the value
   it began from (as text, from the state), the typed text, and a mark (`None |
   NotValid(problem) | NotSaved | Refused(reason) | ChangedElsewhere` with not-saved and
   changed combinable). Functions: what to send on save (`Set(text) | Clear |
   Nothing`), the number parse/format, the note for an outcome, what a new state does
   to a row being typed in, what a step drops (for the toast), the toast text. Test
   these first.
2. **Rows** (`details_pane.rs` editing form): Title `AdwEntryRow`; Description as a
   custom `AdwPreferencesRow` with a `GtkTextView`; an `AdwEntryRow` per text, url and
   number field, kept by key and re-ordered/added/removed only when the fields list's
   keys, names or kinds change; the note as a custom non-activatable row directly
   under its row; the link button on source and url rows.
3. **Saving and keys**: Enter (`AdwEntryRow::apply` or `entry-activated`), focus leave
   (an `EventControllerFocus` per row; not the window's `is-active` change), Ctrl+Enter
   in the description, Escape put-back through the page's Escape order, F9, the step
   (`ViewerPage::take` saves every row with typed text to its earlier item before
   showing the next), leaving the viewer and quitting (save, then the quit wait).
   Sending goes through `Edits` (`set_field`/`clear_field`) with its pending count and
   per-item spinner.
4. **Toasts and notes** from the model's functions; Try Again in a note sends the row's
   current text.
5. **Strings**: the starting copy for rows, notes, reasons and the dropped-text toasts;
   regenerate.
6. **Docs**: gnome-screens.md's "Until its slice is built" sentences for the typed rows.

Local runs: `cargo test -j 4 -p hoard-gnome --bin hoard-gnome <module>`, `cargo clippy
-j 4 -p hoard-gnome --all-targets`, the strings generator, each with a `timeout`.

## Decisions made here

None yet.

## State

Approved by the owner, 2026-12-18. Built by the implementer, 2026-12-18: the strings, the row
model (`viewer/text_rows.rs`, tested), the row widgets (`viewer/row_widgets.rs`), the pane's
rows and their kept layout (`viewer/details_pane.rs`), the commands, lanes of the slow
spinner and Escape's step (`viewer/editing.rs`), the wiring (`viewer/mod.rs`,
`window.rs` `hide`), the design file. Unit tests, clippy and fmt of `hoard-gnome` pass
locally. Not seen on a screen: no GUI run was made.

## Next step

The review (large model, 2026-12-19) found these; the implementer fixes them all in
this slice's files, test-first where the logic is in `text_rows.rs` or another pure
function, then reports:

1. `details_pane.rs` `relayout_fields` (~700-745): rebuilding removes and re-adds kept
   rows, so the focused row's focus-leave saves half-typed text, and `grab_focus`
   selects all of it. Move only the rows that must move (or suppress `on_save` while
   relaying out), and restore the focus without selecting
   (`grab_focus_without_selecting` on the row's text, cursor kept).
2. `text_rows.rs` `Row::answered` (~344-368), two saves out on one row: (a) the first
   fails, the second succeeds: the NotSaved mark must go (it now stays, and a step then
   shows a false "was not saved" toast); (b) the first succeeds, the second fails:
   `began` must be the value the library holds after the first success, not the value
   before the first save (it now shows "Changed on another device" for nothing). Keep
   the values sent in order and move `before` forward as each is confirmed. Tests for
   both orders.
3. `Row::text_changed` (~302-311): typing back to the value the row began from while
   the library's value changed elsewhere clears the mark and leaves the row showing a
   value the library no longer holds. When the text is no longer typed in and `held !=
   began`, show `held` (or keep `changed`). Test.
4. `Row::answered` error branch: a failure answered before the core's state takes back
   its optimistic value flashes "Changed on another device". Compare against the value
   sent as well, so a held value equal to the sent text is no change elsewhere; tighten
   `a_failure_followed_by_the_state_going_back_is_not_a_change_elsewhere` to assert
   after the answer too.
5. `row_widgets.rs` `TypedRow::answered` (~341-351): answers are matched by item id
   only; give each save a token so an old answer after A→B→A cannot land on a new save,
   and an old failure while A is shown again with nothing in flight is not lost (it
   shows as the row's note, or as the toast when the row has moved on).
6. The Description row: build the design's empty, unfocused look, the caption alone
   where the text would be (as an empty `AdwEntryRow` shows its title), moving up small
   when it has text or the focus; remove the "stays small above the text" entry added
   to "Left to the slices that build it".
7. gnome-screens.md: add the toasts for an item with no name to the starting-copy
   table and the text; add one line under "An edit that is not saved" that text not
   saved is sent again when the focus leaves its row again (F9 and closing the window
   included), since that is a save the person makes, while a step drops it.
8. A test of the shape-change detection `relayout_fields` uses (keys, names, kinds),
   as a pure function.
