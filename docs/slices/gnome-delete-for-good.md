# Slice: gnome-delete-for-good

- Track: gnome-trash-inbox, milestone M2
- Design areas: [gnome-screens.md, "Delete Permanently"](../design/gnome-screens.md#delete-permanently)
  and "Empty Trash", "The narrow window" (1, 3) under "The Trash", "When it fails",
  "Keyboard Shortcuts and About"; [core.md, "An item's state"](../design/core.md#an-items-state)
  (its part "Emptying"; used as it is); decision
  [0082](../decisions/0082-one-trashed-item-can-be-deleted-for-good.md). Pictures: trash
  (3, 4), trash-states (2 to 4), trash-viewer (2), item-states-narrow (1, 3).
- Issues taken: none
- Model: medium. The design settles the words and the questions; the hardest decision left
  is that nothing is deleted but the item the question named, settled in step 1.

## Goal

An admin deletes one item in the Trash for good, or empties the Trash and sees it go, and
each asks first, naming what will be lost.

## Acceptance checks

"Test" is a unit test in `hoard-gnome`, run by CI. "Seen" is the orchestrator's, on a
scratch library with real keys and clicks.

- [ ] For an admin (`delete_for_good`) the tile's menu in the Trash and the viewer's item
      menu for an item in the Trash end with Delete Permanently… (Delete), after Restore;
      nobody else is offered it, and it is nowhere outside the Trash. Tests: what is
      offered, by run, role and state. Seen.
- [ ] Delete on the focused tile in the Trash, and in the Trash's viewer, asks the same; a
      held key asks once; for a role without it Delete does nothing. In the viewer of
      another place, Delete still moves to the Trash and never asks to delete for good.
      Tests: what the key does. Seen.
- [ ] The question: heading "Permanently Delete “name”?", or "Permanently Delete This
      Item?" for an item with no name; body "It will be removed from the library with its
      files. This can't be undone."; "Cancel", the default and Escape's, and "Delete" in
      the destructive style. Enter pressed at once deletes nothing. A name with `&` or `<`
      shows as it is. Tests: the texts. Seen, narrow included.
- [ ] Deleting is of the item the question named, whatever the grid or the viewer shows by
      then. Then the tile dims and goes, or the viewer goes to the next item; stepped back
      to, it is This Item Is Gone. No toast, no Undo. Seen.
- [ ] A failure says "Couldn't delete “name”", with Try Again where it can help, which
      does not ask again; the tile is as it was. Tests: the toast by error. Seen for an
      answer that does not come.
- [ ] The row above the Trash's grid ends with "Empty Trash…" for an admin, absent while
      the Trash is empty or is being emptied. It asks "Empty the Trash?" with the design's
      body, "Cancel" the default, and "Empty Trash" destructive. Tests: when the button
      shows. Seen.
- [ ] While the Trash is emptied, the row's end shows a spinner and "Emptying…", then
      "Emptying… 500 of 2140", to everyone who sees the Trash, whichever device asked, and
      nowhere else. Restore and Delete Permanently… keep working. After it: "Trash Is
      Empty", or the button again if anything is left. Tests: the row's end by state and
      role. Seen as far as a scratch library is slow enough.
- [ ] Failures: a request not taken says "Couldn't empty the Trash", with Try Again where
      it can help, which does not ask again. One that began and then failed says "The
      Trash could not be emptied completely", once, to an admin, with no button. Tests:
      the toasts, and that a state told again says nothing.
- [ ] Under a narrow window the count gives way to the button or the progress; the two
      questions stay centred, their buttons one above the other when they do not fit.
      Tests: what fits. Seen.
- [ ] A closed window or a lost role with a question open deletes nothing by itself.
- [ ] Quitting waits for a delete or the request to empty on its way, as for the others,
      and not for the emptying itself.
- [ ] Keyboard Shortcuts names Delete's second meaning as the design has it. Strings are in
      the catalogue; the design files say what is built.

## Out of scope

- Anything in `hoard-core` or the server. Android. Deleting several items (M3).
- Cancelling an emptying (the design has none). Issues #315, #328, #329.

## Plan

All in `crates/hoard-gnome/src/`. Rules in functions without GTK, tested.

1. **`item_states.rs`.** `Change::DeleteForGood`: no toast when done, no Undo; it leaves
   every run it is offered in, and an item it was carried out on never comes back
   (`Leaving`); its failure texts; `StateActions::delete`, offered with
   `abilities.delete_for_good` in `Run::Trash`. `ItemStates::ask_delete(subject, then)`
   presents the question over the window and, on "Delete" alone, calls `then` with that
   `Subject`: the id is taken when the question is asked and never looked up again. One
   question at a time. When the role is lost meanwhile the library refuses, and that is
   said. Try Again is `act`, which does not ask.
2. **Grid.** The menu entry `tile.delete`; Delete in `Run::Trash` asks, elsewhere it is
   Move to Trash as now; the held-key guard as it is, and a key repeating into the open
   question does nothing (the default response is Cancel, and Delete is no response).
3. **Viewer.** `state_actions` and `key_actions` give `delete` for an item with `trashed ==
   Some(true)`; unread in the Trash's run counts for the key as in the Trash, elsewhere
   never. After the answer to the question it acts as Restore does: the next position if
   the viewer is still on that item, else it stays where it is. The question takes the
   focus back to where it was when it closes.
4. **The row's end** (`grid/place_row.rs`, `grid/view.rs`). A pure `trash_end(&TrashEmptying,
   abilities, empty: bool) -> End { None, Button, Progress(String) }`; the row holds an end
   widget (a button, or an `AdwSpinner` with a label) and drops the count when both do not
   fit. The window hands `ShellState::emptying` to the grid shown as it does the abilities.
5. **Empty Trash.** Beside `ItemStates`: `empty_trash()` after its question, with
   `pending::app().begin()` around the request; `Failed` for `TrashEmptying` said once, on
   the change to it, to someone with the role.
6. **Strings**, then `cargo xtask strings`. **Docs:** "Delete Permanently" and "Empty
   Trash" say what is built; "Left to the slices that build it" loses what is settled.

A menu whose entries change is popped up a turn after its model is set (`open_menu`): keep
that. Local runs, each with a `timeout`: `cargo test -j 6 -p hoard-gnome --bin hoard-gnome
<module>`, `cargo clippy -j 6 -p hoard-gnome --all-targets -- -D warnings`, `cargo fmt
--all`, `cargo xtask strings`. The implementer starts no app and no server.

## Decisions made here

- Delete Permanently is offered in the viewer only when its run is the Trash, as well as
  the item being trashed (menu and key): never outside the Trash.
- Keyboard Shortcuts, for an admin, puts "In the Trash, Delete Permanently" under Move to
  Trash.
- A delete for good takes down a showing "moved to Trash" toast of the same item.

## State

Approved by the owner, 2026-12-23. Built (858f6477, 0217fc0d); the review's and the trial's
seven fixes are in 584332c5. The independent review has run, once: nothing deletes what no
question named. The fixes were not reviewed again.

The owner decided (2026-12-23): a refusal of Delete Permanently or Empty Trash for want of
the role says "You can no longer delete items permanently".

`finish-slice`, step by step:

1. Acceptance checks: done, on scratch libraries with real keys and clicks. Before the
   fixes: the menu, a held key asking once, deleting from a tile and in the viewer, This
   Item Is Gone, an item restored elsewhere under the question (the question keeps its
   item), Empty Trash of 37 items. On 584332c5: Enter, KP_Enter and Space on the item's
   question and Enter and Space on Empty Trash's, 370 px wide, at once and after a pause,
   and with the window narrowed or widened under the question, delete nothing; Tab then
   Enter deletes the item named; Delete asks again right after a question; an answer that
   does not come gives "Couldn't delete", and Try Again deletes without asking; "Emptying…"
   with its spinner, then "Trash Is Empty" (the scratch database was held for 3 s to see
   it).
2. CI: run 51497819705 on 584332c5 was still going when this was written.
3. Scope: every changed file is accounted for by the plan and the seven fixes.
4. Documentation: gnome-screens.md was brought up to date with each commit.
5. Review: done, every finding fixed; #330 filed for the same fault at quitting.
6. Close out: not done.

For "Not verified": the fixes were not reviewed again; a role that is lost with a question
open, its sentence, the focus when Empty Trash… goes under its question, Delete on an item
just restored and not read again, and the taking down of an old Try Again (tests or reading
only); "Emptying… 500 of 2140" and a failed emptying (tests only); quitting during a delete
(reading only).

## Next step

When every job of run 51497819705 has passed, close the slice (step 6). Then step 4 of
`run-track`: the track built no endpoint, so it adds no core call.
