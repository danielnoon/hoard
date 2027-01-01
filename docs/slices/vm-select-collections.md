# Slice: vm-select-collections

- Track: core-collections, milestone M3
- Design areas: [core.md](../design/core.md#collections) ("A selection of collections", "An order changed by hand"), [core.md](../design/core.md#a-selection) (rules 1, 4 and 7), [gnome-screens.md](../design/gnome-screens.md#selecting-collections) (who uses it)
- Issues taken: none
- Model: large; the selection of collections shares the grid's one selection with that of items, and must hold through reloads, reorders and pages not yet read

## Goal

A grid's selection can hold collections in place of items: the folder tiles of a place are
selected among themselves, and stepped together.

## Acceptance checks

Pure, in `grid/selection/collections/tests.rs` on `Data`, unless it says `server`: those are in a
new `tests/select_collections.rs`, against a real `hoard-server`.

- [x] `select_children` and `toggle_child` select and take out loaded folder tiles of
  collections, of any kind; `holds` is `Collections`, `count` counts them, `version` rises with
  each change and with no other call, and `selected_children_in` gives their runs. The items
  among the positions are passed over. (also server)
- [x] With items selected, `select_children` and `toggle_child` change nothing; with collections
  selected, `select` and `toggle` change nothing. When the last thing selected is taken out,
  `holds` is `Nothing`, the mode stays, and either kind can be selected.
- [x] `select_all` selects every collection among the children while `holds` is `Collections`, and
  while it is `Nothing` in a place with children and no items; every item otherwise.
- [x] Of a place with more children than one page, a range and `select_all` over tiles not
  loaded read them, with `reading` true and the positions counted and given meanwhile; then
  exactly the collections at those positions are selected, a later call deciding for any
  position both name. (also server)
- [x] A reload, a new order, a reorder of the children, or a page that cannot be read, while such
  tiles are out, gives up those not yet read: `range_lost` is true, what was loaded stays.
- [x] `selected_collections` answers the IDs in the grid's order, after a reorder too.
- [x] A selection of collections lasts through a reload, a new order and a viewer, and ends with
  a search and with `end_selecting`. A collection deleted or moved away, by this device or
  another, leaves it once the children are read again; one that stays, on any page, does not.
  (also server)
- [x] A range or `select_all` that would pass `hoard_api::SELECTION_IDS` stops there.
- [x] `size`, `sensitive` and `summary` are `Fits`, `None` and `None` for collections, `everything`
  is false, `selected()` is `None`, and nothing is read for a summary.
- [x] `select_children` and `toggle_child` change nothing, the mode included, in a tag's grid, at
  the top level of tags, and in a search.
- [x] `step_children` moves the selected collections, side by side, as it moves one; shown at the
  call for each `Step`; `Earlier` with the first of them first changes nothing. `step_items` with
  collections selected, and `step_children` with items selected, is `Refused` with nothing
  sent. (server)

## Out of scope

- Moving and deleting what is selected: `move_collections` and `delete_collections` take the
  IDs that `selected_collections` gives.
- How many collections are inside several, for the question before a deletion: an app adds up
  what `collection` answers, which counts one inside another selected twice only when both are
  selected, and a grid's children are never inside each other.
- The tiles, the action bar and the drag: `gnome-select-collections`.
- Selecting tags: [the tag manager](../design/gnome-screens.md#the-tag-manager).

## Plan

1. **`grid/selection/collections.rs`** (new, with `collections/tests.rs`): what `Selection` holds of
   collections, as a field of it beside its items. The IDs, each with the position its tile was
   last seen at; and the positions asked for that are not loaded, as runs that do not overlap,
   each to be selected or taken out, a later call taking its positions from the earlier ones. One
   of the two kinds is always empty. `Selecting` is derived from what is held, and
   `SelectionState.holds` added; whoever builds that record follows.
2. **Reads.** While collections are selected, or asked for, the grid wants every page of its
   children, after those shown, through `Data::wanted` and `plan` and so under their limit of
   reads. A page stored answers the positions asked for in it. Nothing else reads: a place has few
   children, and a page of them is never evicted.
3. **Given up.** A new generation, a reorder that moves the children's tiles and a failed page of
   children give up the positions still asked for, and set `lost` as a range of items does: they
   name other tiles by then, or none.
4. **What left.** When every page of the children of a generation has been read, the IDs in none
   of them leave the selection.
5. **The calls of core.md** on `GridModel`: `select_children`, `toggle_child`,
   `selected_children_in`, `selected_collections`; `select_all`, `select` and `toggle` as the
   checks say. `selected_collections` gives those known so far while `reading` is true: an app
   acts once it is false.
6. **`step_children`** moves the selected collections when there are any, with `step_target` as
   `step_items` has it. The request is `vm-collections`', with every ID. `Earlier` and `Later` are
   shown only when every one is loaded.
7. **Tests first**: the pure rules, with random calls over a place of several pages held against
   a plain set, then the server's.
8. **Documents**: core.md, "A selection of collections" as built, its "Not built" sentence, rule 1
   and rule 7 of "A selection" where they say a selection is of items, `step_children`;
   interaction.md, "Collections (M3)" of what the core has.

## Decisions made here

- A reload, a new order or a reorder gives up the folder tiles still to be read, and says so with
  `range_lost` (owner, 2027-01-01, with the plan; core.md when built).
- Stepping items while collections are selected, or a child while items are, is `Refused`
  (owner, 2027-01-01, with the plan; core.md when built).
- What was not found again after a reload leaves the selection, and `reading` is true until
  every child was looked at (owner, 2027-01-01; core.md with the review's fixes).

## State

Built, 2027-01-01: the core, its tests and the design files. The tests of `hoard-core` named
by the checks pass on this machine; the full check is CI's.

Settled while building, for the review:

- `step_children` is `Refused` while `reading` is true: what it would move is not known.
- A page of children that answers another count than the first read, and a reload's first read
  that finds another count, give up the positions asked for too: they may name other tiles.
- A range stops at the most a request can name by the order of its positions, whichever end
  it was made from.

Checked by the orchestrator, 2027-01-01, on 50670005: the core's 498 unit tests,
`tests/select_collections.rs` 5, collections 16, selection 28, item order 18, grid 46, viewer
54, all passed; the diff read against the plan. Pushed; CI is out. Reviewed once, on the same
commit: one medium and one low defect to fix, hardening and missing tests, under Next step.
Dropped: positions asked for during a reload stand when the count is the same (the plan's own
rule; nothing outside the place is ever selected); every page is read again at each reload
(the plan).

## Next step

The implementer fixes these, each behaviour with a test that fails before it, and reports:

1. **What was not found again leaves** (owner's decision above). While collections are named,
   a generation has confirmed them once every page of its children was read.
   - Until then `reading` is true, so that an app waits before it acts. `step_children` is
     `Refused` only while positions asked for are out, as now, and not for this.
   - Once no page is still to be read, those not seen in this generation leave. They leave
     with `range_lost` true when a page failed or the pages do not add up to the first
     read's count; without it when all add up, since they are then known to be gone. This
     replaces the rule that none leaves while the pages do not add up.
   - When the generation as a whole failed (its first read), nothing is dropped and `reading`
     stays true: the grid shows its failure, and the next reload confirms them.
   core.md, "A selection of collections", says so, in "What left", and in the comment of
   `reading` and of `selected_collections`.
2. **A stale tile cancels a pending take-out** (`Collections::saw`): "every one of the named is
   loaded" counts the tiles of this generation alone.
3. **The guard `named.len() < MOST` in `saw`**: show with a test the case that needs it, or take
   it out.
4. **`select_all` before the items' count is known**, in a place with children: it must not
   select "everything" of no items without a sign. Of a place that turns out to have no
   items it selects the collections; if that cannot be told yet, it does nothing but begin the
   mode, and core.md says so.
5. **Tests missing:** a reload and a reorder under an open viewer, and the putting back at its
   closing, with collections selected; a step with a selected collection not loaded, which is
   not shown for `Earlier` and `Later`; a page that fails while the named are confirmed;
   reorders, failed pages and a changed count among the random runs. The server test of what
   left asserts that one on a later page stays once `reading` is false.
