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

Approved by the owner, 2026-12-23. Built (858f6477, 0217fc0d). The orchestrator tried it on
a scratch library with real keys and clicks, 2026-12-23: the menu, the question from a tile
and in the viewer, a held key, Cancel by Enter in a wide window, an item restored elsewhere
under the question, This Item Is Gone, a library that does not answer, Empty Trash. Two
faults came of it, 1 and 2 below. The progress in the row was too quick to be seen. The
independent review has run, once: nothing deletes what no question named. The fixes are not
reviewed again: that goes under "Not verified".

The owner decided (2026-12-23): a refusal of Delete Permanently or Empty Trash for want of
the role says "You can no longer delete items permanently".

## Next step

The implementer fixes these in one round, each rule with a test where it has no GTK, then
runs the crate's tests and lints and commits.

1. **In a narrow window Enter deletes for good (seen: an item was lost).** Narrowed,
   `AdwAlertDialog` builds its other button layout; Cancel loses the focus and two frames
   later GTK gives it to Delete (libadwaita 1.10.0). Both questions, two guards:
   - until the person has moved the focus in the question themselves (Tab, Shift+Tab, an
     arrow), Enter, KP_Enter and Space answer Cancel, whatever has the focus: a key
     controller of the dialog in the capture phase over a pure rule, tested;
   - the focus goes back to `dialog.default_widget()` when it lands on another button and
     the person did not move it, so that the ring is on Cancel. Follow the focus itself
     (the root's `focus-widget`), not a number of frames.
2. **After a question every other Delete is ignored (seen).** The key's release does not
   reach the window while the question opens, so `Repeats` takes the next press for a
   repeat. When a question closes, the keys held are forgotten.
3. **The refusal** for want of the role: the owner's sentence, for both, in the catalogue
   and in "When it fails".
4. **Delete on an item this viewer has just restored, before it is read again**, offers no
   Delete Permanently: `delete` is dropped for an unread item that has left the run.
5. **Empty Trash… goes while its question is open** (emptied from another device, the role
   lost): when the question closes and the button is not there, the grid takes the focus.
6. **An old failure's Try Again**: "Couldn't delete “A”" is dismissed when a newer command
   names A; "Couldn't empty the Trash" when `emptying` becomes `Running`.
7. **Tests**: which change the viewer's Delete key asks for, as a pure function; the
   responses (Cancel the default and Escape's, only the other one acts) as data the test
   reads.
