# Slice: gnome-selection-mode

- Track: gnome-selection, milestone M3
- Design areas: [gnome-screens.md, "Selecting"](../design/gnome-screens.md#selecting) from its
  start to "Pointer and keys while selecting", with "Selecting in a narrow window",
  "Keyboard Shortcuts and About" and "Not confirmed";
  [gnome.md, "Grid"](../design/gnome.md#grid);
  [interaction.md, "A selection"](../design/interaction.md#a-selection);
  [core.md, "A selection"](../design/core.md#a-selection) (built, read only)
- Issues taken: none (#441 is `gnome-selection-actions`', see "Decisions made here")
- Model: large. The hardest decision left: keeping GTK's own selecting, focus and gestures
  out of the way of the app's, in one grid that must go on behaving as in M2 out of the mode.

## Goal

A person who may act on a selection can select items in any grid by pointer, keyboard,
menu and header, sees what is selected, and leaves the mode again; nothing acts on the
selection yet.

## Acceptance checks

Unit tests (named here by what they show; no test in this crate initialises GTK, so the
logic is in functions without it):

- [ ] What a click does, for every combination of button, Ctrl, Shift, selecting or not,
      item or folder tile, and allowed or not (the table in step 3).
- [ ] Where Shift with each movement key goes, with and without folder tiles and fillers, at
      the grid's ends, and in a right-to-left layout.
- [ ] What a rubber band adds, from GTK's two sets, for no modifier, Ctrl, Shift and an
      empty sweep; and list positions to core positions and back, over fillers.
- [ ] The header's title for 0, 1, 12 and 1204; who may select; where nothing begins
      selecting (Tags, a grid with no items, a role that may not); when `range_lost` is told.
- [ ] The tile's menu ends with Select in a section of its own when offered, and has none
      otherwise; Keyboard Shortcuts' Selection section is there only for someone who may select.

Seen in the real app over a scratch library, under a nested compositor, with real pointer
and key events (step 8), each with a screenshot:

- [x] Each way in of "Entering and leaving" but the long press, and each way out of it: Escape
      from the grid and from the header, Cancel, a sidebar row, the path bar, Alt+Up, Back.
- [x] A click toggles and does not open, a double-click toggles once and does not open, a
      middle click and Enter open the viewer and Escape comes back to the same selection.
- [x] Arrows move the focus and select nothing; Shift+click and Shift with arrows, Home, End,
      Page Up and Page Down add a range; a folder tile takes no click, is dimmed and has no mark.
- [x] A rubber band begun in a gap, in the margin and beneath the last row selects what it
      touched, adds to what was selected, and scrolls the grid at its edge; a drag begun on a
      tile does nothing, and neither opens nor toggles the tile on release.
- [x] Select All, then a tile taken out: the title goes to the grid's count and one less.
- [x] The selection lasts through Ctrl+R, Ctrl+Plus and a resize from 1200 to 360 sp, and the
      header at 1200, 620 and 360 sp is as "The header while selecting" says.
- [x] Typing, Ctrl+F and Shift+Ctrl+F do nothing while selecting, also after the viewer was
      opened and closed; out of the mode they do what they did.
- [x] Out of the mode a click, a double-click on a folder, Enter, the arrows over fillers and
      the tile's menu behave as before.
- [x] Every point of "Not confirmed" about selecting that this slice meets is written down as
      confirmed, or as found otherwise, with the date.

Added by the owner's feedback, 2027-01-01 (step 11), with tests and a screenshot of each that shows:

- [x] A rubber band takes a tile from 20% of its width and 20% of its height and not under, on
      either axis alone neither; what is tinted while it goes is what is selected on release, also
      after the grid scrolled under it.
- [x] Taking out the last selected item, by a click, Ctrl+click or Space, ends the mode, with the
      focus on its tile; so does moving the only selected item to the Trash from the viewer. Select
      Items begins with nothing selected and stays. After Select All, taking out every tile ends it.

- [ ] CI's run on the pull request passes.

## Out of scope

- The action bar, Delete and Ctrl+M on a selection, the menu of a selected tile, toasts with
  Undo, Ctrl+Z: `gnome-selection-actions`. Until then Delete and Ctrl+M do nothing while
  selecting, and a selected tile's menu is one item's without Select.
- The sensitive badge and marking: `gnome-sensitive`. F9, Ctrl+T, Details and the pane:
  `gnome-selection-details`; F9 keeps toggling the narrow sidebar until then.
- Selecting collections: `gnome-select-collections`. Dragging a tile: `gnome-collections-drag`.
- Any change to the server, or to `hoard-core` but step 11's.

## Plan

What GTK 4.24.1's source says (read 2026-12-31: `gtklistbase.c`, `gtkgridview.c`,
`gtklistfactorywidget.c`, `gtklistitembase.c`, `gtklistitemmanager.c`), which the plan rests on:

- The view asks `is_selected` for each tile widget it has, when it binds one and when
  `selection-changed` covers it, and never the whole list but at the end of a rubber band.
- A click, Space and plain or Shift arrows select through the action `listitem.select`, or
  `list.select-item` from the click, both of which do nothing for a `GtkListItem` whose
  `selectable` is false. The focus still moves, and a click still focuses the tile it presses.
- The rubber band does not look at `selectable`. It asks nothing while it sweeps: it sets
  `GTK_STATE_FLAG_ACTIVE` on the tiles it touches, and on release calls `set_selection(selected,
  mask)` once: no modifier gives (swept, everything), Ctrl (swept, swept), Shift (empty,
  swept), Ctrl+Shift (empty, swept). Then it calls `get_selection` over the whole list, and
  with exactly one position in it focuses that one.
- The rubber band's drag gesture is on the view, in the bubble phase, and claims a drag begun
  on a tile too.
- A double-click on an activatable tile emits the view's `activate`, as Enter does.
- Ctrl+A and Ctrl+/ are `list.select-all`, Shift+Ctrl+A and Ctrl+\ `list.unselect-all`.

1. **`grid/selection.rs`, new.** `GridSelection`, a GObject that is a `gio::ListModel` and a
   `gtk::SelectionModel` over the `GridListModel` it forwards (its items, its count, its
   `items-changed`). It holds no selection.
   - `GridSelection::new(list: &GridListModel, grid: Arc<GridModel>) -> GridSelection`.
   - `is_selected` and `selection_in_range` answer from `GridModel::selected_in`, positions
     mapped with `Spaced` (a filler is never selected); a bitset is made from the runs, never
     position by position.
   - `set_selection` is the rubber band's alone: what was swept is added with
     `GridModel::select(first, last, true)`, a call per run, with nothing taken out, whatever the
     modifier. A sweep of nothing makes no call, so it does not begin the mode. The function
     that works out the swept runs from the two sets takes and gives plain runs.
   - Every other changing method answers false and does nothing.
   - `changed(&self)` says `selection_changed` over the whole list. `GridPage::take` calls it
     when `SelectionState::version` or, while selecting, `tiles_version` has risen, and when
     the mode begins or ends.
   - `may_select(abilities: Abilities) -> bool`: `triage`, `edit` or `delete_for_good`.
2. **The view** (`grid/view.rs`): it is given a `GridSelection` in place of `NoSelection`.
   `enable-rubberband` is on only while the person may select and the place is not Tags.
   Every list item is `selectable: false`, so GTK selects nothing by itself.
3. **The tile's click** (`grid/tile.rs`): the factory's `open` becomes a `click` callback, given
   the position and what a pure function made of the press:

   | | Not selecting | Selecting |
   |---|---|---|
   | Primary | Open | Item: toggle. Folder: nothing |
   | Ctrl+primary | Item: toggle. Folder: nothing | The same |
   | Shift+primary, with Ctrl or not | Item: range. Folder: nothing | The same |
   | Middle, with any modifier | Open | Item: open. Folder: nothing |

   For someone who may not select, and in Tags, every one of these opens, as in M2. It acts on release of a
   first press, as now (a double-click does nothing more than a click). A range runs from the
   tile focused when the button went down: the tile's gesture notes it on `pressed`, which
   runs before GTK moves the focus. With no tile focused, the range is the tile alone. A tile
   on its way out takes none of these, as now.
   - The view's `activate` while selecting is ignored (a double-click); Enter is taken by the
     page's key handler instead, and opens the focused item.
   - A drag begun on a tile: a `GtkGestureDrag` on the tile claims the sequence once past GTK's
     drag threshold, so neither the rubber band nor the tile's click follows. Not for a touch
     sequence, which scrolls.
4. **Marks** (`grid/tile.rs`, `resources/style.css`): an overlay in the well, top start, 6 px
   in, 22 px across, as "Tiles while selecting" says; `object-select-symbolic` when selected.
   Whether a tile is selected comes from `GtkListItem:selected` (its notify); whether the mode
   is on from the class `selecting` on the grid view, which also dims folder tiles. The
   list item's accessible description is "Selected" or "Not selected" in the mode and none
   out of it. Style the tiles a rubber band touches by their active state, as the mockup
   ([selection](../design/mockups/gnome/selection.png) (6)) shows them: no mark until release.
5. **Keys** (the page's capture-phase handler), none for someone who may not select or in Tags,
   and all left to an open tile menu as today:
   - Space toggles the focused item; Ctrl+A selects everything (not in a grid with no items).
   - Shift with an arrow, Home, End, Page Up or Page Down: a pure function gives the list position
     it goes to (an arrow or a page past an end as GTK clamps it; over fillers by
     `Spaced::across_filler`; the page's step is `page_step`), the view scrolls to it with
     focus, and the range from the old position to the new, both included, is selected.
     At an end, where the focus cannot move, the focused tile is selected.
   - While selecting: Enter opens the focused item and Alt+Enter opens it with its details, both nothing on
     a folder; Delete and Ctrl+M do nothing; a printable key does nothing.
6. **The page's interface**, which the window and the next slices use, on `GridPage`:
   `may_select(&self) -> bool` (the role and the place), `selection(&self) ->
   Option<SelectionState>`, `begin_selecting`, `select_all`, `end_selecting`. `PageEvents` gains
   `range_lost: Box<dyn Fn()>`, called when `range_lost` goes from false to true, for the toast
   "The library changed, so some items are no longer selected". The menu's Select (`tile.select`)
   selects its tile if it is still there. The menu of a folder does not open while selecting.
   When `set_abilities` takes away the right, the selection ends.
7. **The window** (`selection_header.rs`, new, and `window.rs`): an `AdwHeaderBar` of its own,
   a second top bar of the content's `AdwToolbarView`, shown in place of the content header and
   the search bar while the shown grid selects: the sidebar button under 700 sp (bound to the
   same split view), Select All (an icon with a tooltip under 500 sp), an `AdwWindowTitle` and
   Cancel. `Content::refresh_selecting`, called wherever the shown page or its state changes, is
   the one place that sets it, the scope switch in the row (away while selecting), and the
   actions.
   - Select Items: a button `selection-mode-symbolic`, tooltip "Select Items", in the content header before View Options,
     on `win.select-items`; shown when the page may select and the width is 500 sp or more;
     insensitive in a grid with no items.
   - `search`, `search-everywhere` and `show-view-options` are off while selecting, and
     `library_actions` does not turn them on when the viewer closes over a selecting grid.
     The window's own typing handler does nothing then.
   - Escape: a bubble-phase key controller on the content's toolbar view ends the mode, from
     the grid, the row or the header; an open menu or dialog keeps its own Escape.
   - `Content::show` ends the selection of the page it replaces, so Back finds none.
   - The focus goes to the grid when the mode begins from the header and when it ends.
8. **Seeing it.** Weston and Xwayland are in the container, with `libXtst` and `libei` for input;
   there is no xdotool. A throwaway driver (a small program calling XTEST under Xwayland, say)
   stays in the scratch directory
   and is not committed. Use the debug server over a scratch library and `hoard-dev seed`, with
   the app's folders in scratch directories, never the owner's; do not use the owner's
   desktop. Save the screenshots in the scratch directory and name them in the report. One build
   at a time, `-j 4`, each with a time limit; stop every process you start. What cannot be
   driven (a long press) is reported as not seen.
9. **Strings and keys**: the catalog gains each text above and "Select", then `cargo xtask
   strings`. Keyboard Shortcuts gains the section Selection, for someone who may select: Select
   (Space), Select a Range (Shift with an arrow key), Select All (Ctrl+A), Stop Selecting (Escape).
   The rest of its rows come with their slices.
10. **Documents**: gnome-screens.md's "Selecting" and gnome.md's "Grid" say what is built and what
    is not yet; what GTK does (above) goes in gnome-screens.md's "Findings this rests on"; the
    selecting entry of "Not confirmed" keeps only what is still unconfirmed.

11. **The owner's feedback** (2027-01-01).
   - *The mode's end*, in `crates/hoard-core/src/grid/selection.rs`: `toggle`, `select` with
     `selected` false, and `leave_selection` end the selection when they changed it and its `count`
     is then 0 (rule 7 of core.md). `begin_selecting`, a call that changed nothing and a range given
     up do not. `version` goes on rising. Model and property tests there follow the rule. GNOME
     follows by `follow_selection` and `refresh_selecting`; the focus stays on the tile. The second
     press of a double-click on the only selected tile does not open it.
   - *The rubber band*, in `grid/selection.rs` and `grid/view.rs`. GTK's own stays: its gesture, its
     drawing, its scrolling at an edge. What it swept is narrowed by a pure function that takes the
     band's rectangle, the tiles' geometry (one tile's place and position, the width and height of a tile, the gaps,
     the columns) and a list position, and says whether the band covers at least 0.2 of the
     tile on each axis. The band's rectangle is the bounds, in the view, of the view's child whose CSS
     name is `rubberband`; GTK allocates it whole, the part scrolled away included, and it is still there
     when `set_selection` is called. Rows off the screen are found by arithmetic, all tiles being of one
     size. The tint is no longer `:active`'s: while that child exists a tick callback puts a class on the
     tiles the same function takes, and takes it off when the band goes. Released, what is tinted
     is what is selected.
   - gnome-screens.md's "Findings this rests on" and gnome.md's "Selection" follow.

## Decisions made here

- A double-click while selecting toggles once; tiles under a rubber band get their mark on
  release (owner, 2026-12-31): to be written into gnome-screens.md, "Pointer and keys while
  selecting", by step 10.
- Issue #441 is fixed in `gnome-selection-actions`, before the first action on a selection
  exists: a smart collection's range answers the query it was read by (owner, 2026-12-31).
- The development copy may be shown on the owner's desktop after each slice, by the
  orchestrator and not the implementer (owner, 2026-12-31).
- A rubber band takes a tile it covers a fifth of on each axis, and taking out the last selected
  item ends the mode (owner, 2027-01-01, after trying the development copy): gnome-screens.md,
  interaction.md, core.md, decision 0212.

## State

Built, 2026-12-31: steps 1 to 10. The crate's tests pass and the mode was seen under a
nested compositor. Not seen: a long press and touch, the toast of `range_lost`, a role that
may not select. Departure: the gaps between tiles are the grid's `border-spacing` and no longer
a margin of the tiles, so that a rubber band begun in a gap selects only what it touches.

`finish-slice`, 2026-12-31: step 1, the orchestrator compared the implementer's screenshots
with each check of the running app and ticked it; the unit tests are ticked on CI's run.
Step 3, the changed files are all the plan's; the `border-spacing` departure is kept (the
check of a band begun in a gap needs it), and so is the tile claiming the second press of a
double-click. Step 4, the design files match the code. Step 5, the review ran once; its findings are sorted under "Next step".
For "Not verified": the four of "Not seen" above, right-to-left, the dark style, Forward,
a grid of more than 42 items, and 2bc80123 in the running app.
To file: a resize across the sidebar's breakpoint moves the focus out of the grid.

Fix round after the review, 2026-12-31: its three items are done (the drag threshold compared
as doubles, the second press claimed for the primary button alone, the two passages of
gnome-screens.md). The crate's tests and clippy pass; not run again in the app.

CI passed on 918c4954. The owner tried the development copy on 2027-01-01: step 11 comes from it.

Step 11, built 2027-01-01: the two crates' aimed tests and clippy pass, and both checks and
the earlier rubber band checks were seen under a nested compositor. One fault was found
there and fixed: after the grid scrolled under the band, the tiles' place was taken from a
tile GTK had hidden. Not seen: a right-to-left layout, which a unit test covers.
To file or settle: a band of two tiles or more leaves the focus where it was, so that begun
with the focus in the sidebar or its header, Escape does not end the mode (step 7's Escape
is the content's alone).

Step 11 is built (272111d2), its screenshots compared by the orchestrator, and reviewed once.

## Next step

Fix round after the review of step 11, for the implementer, in one commit (not reviewed again):

1. Core, `grid/departed.rs`, the call of `leave_selection`: an item that had already departed under
   an open viewer is not in the total any more, so it is not `counted`. Test first: everything
   selected, two losing commands on the same departed item, one other item left: the selection stays.
   Let the random test take items out by more than one kind of command, if it can with little.
2. `grid/selection.rs`, `band`: GTK hides the band's widget and leaves its old bounds when it lies
   wholly outside the view. It then takes nothing and tints nothing. Say so in gnome-screens.md's
   "Findings this rests on".
3. The same, the columns' pitch: GTK divides in whole pixels (`gtkgridview.c`, `column_width`).
   Divide as it does, and correct the comment. A test with a width that does not divide and a
   reference tile off the first column.
4. The tint's tick callback stops at a first frame in which the band is not placed yet. It goes on
   while the band's widget is there, placed or not.
5. After a rubber band that took something the keyboard's focus is in the grid (as after the header's
   button), so that Escape leaves the mode wherever the focus was before. Seen in the running app with
   the focus in the sidebar first.

Then CI on the pushed head, the development copy for the owner, and close.

Not fixed here: the count of "everything" after an item taken out of it leaves the library (an issue).
The tint is a frame behind the band: dropped, it cannot be told by eye.
