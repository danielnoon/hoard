# Slice: gnome-selection-details

- Track: gnome-selection, milestone M3
- Design areas: [gnome-screens.md, "The details of a selection"](../design/gnome-screens.md#the-details-of-a-selection)
  but its Fields, and what it says of Details, F9 and Ctrl+T in "Pointer and keys while selecting", "The action bar",
  "More items than have an Undo" and "Keyboard Shortcuts"; [interaction.md, "Edits over a
  selection"](../design/interaction.md#edits-over-a-selection); [core.md, "Edits over a selection"](../design/core.md#a-selection);
  the `selection` / `details` setting in [gnome.md](../design/gnome.md)
- Issues taken: #442, by a measurement (step 9); it closes only if that shows that no pacing is needed
- Model: medium. The hardest decision left: none of design; the widest change is one pane that lives in two places
  (beside the content, or in a sheet above the action bar), whose structure step 2 gives.

## Goal

While items are being selected, a person who may edit items can show the details of the selection, beside the grid or as
a sheet in a narrow window, and add a tag to every selected item or remove one from them all, with an Undo.

## Acceptance checks

Tests:

- [ ] What the pane shows for each state: nothing selected, reading, read with 1 and 12 items, failed (with and without
      a retry), `TooMany`; and when it is there at all: mode, role, place (not the Trash), setting.
- [ ] Every toast, question and failure of a tag's edit in the design: 1 and 12 items, nothing changed, each
      `EditError`, an Undo refused, `BeyondUndo`.
- [ ] The Remove a tag entry: takes only a suggestion, never offers a new tag, empties once entered; text that is no tag stays.
- [ ] A chip removed goes at once, stays away while an older summary shows, and comes back on a failure.
- [ ] A change of the selection, and only that, empties the chips; text typed in the entries stays through any read.
- [ ] The setting defaults to off, reads back, and keeps the other groups.

Seen in the real app over a scratch library, under a nested compositor, each with a screenshot:

- [ ] At 1200 sp: Details and F9 show and hide the pane; the grid lays out again beside it; the window controls are the
      pane's; the setting holds through the mode's end and a restart; with it on, the pane comes as the mode begins, and
      after a rubber band only once the pointer is released.
- [ ] The pane follows clicks, a range, Select All and the last tile taken out; "No Items Selected" after Select Items.
- [ ] A tag that exists and a new one added to 3 items; a common tag removed by its chip; a tag that some carry removed
      by the second entry: the toast, Undo, Ctrl+Z from the grid and from a chip, the chips after each; the mode and the
      selection stay.
- [ ] In a tag's own place, removing that tag takes the tiles out, the count stays, and Undo brings them back; the same
      after Select All, where the count follows.
- [ ] At 900, 620 and 360 sp: the sheet over the grid and above the action bar, at most 45% of the content's height;
      tiles above it are selected and the sheet follows; the grid's last row scrolls clear; F9, the button and a drag
      close it. A window made narrower and wider moves the pane between the two with its typed text.
- [ ] Escape closes the suggestions, then empties a tag entry with text in it, then leaves the mode. Ctrl+T shows the details and focuses the tag entry. Delete,
      Ctrl+M and Ctrl+A with the focus in the pane do nothing to the selection.
- [ ] With the server stopped: "Couldn't load the details" and Try Again; a failed edit, its chip back, and Try Again
      sending to the items it was made for after the selection has changed.
- [ ] In the Trash, and for a viewer: no button, and F9 and Ctrl+T as out of the mode.
- [ ] Triage, Move to Trash, marking sensitive and one item's tags in the viewer are as before.

- [ ] #442: the measurement of step 9 is in core.md or on the issue, with its date.
- [ ] CI's run on the pull request passes.

## Out of scope

- The Fields section, its rows, "Mixed" and the Save button: `gnome-selection-fields`, a track of its own (owner,
  2027-01-01).
- Add to Collection, Play and Combine in the bar: their own slices.
- Pacing the summary's reads in the core, if step 9 shows a need: it stays #442.
- #454, #456, #458, #422: open issues, unchanged.
- `BeyondUndo` and `TooMany` in the running app: functions and their tests alone.

## Plan

Everything is in `crates/hoard-gnome`; the core has what this needs (`summarise_selection`, `retry_summary`,
`edit_selected`, `undo_edit`). A defect found there is a question, unless it is a line or two.

1. **The setting**: `Settings::selection_details` and its setter, as `viewer_details`.
2. **Where the pane lives** (`window.rs`). The library's `content_view` becomes the content of an
   `AdwOverlaySplitView` like the viewer's (sidebar at the end, 320 sp, no gestures), itself the content of the
   sidebar's split view. Inside `content_view`, the widget under the top bars becomes the content of an
   `AdwBottomSheet` (not modal, with a drag handle), so that the sheet is above the action bar. Neither is ever taken
   apart: the pane's one widget moves between the split view's sidebar and the sheet when the window crosses 1000 sp, a
   third window breakpoint that sets nothing else (the last that matches applies; `Width` stays as it is). The sheet's
   height and the grid's margin follow the viewer's `size_sheet` and `fit_media`, and who has the window controls its
   `update_buttons`. A viewer over the grid is untouched.
3. **The pane** (new `selection_details.rs`): a toolbar view with the header "Details", the dimmed count, Tags with
   the two entries, and the status pages. A function without GTK says what it shows from `SelectionState` and the
   abilities. "Select items to edit their tags" is the empty page's body until fields are there; gnome-screens.md keeps
   the final text and says so. The spinner after a second follows `viewer/details_pane.rs`.
4. **When it shows**: a function of mode, role, place, setting and whether a pointer gesture is under way.
   `summarise_selection(true)` exactly while it shows, false when it goes. The grid says when the rubber band or click
   that began the mode ends.
5. **The tag entry** (`tag_entry.rs`): `TagEntry::new_details` as it is, its "item" a name that stands for the
   selection, since each edit takes `GridModel::selected()` when it is made. Text typed is kept when the selection
   changes: it is no item's value. A third `Mode::Remove` for the second entry: no chips, no new tag,
   `list-remove-symbolic` at its start, placeholder "Remove a tag", suggestions of every tag.
6. **Edits** (new `selection_edits.rs`, beside `selection_actions.rs` and in its manner): the question for
   `BeyondUndo`, the refusal for `TooMany`, `edit_selected`, the toast by `Edited::count`, `tag` and `can_undo`,
   `undo_edit`, the failures. Toasts go by `ItemStates::show`, so that one toast stands and Ctrl+Z presses its Undo.
   Counted in `pending`. `ResultChanged` reloads the grid, as an action's does. Nothing is dimmed and the mode does not
   end. Try Again sends to the `Selected` it was made with.
7. **The button and the keys**: Details in `action_bar.rs`, a `GtkToggleButton` before More Actions, by the design,
   available with nothing selected. F9 is the details' while they can show, at every width, and the sidebar's otherwise;
   Ctrl+T. The grid's keys are not the pane's. Escape by the design. Keyboard Shortcuts gains "Details of the
   Selection" (F9) and "Add Tags to the Selection" (Ctrl+T), for someone who may edit items.
8. **Strings** in `strings/catalog.toml` with their plurals, then `cargo xtask strings`. Icons: `list-remove-symbolic`
   and `sidebar-show-right-symbolic`, both in adwaita-icon-theme 51.
9. **#442, measured once the pane works.** A scratch library of 100,000 items, made as
   `crates/hoard-server/tests/selection_at_scale.rs` makes its own, or the largest that is practical (say which);
   Select All with the pane open; then 300 small files added from another client. Record how many summary reads there
   were and how long each took, the import's time with the pane open and with it closed (three runs each), and whether
   the app stays usable. If the import takes at most 10% longer, and the grid scrolls and selects without a wait, no
   pacing is needed: write the figures, with the date, where core.md describes the reads. Otherwise return the figures
   as a question. Keep the whole measurement to a few minutes, and watch the machine's memory: other sessions build on
   it.
10. **Seeing it**: the scripts in `/tmp/claude-1000/s/819548084022/scratchpad/sensitive` (`env.sh`, `start.sh`,
    `stop.sh`, `drive.py`, `waittoast.py`), with a data directory and screenshots of their own in
    `/tmp/claude-1000/s/819548084022/scratchpad/details`. Never the owner's desktop, app (`dev.beaw.Hoard`) or library,
    and never the development copy. One build at a time, `-j 4`, each with a time limit; stop every process you start,
    by its id.
11. **Documents**: gnome-screens.md (this section and "Selecting" say what is built and what waits for
    `gnome-selection-fields`), gnome.md (the pane's two places, the setting, the shortcuts), interaction.md ("no app
    shows it yet").

## Decisions made here

- The slice was split (owner, 2027-01-01): tags here, the fields in a track of their own after this one
  ([ROADMAP.md](../ROADMAP.md)).

## State

Approved by the owner, 2027-01-01. The orchestrator shows the owner the development copy before the slice is closed.

Steps 1 to 11 are done. `cargo test -p hoard-gnome` and clippy pass. Seen under a nested compositor (2027-01-01),
screenshots in the session's scratch folder; a viewer's account was not tried in the app (the role is covered by a
test). #442 measured and written in core.md: three series gave
14.8% (the one the plan asked for, over its limit), 9.1% and 5.2%, 8% over all runs; the owner decides whether it closes. Departure: no "pointer gesture under way"
input to the visibility function, since the mode begins only as the pointer is released.

The orchestrator joined main, ran `cargo test -p hoard-gnome` on the result (722 passed), and compared the screenshots
and the documents with the checks: they match. The independent review ran once, on 2027-01-02, with no high finding; what came of it is in "Next step".

## Next step

One round for the implementer, all in `crates/hoard-gnome`, each point with its test, seen to fail before the fix where it is logic:

1. **A chip stays hidden** after its tag is removed and added again while the removal is on its way: an add of a tag ends its hiding.
2. **Hidden chips are keyed by more than the version**: each grid counts versions from 0. Key them by the grid too, forget them when the
   mode ends, have Try Again hide a chip only in the pane of the selection it is for, and have a late failure bring back only its own.
3. **Enter in "Remove a tag" before the suggestions have answered** does nothing. It waits for the lookup under way, then removes the tag called
   so, or leaves the text when none is. When the lookup fails the text stays and the toast is "Couldn't remove “ink” from the selected
   items", with no button. Typing on, or the mode's end, forgets the Enter.
4. **Escape** with text in either tag entry empties it before it leaves the mode, as for one item (`EscapeStep::EmptyTagText`), by a function
   with a test; gnome-screens.md's sentence says so.
5. **The mode's end empties both entries**: a part of a name must never become a tag by itself. A change of the selection still keeps it.
6. **The spinner's wait** starts again when the pane went while a summary was being read.
7. **An edit that cannot be named** (Select All in a collection whose kind is not read yet) leaves the text in the entry and sends nothing.
8. **The focus when the pane turns to a page with nothing to focus** (every item of a tag's own place loses that tag; `TooMany`; a failure
   without Try Again): see whether Escape still works in the app; if the window is left with no focus, the grid takes it.
9. **Tests missing**: text typed stays and chips go through the pane's own state and not `Target` alone; a failed removal tells the
   pane to bring the chip back; when F9 and Ctrl+T are on (`sidebar_keys`) as a pure function.
10. **See again**, with the scripts in the scratch directory: 1 (the server held by SIGSTOP), 3, 4, 5, 8, and not seen yet: a viewer's account (no
    Details, F9 and Ctrl+T as out of the mode), marking a selection sensitive with Undo, the sheet closed by a drag at 360 sp, and the sheet
    at most 45% of a window of the least height (`MIN_HEIGHT`) with each of its pages.

Then the orchestrator's: CI, the owner's look at the development copy with the question on #442, the close-out.
