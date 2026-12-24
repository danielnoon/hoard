# Slice: gnome-trash-place

- Track: gnome-trash-inbox, milestone M2
- Design areas: [gnome-screens.md, "The Trash"](../design/gnome-screens.md#the-trash) (its
  opening, Its grid, Restore, The Trash's viewer, The narrow window 1 and 2), "The row
  above the grid", "View options", "States", "Details"; [gnome.md](../design/gnome.md),
  "Grid", "Navigation"; [core.md, "An item's state"](../design/core.md#an-items-state)
  (used as it is). Pictures: trash, trash-states (1), trash-viewer, item-states-narrow.
- Issues taken: none
- Model: medium. The design settles what a person sees; the hardest decision left is where
  the sidebar goes when the Trash's row comes and goes with the role, settled in step 1.

## Goal

Someone who may triage opens the Trash from the sidebar, looks through what is in it, and
restores an item from its tile or from the viewer.

## Acceptance checks

"Test" is a unit test in `hoard-gnome`, run by CI. "Seen" is the orchestrator's, on a
scratch library with real keys and clicks.

- [ ] The sidebar's first section ends with Trash for someone with `see_trash`, and for
      nobody else. When the role is lost with the Trash chosen, the app goes to All.
      Tests: the rows, the kept place. Seen (the row).
- [ ] The Trash is a place like any other for Back, Forward and reopening where the app
      was left; its row is chosen again after a restart. Tests. Seen.
- [ ] The header shows "Trash" where the search entry is, at every width; Ctrl+F,
      Shift+Ctrl+F and typing in the grid do nothing, and the narrow header has no search
      button. Leaving it brings the entry back. The add button stays, and files added
      there go to the Inbox. Seen, narrow included.
- [ ] The order is most recently trashed first. View Options lists Date Trashed first, in
      the Trash alone, with Newest First and Oldest First, then every other order; each
      can be chosen and come back from. Tests. Seen.
- [ ] The row above the grid has the count at its start, dimmed ("214 items"), and stays
      above the state pages. Tests: the count's text. Seen.
- [ ] Empty: "Trash Is Empty". Test. Seen.
- [ ] A tile's menu ends with Restore, and has neither Mark as Triaged nor Move to Trash;
      Delete and Ctrl+M do nothing on a tile or in the viewer. Tests. Seen.
- [ ] Restore from a tile: it dims, the grid reloads without it, no toast; the item is back
      in its places, and in the Inbox if it was not triaged. A failure says "Couldn't
      restore “name”" with Try Again. Tests: what leaves (built). Seen.
- [ ] The Trash's viewer: "Restore", a button with its label, where the check mark and the
      bin are elsewhere, once the item is read; the item menu ends with Restore. It goes to
      the next item, the run not moving; back to the grid when it was the last. Stepped
      back to, the item shows as any does, with Move to Trash in Restore's place (and the
      check mark if it is in the Inbox), and its details can be edited again. Tests: what
      is offered. Seen, at 360 px too.
- [ ] The details of an item in the Trash only show, for everyone; Ctrl+T does nothing; a
      chip still goes to its tag. Test. Seen.
- [ ] Strings are in the catalogue; gnome.md no longer says that the app never shows the
      Trash, and gnome-screens.md says what is built.

## Out of scope

- Delete Permanently, Empty Trash and its progress, Delete in the Trash:
  `gnome-delete-for-good`. The row keeps room for them and shows nothing yet.
- Anything in `hoard-core`. Android. Issues #315, #328, #329.

## Plan

All in `crates/hoard-gnome/src/`. Rules in functions without GTK, tested.

1. **Sidebar** (`sidebar.rs`). `Place::Trash` after Tags, `user-trash-symbolic`;
   `Rows::trash` from `see_trash`; `places(rows)` holds it only then. The core reads the
   role after the start, so a Trash restored from the last run is chosen as a collection
   not read yet is: `follow_row` gives `Pending` until the row is there. `keep` gives All
   for a Trash whose row went *after having been there*; `restored_by` already gives All
   for a grid that answers `NotAllowed`. `restore` keeps the Trash.
2. **Navigation** (`navigation.rs`, `window.rs`). `Top::Trash`; `top_of`, `core_place`,
   `title_of`. No parent, no path.
3. **Header** (`window.rs`). A pure `searchable(place)`, false for the Trash. When it is
   false the header's title is an `AdwWindowTitle` with the place's title in the entry's
   place at every width, and the entry, the search button and the scope are hidden;
   `open_search` and `typed` return at once, beside the check on the entry's sensitivity.
   Coming into the Trash with a search open leaves it as going to any place does.
4. **The row above the grid** (`grid/place_row.rs`, `navigation.rs`). For the Trash the
   count is at the start, in the dimmed style, in place of the path; it gives way to what
   stands at the end when both do not fit (nothing stands there in this slice).
5. **Order** (`grid/order.rs`). The target `trashed`, offered first where
   `state.trashed_order`; `offers_orders` has the Trash; `choose` gives `Trashed {
   descending: true }`.
6. **Grid** (`grid/view.rs`, `grid/tile_menu.rs`). `PageKind::Trash` and its empty page;
   `item_states::StateActions` gains `restore`, offered in `Run::Trash` with the role. The
   tile menu's last section holds it; the action `tile.restore`.
7. **Viewer** (`viewer/mod.rs`, `viewer/shown.rs`, `viewer/details.rs`). `state_actions`
   gives `restore` for an item read with `trashed == Some(true)` and the role; the header
   button and `viewer.restore` follow it. Restore acts by the path of the other two
   (`ItemStates::act`, then the next position). A page's own Restore button (In the Trash)
   stays as it is: there the viewer stays on the item. The details' form and Ctrl+T ask
   `edits(state, abilities, run)`: the role's `edit`, and the item not in the Trash; not
   read yet in the Trash's run counts as in it.
8. **Strings**, then `cargo xtask strings`. **Docs** as the last check says.

A menu whose entries change is popped up a turn after its model is set (`open_menu`): keep
that. Local runs, each with a `timeout`: `cargo test -j 6 -p hoard-gnome --bin hoard-gnome
<module>`, `cargo clippy -j 6 -p hoard-gnome --all-targets -- -D warnings`, `cargo fmt
--all`, `cargo xtask strings`. The implementer starts no app and no server.

## Decisions made here

None yet.

## State

Approved by the owner, 2026-12-23. Built (009a0e66..b746f7f5). The orchestrator ran every
"Seen" check on a scratch library with real keys and clicks, 2026-12-23, 370 px wide
included: all hold. Not seen: a role that may not triage, or that is lost (tests only), a
Restore that fails, and files added while the Trash is shown. The independent review has
run, once; its findings are below. The fixes are not reviewed again: that goes under
"Not verified".

## Next step

The implementer fixes these in one round, each rule with a test where it has no GTK, then
runs the crate's tests and lints and commits.

1. **The chosen row goes with a viewer open** (`window.rs`, `row_changed`, `viewer_closed`):
   the role lost over the Trash, or a collection deleted elsewhere. The content goes to All
   under the viewer, which stays; closing it then scrolls All to a position of the place
   that is gone. Close the viewer first, without revealing its tile, as
   `follow_from_viewer` does.
2. **Back and Forward reach the Trash after the role is lost.** When `see_trash` goes from
   true to false, the visits of the Trash leave the history (not at the start, when the
   role is not read yet). A row waited for is forgotten when the chosen place moves by
   itself, so that a role that returns moves nothing. Put "waited for, chosen and rows
   give chosen and waited for" in one pure function and test the sequence: waited for while
   the role is unread, chosen once, All when the role goes, nothing when it returns.
3. **Text typed in the tag entry outlives a change of form** (`viewer/details_pane.rs`,
   `choose_form`): the form that only shows empties the entry too.
4. **Focus on Back into the Trash from the search entry**: the entry is hidden while it has
   the focus. The grid takes the focus then.
5. **Design files**: the row above the grid is in the Trash too, with the count at its start
   (gnome-screens.md "The row above the grid", gnome.md on `grid/place_row.rs`); the
   header has three state buttons, one with a label; the Trash has no Up.
6. **Tests**: the viewer's item menu ends with Restore; `Acted` with Restore; the count
   leading in the Trash's row, as far as it is a rule without GTK.
