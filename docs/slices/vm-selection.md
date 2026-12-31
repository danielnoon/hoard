# Slice: vm-selection

- Track: core-selection, milestone M3
- Design areas: [core.md](../design/core.md#a-selection) ("A selection" up to "The commands", "An item's state", "Bindings" for what `GridState`, `GridItem` and `ViewerItem` hold), [server.md](../design/server.md#many-items-at-once) (the IDs of a range), read only
- Issues taken: none
- Model: large; the order in which picks, takings-out, range reads, reloads and this device's commands may come, all of which must end in the same set of items

## Goal

A `GridModel` holds a selection made of items, or of everything less some items, that
stays right over tiles that are not loaded, reloads, new orders and this device's own
commands, and a grid and a viewer show what the library now answers of sensitive items
and notices of many.

## Acceptance checks

- [x] `begin_selecting`, `end_selecting`, `select`, `toggle`, `select_all`, `selected_in`
  and `selected` do over loaded tiles what core.md says, in the call; folder tiles are
  passed over, and `selected_in` answers positions of the grid's one space of tiles.
- [x] A range over tiles that are not loaded is selected, or taken out, at once
  (`selected_in`, `count`, `reading`), and becomes its items when the reads answer, over
  more than 10,000 positions too, against a real server.
- [x] A range whose result moved between the call and the read is given up: what was loaded
  stays, the rest is not selected, `range_lost` is true until the next call that changes the
  selection. The same for an end not loaded when the total is another.
- [x] A range read that fails leaves the range held as asked, with `reading` false.
- [x] Whatever the order in which overlapping ranges answer, each item ends as the last call
  that named it said, a tile taken out of a range still being read included. Shown by a
  test that goes through random sequences of calls, answers, reloads and new orders against
  a plain model.
- [x] The selection lasts through a reload, a new order and a viewer opened and closed, and
  ends with a new search text or scope, the end of a search and `end_selecting`. A range
  being read is carried through a reload and a new order.
- [x] An item this device's command takes out of the grid, answered well, leaves the
  selection, loaded or not, and a range read that answers later does not bring it back.
- [x] `size` is `Fits`, `BeyondUndo` or `TooMany` at and above `hoard_api::SELECTION_IDS`,
  as core.md rule 8 has it; `sensitive` is as rule 6 has it; `version` rises with each
  change of what is selected and with nothing else.
- [x] `Selected` answers `count` and `holds`, and does not change when the grid's selection
  does; `selected()` is `None` with nothing selected.
- [x] `GridItem::sensitive`, `ViewerItem::sensitive` (`None` until the item is read) and
  `GridState::unseen` (false but in the Trash) say what the library answered, shown against
  a real server.
- [x] A notice of `many` from this device reloads a grid of a place it names, and sets
  `may_have_changed` under an open viewer; another device's sets `may_have_changed`; a
  viewer reads its item again.
- [x] Both apps build with the new fields, and look and behave as before.

## Out of scope

- Every command, `StateChange`, `Changed`, the waiting of an action for a range's reads,
  the second try of a failed range and giving it up then, and what `Selected` must carry to
  be named to the library: `vm-selection-commands`. Build no code here that only it would
  use.
- `SelectionState::summary` and its reading: `vm-selection-edits`.
- Anything an app shows of this: `gnome-selection-mode`, `gnome-sensitive`.
- `ShellState::sensitive_granted` and `shows_sensitive`: `vm-selection-commands`.
- The developer client: `--ids` is there, and this slice adds no call.

## Plan

1. **Records** (`grid/records.rs`): `SelectionState`, `SelectionSize`, `SelectedSensitive`,
   `Run`, `GridItem::sensitive`, `GridState::selection` and `unseen`, spelled as core.md has
   them; exported from `grid/mod.rs` as the others are. `ViewerItem::sensitive` beside
   `in_inbox` (`viewer/records.rs`, set where `in_inbox` is). `summary` is left out.
2. **The selection, pure** (new `grid/selection.rs`, with `grid/selection/tests.rs`): a
   struct held by `Data` as `Option<Selection>`, testable without a server as
   `grid/departed.rs` is.
   - Mode: the items picked, or everything less items. Both keep one set of *named* IDs (the
     picked, or the taken out); an operation *adds to* that set when `selected` differs from
     "everything", and *removes from* it otherwise.
   - Each call that changes the selection takes the next number of a sequence. The set maps
     an ID to its number, whether it is in the set, its position when picked and whether it
     is sensitive (unknown for one a range read brought). An entry removed while an older
     range is still out stays as a tombstone, dropped when no such range is left. A range
     that answers writes only the IDs whose entry is older than it. So the order of the
     answers does not matter.
   - A range holds its number, its direction, what it was asked of (below), its ends' IDs
     where loaded, and the positions still unknown as runs, from which a later call over the
     same positions takes away those it covers. `count` and `selected_in` read those runs.
     After a new order the runs answer `selected_in` no more and still count.
   - The counts `SelectionState` needs are kept as they change, so that `derive` costs
     nothing by the size of the selection.
3. **What a range is asked of** (`grid/data.rs`): the place or `SearchRead`, the sort in
   force, `until` and the total, kept from the last first read that answered, through a
   reload, and forgotten where `begin_generation` clears the tiles (a new order, a search
   installed or ended). With none, tiles that are not loaded are passed over.
4. **The range's reads** (`grid/mod.rs`): a detached task for each range, as the other reads
   are, one range at a time for a grid, 10,000 IDs to a request, by `grid_ids`,
   `tag_item_ids`, `collection_item_ids` or `search_ids` with the `utc_offset` the pages
   take. Apart from the generation and from `IN_FLIGHT`. Offsets are the library's: less the
   departed before the range and in it, and a departed tile is passed over. The proof is
   core.md rule 3's, over the first and the last item asked for, and the answer must hold as
   many IDs as were asked for. A range whose selection has ended, or of which every position
   was covered by later calls, need not be read.
5. **Where the data meets it**: `set_search` with another text or scope in force, and
   `end_search` of a search that was set, end it; `command_answered`, well, of a change the
   grid loses an item by, takes the item out of the set by a number of its own, whether or
   not it is loaded; `store` brings `sensitive` up to date for the named items of the page;
   `derive` fills `state.selection`. `unseen` is taken from each answer of the Trash's items
   that is kept.
6. **`Selected`**: an object with a copy of the set at the call, for `count` and `holds`. A
   range still out at the call is known to `holds` once it has answered.
7. **A notice of many**: the grid meets one already as core.md says, by its empty `items`;
   prove it by tests. `viewer/mod.rs` reads its item again for one.
8. **The apps**: every literal of the three records in `crates/hoard-gnome` and `android/`
   gains the fields (`false`, `None`), and nothing else changes there.
9. **Tests**, first: the pure rules and the random sequences in `grid/selection/tests.rs`
   (the pattern: `whatever_is_done` in `grid/departed/tests.rs`); against a server in a new
   `tests/selection.rs` on `tests/support`, with its `GatedClient` holding a range's read
   while the library changes. A library of more than 10,000 items is made in the database,
   as the server's own tests do, not by uploads; if that takes long, prove the paging over
   an answering client in memory (`grid/tests.rs`) and say so.
10. **Documents**: core.md "A selection": what this slice built is said to be built, the
    rest not; "Bindings" gains the new fields; the module in the core's list if it names
    modules.

## Decisions made here

- A range with an end that is not loaded is proved by the total (core.md, rule 3), over
  giving it up and over keeping range ends loaded (the owner, 2026-12-30).

## State

Approved by the owner, 2026-12-30. Built (7977a898, aaf4a65c, e5417337). finish-slice, 2026-12-30:

- Step 1 done: the orchestrator ran `--test selection` (7 pass) and `--lib grid::` (137 pass).
  The apps' builds are CI's to show.
- Steps 3 and 4 done: every changed file is the plan's; core.md matches.
- Step 5: the review ran on 35f8fa9d..e5417337. Its findings to fix are under Next step.
  Dropped: the cost of `recount` (a pass over the set at a person's call, a few ms at
  100,000), and a failed range that later ranges cover staying held (it shows nothing, and
  the second try is the next slice's).
- Step 2 is read once the fixes are pushed.

## Decided since the plan

- A selection begun while a new search's first read is out ends when its results are
  installed (core.md, rule 7): they are another result.

## Next step

The implementer fixes what the review found, each with a test that fails first, and commits:

1. **`close_viewer` moves the positions held.** It takes the departed out of the run, so
   every position the selection holds of the present order (the runs of ranges out or
   failed, what covers them, the positions an answer is laid at, `Named::at`) moves down by
   the departed before it, as the pages do. Sequence: 1000 items, `select(300, 499, true)`
   unloaded, its read failed; a viewer opens, the item at 2 is trashed well, the viewer
   closes; `selected_in` must give 299..=498, and selecting the tile at 299 leaves `count`.
   The same for a range still being read. A plain reload cannot tell what moved: there the
   range stays as asked, and core.md rule 3 says so.
2. **A call that can change nothing does nothing.** Taking out tiles not loaded with no item
   picked and no range out that adds (and its mirror in "everything": selecting with none
   taken out) reads nothing, raises no `version` and leaves `range_lost`.
3. **core.md, the opening of "A selection"**: rule 10 is not built, beside the second try.
4. **An answer of more IDs than asked for** is a range given up, not an underflow, in
   `run_range`.
5. **Tests**: `a_range_is_read_of_every_kind_of_grid` also reads in a smart collection, in a
   search scoped to its place, and in an order that is not the default; the random tests go
   on checking after a range failed, and check `range_lost`, `Selected::holds`, and
   `selected_in` and `count` with ranges out wherever the plain model can say them.

Then the orchestrator pushes, reads CI, and closes the slice.
