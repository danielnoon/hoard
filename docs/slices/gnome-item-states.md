# Slice: gnome-item-states

- Track: gnome-trash-inbox, milestone M2
- Design areas: [gnome-screens.md, "An item's state"](../design/gnome-screens.md#an-items-state)
  (all of it), "The tile's menu", "Header", "The two menus", "Pointer and keys" and
  "States" of the viewer, "Keyboard Shortcuts and About", "Background and quitting",
  "Left to the slices that build it" (its last item);
  [interaction.md, "Acting on an item's state"](../design/interaction.md#acting-on-an-items-state)
  and "A library that changes";
  [core.md, "An item's state"](../design/core.md#an-items-state) (what the core offers:
  used as it is, not changed); [gnome.md, "Grid"](../design/gnome.md#grid);
  decisions [0083](../decisions/0083-how-the-gnome-app-acts-on-one-items-state.md),
  [0091](../decisions/0091-a-reload-under-a-viewer-keeps-the-departed.md)
- Issues taken: #323
- Model: medium. The design settles what a person sees and this plan settles the parts;
  the hardest decision left is keeping the tile's dimming and the viewer's own record of
  what left the run right through an undo and a failure, both kept in pure functions.

## Goal

Someone who may triage moves an item to the Trash and marks one triaged, from its tile
and from the viewer, with the keys, the toast and its Undo, and nobody else is offered it.

## Acceptance checks

"Test" is a unit test in `hoard-gnome`, run by CI. "Seen" is the orchestrator's: a debug
build on a scratch library, driven with real key presses and clicks.

- [ ] A tile's menu ends with a section of its own: Mark as Triaged (Ctrl+M) and Move to
      Trash (Delete) in the Inbox and a search of it in its own scope; Move to Trash alone
      elsewhere; neither for a role that may not triage, nor on a folder. Tests: what is
      offered, by place, scope and role. Seen.
- [ ] Delete and Ctrl+M do the same for the focused tile. Held down they act once. They do
      nothing for a role that may not triage, and Ctrl+M nothing outside the Inbox. Seen.
- [ ] The tile dims to half its opacity at once, takes no click, key or menu, and is gone
      when the library has answered, the scroll kept and no pill shown; the focus is on the
      tile that took its position, or on the last. A failure undims it. Tests: the set of
      tiles on their way out through begun, answered, failed, undone. Seen, the last tile
      of the grid included.
- [ ] The toast shows at once: "“name” moved to Trash" / "“name” marked as triaged" with
      Undo, or "Item moved to Trash" / "Item marked as triaged" for an item with no name;
      a newer action's takes its place, and it is still there after leaving the viewer. A
      name holding `&` or `<` shows as it is. Tests: the texts. Seen.
- [ ] Undo restores, or puts back in the Inbox, and the item is back in the grid. In the
      viewer it was made in, while open, the viewer also goes back to the item. Seen.
- [ ] In the viewer the header has the check mark while the item is in the Inbox and the
      bin while it is not in the Trash, before Details, once the item is read; the item menu
      ends with the same two; Delete (focus on the media or header) and Ctrl+M (anywhere)
      do the same. In the details Delete is the row's own. Tests: what is offered, by
      state and role. Seen.
- [ ] After a move to the Trash, and after a mark in a run of the Inbox, the viewer shows
      the nearest item after that has not left the run, else the nearest before, else goes
      back to the grid; position and count stay. A mark elsewhere stays on the item, whose
      check mark goes. Tests: the choice of the next position. Seen, three in a row
      included.
- [ ] Stepped back to, a trashed item shows "In the Trash", "This item was moved to the
      Trash" and Restore, keeps its title and position, its details show nothing, and no
      button, menu section or key acts on its state; Restore brings it back in place with
      no toast. The same page shows when another device trashes the open item. A video or
      sound stops. Tests: the page for the state. Seen.
- [ ] With the details open, Ctrl+T, a tag, Ctrl+M: the text typed in a row is saved to
      its item and the focus is in the next item's tag entry. Seen.
- [ ] Back in the grid the focus is on the tile of the item last shown, or on what took
      its position, scrolled into view, with no pill. Seen.
- [ ] Failures say what [When it fails](../design/gnome-screens.md#when-it-fails) gives,
      with Try Again only for `NoAnswer` and `Failed`; an action that failed after its Undo
      was pressed says nothing and neither does the Undo. Tests: the toast by error and
      action, and when an answer says nothing. Seen for an answer that does not come (the
      scratch server stopped).
- [ ] Quitting waits for a change on its way as it does for an edit (the same count).
- [ ] Keyboard Shortcuts lists the two keys under Library and Viewer for someone who may
      triage, and for nobody else.
- [ ] #323: with the viewer open, a change from another device does not reload a grid that
      is at its top; once the viewer is closed the pill shows, or the grid reads itself
      again quietly at its top. Test: `Changes`. Seen.
- [ ] Strings are in the catalogue and the generated files current; the design files say
      what is built, and the last item of "Left to the slices that build it" is settled for
      what this slice answers.

## Out of scope

- The Trash as a place, the tile's Restore, the Trash's viewer: `gnome-trash-place`.
- Delete Permanently, Empty Trash, Delete in the Trash: `gnome-delete-for-good`.
- Android. Anything in `hoard-core`. Issue #315's gaps.
- Acting on several items (M3).

## Plan

All in `crates/hoard-gnome/src/`. Rules go in functions without GTK, tested, as
`shown.rs`, `editing.rs` and `navigation.rs` do; widgets call them.

1. **`item_states.rs`, new: the actions, their toasts and their Undo.**
   - `enum Change { Trash, Restore, Triage, ReturnToInbox }`, with `undo(self) ->
     Option<Change>` (Trash → Restore, Triage → ReturnToInbox, else none).
   - `struct Subject { id: String, name: Option<String> }`; an empty or blank name is none.
   - Pure: `done_toast(change, name) -> Option<String>` (Trash and Triage only);
     `failure_toast(&StateError, change, name) -> Option<ToastText>` with `ToastText { text,
     retry }` as `editing.rs` has it: `NotAllowed` has its own sentence, `Gone` none,
     `NoAnswer` and `Failed` retry, the rest the "Couldn't…" text without a button.
   - Pure: `enum Run { Inbox, Trash, Elsewhere }`, `run_of(&GridState) -> Run` (a search
     is the Inbox's only when it is in the Inbox and not `everywhere`), and
     `leaves(run, change) -> bool` as core.md's "An item leaves" has it.
   - Pure: `struct Leaving`, the ids a grid shows dimmed: `begin(id)`, `answered(id)`,
     `failed(id)` / `returned(id)` take it out, `contains(id)`, and `prune(still_shown)`,
     which forgets the *answered* ids no tile shows any more (an answered id stays dimmed
     until the reload has taken its tile, so that it does not flash back).
   - Pure: `next_position(position, count, left: impl Fn(u64) -> bool) -> Option<u64>`:
     the nearest after that is not left, else the nearest before.
   - `struct ItemStates` (one per window, beside `ItemActions`; made in `Window::set_core`
     with `core.shell()` and the window's toast overlay): `act(self: &Rc<Self>, change,
     subject, undone: Option<Rc<dyn Fn()>>)`. It takes `pending::app().begin()` as `Edits`
     does, tells `on_stage: Box<dyn Fn(&str, Change, Stage)>` with `Stage::{Begun, Done,
     Failed}`, shows the toast at once, spawns the command, and meets the answer.
     `Gone` is told as `Done`: the item is not there.
   - **Undo:** pressing it sends the inverse through the same path (no toast of its own),
     then calls `undone`. An action answered with a failure after its Undo was pressed says
     nothing; the Undo says its failure only if the action was carried out, whichever
     answer is met first (a `oneshot` from the action's task to the Undo's). Undo's Try
     Again is of the Undo.
   - **Try Again** is `act` again with the same change and subject: dimming and toast as
     the first time, but the viewer does not step.
   - **The toast:** `use_markup(false)`, `ToastPriority::High`, so that it shows at once
     over a toast that is waiting; the previous toast of `ItemStates`, a failure's
     included, is dismissed first. Closures hold weak references, so that a toast left up
     keeps no viewer alive (a stray `ItemViewer` keeps the grid as it was).
2. **Held keys.** `tag_entry::Held` as it is, one for the window: a capture-phase key
   controller on the window records presses and releases (it runs before the grid's and the
   viewer's own), cleared when the window stops being active. The grid and the viewer ask
   it whether this press repeats, and swallow a repeated Delete or Ctrl+M. One for the
   window, since the focus moves between the press and the release.
3. **The grid** (`grid/view.rs`, `grid/tile.rs`, `grid/tile_menu.rs`).
   - `PageEvents` gains `state_action: Box<dyn Fn(Change, Subject)>` (the tile's name is
     `GridItem::title`, already the title or the file name).
   - `GridPage::set_abilities(Abilities)`, called where `set_can_add` is and when a page is
     made, the waiting search's page included.
   - The tile menu gets the section, its entries `hidden-when: action-disabled` as the add
     menu's New Collection is; the actions `tile.triage` and `tile.trash` are enabled by
     `offered(run, abilities)` when the menu opens and when the role changes.
   - Keys in the view's capture handler: Delete and KP_Delete with no modifier, Ctrl+M
     (either case). They act on the tile with the focus, an item only.
   - `Leaving` is the page's, shared with the factory; a leaving tile has the class
     `hoard-tile-leaving` (opacity 0.5 in `style.css`) set in `fill`, which every recycled
     tile goes through. `open_with`, `open_menu`, Copy and the two keys ignore one.
     `stage(id, change, stage)` updates it by `leaves(run, change)` and refills the live
     tiles; `take` prunes; the user's own reload forgets the answered ones.
   - Focus: when a state shortens the list and the focus was on a tile past the new end,
     it goes to the last tile. Elsewhere the position keeps it.
   - #323: `GridPage::set_covered(bool)`, set while the viewer is open; `Changes::take`
     gets "at its top and not covered".
4. **The viewer** (`viewer/mod.rs`, `viewer/shown.rs`).
   - `shown::Page::Trashed`, for `ViewerStatus::Trashed`, drawn by `show_status` with
     `Action::Restore`. A state that turns `Trashed` or `Gone` stops the player and
     forgets what was played, so that Restore plays it again.
   - Pure in `shown.rs`: `state_actions(&ViewerState, Abilities) -> StateActions { triage,
     trash }` for the buttons and the menu: only with the role, `Ready` or `Loading`, and
     `in_inbox == Some(true)` / `trashed == Some(false)`. The keys use it too, but for an
     item not read yet (`None`), where Delete acts and Ctrl+M acts in a run of the Inbox.
     A failed read offers nothing; an item that was read and whose file cannot be shown
     offers both.
   - Header: two buttons packed after Details at the end, so that they sit before it, the
     check mark first; `focus_on_click(false)`. One that hides with the keyboard's focus in
     it gives the focus to the media, or the page's keys would be lost.
   - Item menu: a last section, `viewer.triage` and `viewer.trash`, `hidden-when:
     action-disabled`.
   - Keys in `ViewerPage::key`: Delete is left to the details when the focus is there;
     Ctrl+M joins `add_tags` and the steps among the keys that act from the details. Both
     are left to an open menu.
   - Acting: `save_typed`, then `ItemStates::act` with an `undone` that, through a weak
     reference, goes to the position the action was made at; then, if the item leaves the
     run and it is a first try, go to `next_position` (closing the tag suggestions and
     moving the focus off a chip as `step` does), or pop. The page keeps the ids that left
     its run, updated by `stage`; a position is looked up as the grid's tile at `position +
     (tile - position)` through the model. A tile not loaded counts as not left.
   - The state shown lags the core's by one turn of the main loop: an item acted on that
     is still shown is not acted on again until another is shown, or the action failed or
     was undone. A mark made where the item stays hides the check mark at once.
   - Leaving: `viewer_closed` and `follow_from_viewer` in `window.rs` read `tile_after`
     from the core's viewer (`ItemViewer::state`), before the page is dropped, in place of
     `tile`.
5. **The window** (`window.rs`): `ItemStates` beside `actions`; `on_stage` goes to the grid
   shown and to the viewer open; `shell_changed` passes the abilities on.
6. **`dialogs::shortcuts(edit, triage)`** and `application.rs`'s cell for it.
7. **Strings** in `strings/catalog.toml` beside the edits' toasts, then `cargo xtask
   strings`. The copy is the design's, in the catalogue's sentence case with `label = true`
   where it is a label.
8. **Docs:** gnome-screens.md's sections above say what is built (the modules, the held
   key, the dimming, the header button's focus), and lose "designed" where it is built;
   gnome.md's Grid says the covered grid and the leaving tiles; core.md's sentence that
   GNOME shows `Trashed` as `Gone` now names Android alone.

Local runs, each with a `timeout`: `cargo test -j 6 -p hoard-gnome --bin hoard-gnome
<module>`, `cargo clippy -j 6 -p hoard-gnome --all-targets -- -D warnings`, `cargo fmt
--all`, `cargo xtask strings`. The implementer starts no app and no server.

## Decisions made here

None yet.

## State

Approved by the owner, 2026-12-23, with #323, and with leave to show the development
copy's window on their desktop after each slice of this track.

Built (`c9966840`, `9cf17646`). The orchestrator ran every "Seen" check on a scratch
library with real keys and clicks, 2026-12-23: all hold but the tile menu's (first item
below). Not seen: a role that may not triage (tests only), and quitting during a change.
The independent review has run, once; its findings are below. The fixes are not reviewed
again: that goes under "Not verified".

## Next step

The implementer fixes these in one round, each rule with a test where it has no GTK, then
runs the crate's tests and lints and commits.

1. **The tile menu is cut off (seen).** The first time it opens after what it offers has
   changed (All, then the Inbox, and back), it keeps its former height: Move to Trash is
   clipped until it is opened again. Do not rely on `hidden-when` in the tile's menu:
   build the item menu's model from what is offered now, before it is set and popped up.
2. **The run is that of the tiles shown**, not of the search asked for: `everywhere`
   changes at once while the last good result stays, for good when the text has a mistake.
   `GridPage` keeps the run of the tiles it shows, taken from a state only when there is no
   search or the search's answer is its results, and hands it to the viewer it opens.
   A pure function over `GridState`, tested.
3. **`Leaving` keeps, for each id, what was done to it and the newest command's serial**,
   and works out from the run it is asked for whether the item is on its way out, so that
   these hold (tests for each):
   - the run changes between `Begun` and the answer: nothing stays dimmed for good;
   - an Undo or a Restore that failed after its action was carried out: the item has still
     left the run;
   - marked in the Inbox, then trashed, then restored: it has still left the Inbox;
   - Delete, Undo, Delete before the first answer: a late answer to an earlier command
     changes nothing for the newer one. The viewer's `acted` follows the same serial.
4. The viewer opened over a grid with items on their way out starts with them as left.
5. Only the person's own reload (F5, Ctrl+R, Try Again, the pill) forgets the answered
   ids, not the page's quiet one.
6. `Repeats` keeps the set of keys that are down: a Shift tapped while Delete is held does
   not make the next repeat a new press. Tested.
7. An Undo in the viewer leaves the focus as a step does (`leave_focus`) before it goes to
   the item.
8. Restore of an item takes down the "moved to Trash" toast of that same item, if it is
   still up: its Undo has nothing left to do (seen).
9. Tests for the viewer's rule that an item acted on is not acted on again, and for the
   focus going to the last tile, as pure functions.
