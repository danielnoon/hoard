# Slice: gnome-selection-actions

- Track: gnome-selection, milestone M3
- Design areas: [gnome-screens.md](../design/gnome-screens.md#the-action-bar), from "The action
  bar" to "More items than have an Undo", "A selection in the Trash", "Selecting in a narrow
  window", and "Empty Trash" for its changes of copy;
  [interaction.md, "A selection"](../design/interaction.md#a-selection);
  [core.md, "A selection"](../design/core.md#a-selection);
  [server.md, "Many items at once"](../design/server.md#many-items-at-once) and "Collections"
- Issues taken: #441
- Model: medium. The hardest decision left: which tiles stay dimmed until the reload that
  follows an action, whose rule step 4 gives.

## Goal

A person can move a selection to the Trash, mark it as triaged, restore it or delete it for
good, from an action bar, a selected tile's menu and the keys, is told what was done, and can
undo what has an Undo.

## Acceptance checks

Tests:

- [x] #441, server: a smart collection's range answers the query it was read by, with items and
      when it is empty; a regular collection's, a place's, a tag's and a search's answers none.
- [x] #441, core: a grid whose items were read by Q1 and whose collection then says Q2 names
      "everything" with Q1, in both orders of the two answers; against the test server, Select
      All and a change after the query was changed by another device answer `ResultChanged`.
- [x] What the bar and the menu offer, for each run (Inbox, Trash, elsewhere) and role.
- [x] Every toast, question and failure of the design's tables, for 1 and for 12 items: text,
      whether it has a button, whether it stays; "No items were changed" for a count of 0; no
      Undo when `can_undo` is false; which selections ask first (`BeyondUndo`), and `TooMany`.
- [x] What is dimmed: from the action to the failure, to an answer of nothing changed, to the
      Undo, and to the reload; for a hand-picked selection and for everything less some.
- [x] A toast that stays goes when any other comes; Ctrl+Z's toast is the one that shows.

Seen in the real app over a scratch library, under a nested compositor (step 9), each with a
screenshot:

- [x] The bar at 1200, 620 and 360 sp in All, the Inbox and the Trash; unavailable with nothing
      selected; a focused tile in the last row is clear of it.
- [x] Move to Trash, Mark as Triaged and Restore, each by the bar, the selected tile's menu and
      (the first two) its key: the mode ends, the tiles dim, the grid reloads with no pill, the
      toast gives the number and stays more than five seconds, and Undo puts back exactly those.
- [x] Ctrl+Z from the grid and from the viewer undoes; in a text entry it does not; it undoes one
      item's toast too; another toast takes the standing one's place.
- [x] A selected tile's menu holds the selection's actions alone; a tile not selected has its own,
      with Select, and acts on itself alone.
- [x] Delete Permanently…: Cancel keeps the mode and the selection; Delete deletes, with the
      row's "Deleting…", and an earlier move's toast goes.
- [x] With the server stopped: the failure toast, the tiles no longer dimmed, Try Again after it is
      back; the same for an Undo, whose toast stays.
- [x] Select All in a smart collection whose query another device changed: "This collection has
      changed. Select the items again.", nothing changed, and the grid reloaded.
- [x] Out of the mode, one item's actions, toasts, Undo and questions are as before.

- [ ] CI's run on the pull request passes.

## Out of scope

- Mark as Sensitive and Not Sensitive, and More Actions, which has nothing in it until then:
  `gnome-sensitive`. Its toasts, questions and #316 too.
- Details, F9 and Ctrl+T: `gnome-selection-details`.
- Add to Collection…, Remove From Collection, Move to Start and End, Combine, Play: their own
  slices (gnome-screens.md names each).
- Undo of an edit of one item's details: no such toast exists.
- A `BeyondUndo` or `TooMany` grid in the running app (more than 100,000 items): functions and
  their tests alone.

## Plan

1. **#441, first, in commits of its own.** `hoard_api::GridRange` gains
   `query: Option<String>` (`serde(default, skip_serializing_if)`), "A smart collection's query,
   by which its items were read; left out everywhere else". `api/collections.rs`, `items`, sets it on
   `GridAnswer::Range` in the read transaction that read the items, for the empty answer too.
   `GridIds` does not change. In the core, `Answer` and `AskedOf` carry it from the first read,
   and `Data::note_everything` names a smart collection with it and never with `saved_query`,
   which stays what a search in the collection is made with. It goes on waiting for the
   collection's kind. A smart collection's range without it (an older library) leaves the query
   out, which the library refuses. Regenerate the API description (`xtask/src/openapi.rs`) and
   what follows from it. server.md ("Collections", "Many items at once") and core.md (rule 10).
2. **`toasts.rs`, new**: `Toasts`, one for the window, cloned as an `Rc` in place of every
   `adw::ToastOverlay` that is the window's (`item_actions`, `item_states`, `viewer/editing`,
   `window`); the dialogs' own overlays stay.
   - `add(&self, toast: adw::Toast)`: takes down a toast that stays (timeout 0) and adds this one.
     Toasts with a timeout queue as they do now.
   - `add_with_undo(&self, toast: adw::Toast)`: the same, and Ctrl+Z presses its button while it
     shows. For one item's Undo, a selection's Undo and an Undo's own Try Again.
   - `press_undo(&self) -> bool`: activates that toast's button as a click does and takes it down;
     false with none.
   - Ctrl+Z is in the grid's key handler and the viewer's, where Ctrl+M is, so that an entry keeps
     its own; it works in and out of the mode and does not repeat. Not an application accelerator,
     which would take it from an entry.
3. **`selection_actions.rs`, new**, the pure part: over the core's `StateChange` (the app's
   `item_states::Change` stays one item's)
   `done_toast(change, count, can_undo) -> SelectionToast { text, button, stays }`,
   `failure(error, what) -> ...`, `question(change, count)` for `BeyondUndo` and `delete_question(count)`,
   and `asks_first(size)`. Texts as the design's tables, plurals by the catalog's `one` and `other`.
   `NotAllowed` is one item's text; `Gone` is a failure like the others.
4. **Dimming** (`Dimming` in `item_states.rs`): beside `Leaving`, a list of selections on their way,
   each `{ serial, of: Arc<Selected>, change, everything: bool, answered: bool }`.
   `dims(id)` is also true for an item one of them `holds` when `change` takes it out of the run
   (`leaves`; a delete for good always does). An entry goes when the command fails, when it
   answers that nothing changed, when its Undo is pressed, and for a delete for good when the library
   has taken it. One answered well goes when no tile shown is held by it, as `Leaving::prune` does,
   and one of `everything` at the first state after the answer with a higher `tiles_version`, since
   it holds items added later too. `Content` keeps those not yet answered, as `on_the_way`, for a page
   made meanwhile. A viewer is not told: the core keeps its run.
5. **Sending**: `SelectionActions` (`selection_actions.rs`), made by the window beside
   `ItemStates`, whose `ask`, toast slot and `failed` it uses (made `pub(crate)`; `ask` takes the
   response's appearance, and `Question.body` stays static). Each command holds a
   `pending::app()` guard.
   - `act(change, of: Arc<Selected>, size, grid: Arc<GridModel>)`. `TooMany`: the toast alone, the mode and the
     selection kept, the limit from `hoard_api::SELECTION_IDS`. `BeyondUndo`: the question; on its action, go on. Otherwise the
     mode ends at once, the tiles dim, `change_selected` is sent, and the toast follows the
     answer: never before it, unlike one item's.
   - A selection is taken (`GridModel::selected()`) when the action is, before the question, so the
     question's number and what is done are of the same items. Cancel leaves the mode.
   - Undo is `ShellModel::undo` with the `Changed`: 0 put back says "No items were changed"; a
     failure stays, with Try Again, and is Ctrl+Z's.
   - Try Again of an action sends the same `Selected` again and dims its tiles again.
   - `ResultChanged`: its toast, and `grid.reload()`.
   - Delete Permanently… always asks; on "Delete" the toast of an earlier move to the Trash goes
     (one item's or a selection's), the mode ends, and `delete_selected_for_good` is sent. No toast
     when it is taken.
6. **The bar**: `action_bar.rs`, new: `ActionBar::new(on_action)`, `widget()`, `set_width(Width)`,
   `show(Option<Shown { count, offered: StateActions }>)`. A `GtkActionBar`, bottom bar of the
   content's `AdwToolbarView`, set by `Content::refresh_selecting`. `item_states::offered(run,
   abilities)` says which buttons there are. Labels at 500 sp and wider, icons with tooltips under
   it; Restore and Delete Permanently… keep theirs. While it is revealed a toast shows above it: a
   class on the window's toast overlay whose rule gives the toast a bottom margin.
   The mode also ends when the last selected tile is taken out (decision 0212), so the bar is there with
   nothing selected only after Select Items.
   When the mode ends by an action the focus goes to the grid, at its position.
7. **The menu and the keys** (`grid/tile_menu.rs`, `grid/view.rs`): `tile_menu::selection(offered)`,
   a menu of the state section alone, when the tile is selected; the actions of the group then act
   on the selection, and on the tile otherwise. The target decides: `Target::Selection`. If the mode
   ended while the menu was open nothing is done. Delete and Ctrl+M while selecting act on the
   selection, not when held, and do nothing with nothing selected or where they are not offered.
   `PageEvents` gains `selection_action: Box<dyn Fn(StateChangeAsked)>`, one enum for the bar, the menu
   and the keys, delete for good included.
8. **The Trash's row and copy**: "Deleting…" and "Deleting… 500 of 2140" in place of "Emptying…"
   (the catalog's `emptying`, `emptying_count`, renamed), and "Some items in the Trash could not be
   deleted" in place of `trash_not_emptied`'s. The core already reloads the Trash when the job ends.
9. **Seeing it**: as `gnome-selection-mode` did, with Weston, Xwayland and an XTEST driver in the
   scratch directory (the last slice's scripts are in
   `/tmp/claude-1000/s/343113767001/scratchpad/impl-mode`: `up.sh`, `app.sh`, `drv.py`; copy them,
   use new data directories), the debug server over a scratch library and `hoard-dev seed`. Never the
   owner's desktop, app or library. "Another device" is `hoard-dev` or `curl` against the scratch
   server. One build at a time, `-j 4`, each with a time limit; stop every process you start.
10. **Strings and keys**: every text above in the catalog, then `cargo xtask strings`. Keyboard
    Shortcuts, Selection: "Undo" (Ctrl+Z), after Select All.
11. **Documents**: gnome-screens.md says what is built of the sections above and of "Empty Trash" and
    "Not confirmed" (the bar under the grid, toasts that stay); gnome.md the toasts, the bar and the dimming;
    interaction.md and core.md what is built on GNOME.

## Decisions made here

- #441 is fixed here, before the first action on a selection exists (owner, 2026-12-31).
- The development copy may be shown on the owner's desktop after the slice, by the orchestrator and
  not the implementer (owner, 2026-12-31).

## State

Approved by the owner, 2026-12-31. Steps 1 to 11 are built and committed. Departures so far: the file wait's toast is not one that "stays" (`Toasts::add_progress`),
so that another toast does not take its Cancel away; and "everything" less some dims only in
grids of the place it was taken from, since it holds every other item too.

`finish-slice`, 2027-01-01: main (0f690bce) is merged in and the branch pushed (854ff393). Step 1, the
orchestrator compared every screenshot with its check: all match. In `d_done` three items are gone and not
two: the driver's first try pressed Delete with the focus on the bar, which does nothing, and its click then
selected a third. Steps 2 (CI) and 5 (the review of 0597f725..088da953) are running.
For "Not verified": touch; the `BeyondUndo` question and `TooMany` in the app; "Deleting… N of M" in the app; a toast
above the bar at 360 sp.
To settle with the review's findings: Ctrl+Z where an empty page has taken the grid's place; Delete and
Ctrl+M with the focus on the bar after Cancel; the title cut to "1 Se…" at 360 sp with three window buttons.

The review ran, 2027-01-01. Filed: the title at 360 sp, and an entry of everything that may outlive its
reload. Dropped: Delete and Ctrl+M with the focus on the bar, which the design gives to the grid alone.

## Next step

Fix round after the review, for the implementer (not reviewed again):

1. An entry of `everything` dims only in a grid of the same place **and the same search** (none, or the same
   query and scope), since `holds` is true of every other item too: `Taken` and `Selections::out` in
   `item_states.rs`, and what a page made meanwhile is given. Tests: Select All in a search of the Inbox, then
   the Inbox itself, another search of it, and an Everywhere search.
2. Ctrl+Z after an action has emptied the grid. Its handler moves from the grid's view to the main window
   (bubble phase, not an accelerator), and does nothing while the focus is in a text entry or text view, even
   one with nothing to undo, or while a dialog is open. The viewer's goes too if the window's then serves it.
   The pure condition has a test. gnome-screens.md, gnome.md and interaction.md say "while the message shows, except
   in a text entry".
3. The toast of a failed Undo of a move to the Trash, one item's or a selection's, goes with Delete
   Permanently… as the move's own toast does. A test of which toasts go.
4. gnome-screens.md, "Not confirmed": what this slice built and saw is taken out of "Of what is not built". That a
   toast's close button can be reached by keyboard stays open.
5. The toast's margin over the bar is there only while the bar is on the screen: not under an open viewer.
6. Tests of the keys while selecting in the Trash (Delete deletes for good) and outside the Inbox (Ctrl+M does
   nothing).
7. `act` does nothing and says nothing when `grid.selected()` is none (Select All in a collection whose
   kind is not read yet). Make the bar's buttons unavailable meanwhile if the grid's next state brings them
   back by itself; if it does not, leave it and say so in the report.

Seen in the app, each with a screenshot: 1 (library paused), 2 in the Inbox emptied by Select All and with the
focus in the search entry, 3, and 5.
