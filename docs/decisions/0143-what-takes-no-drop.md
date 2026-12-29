# 0143: What takes no drop shows no target

- Date: 2026-12-28
- Status: Accepted

## Context

The review of the collections design found four drags it answered two ways or not at
all: items dropped on the collection whose grid they were dragged out of, a collection
dropped on the collection it is directly inside, a drag out of the Trash's grid, and
one item dragged while nothing was selected
(decisions [0130](0130-a-drop-on-a-collection-adds-and-with-shift-moves.md),
[0133](0133-a-drag-from-a-tile-selects-it.md) and
[0141](0141-the-trash-takes-dropped-items.md)).

## Decision

The owner chose the recommended option for each:

- The collection whose grid the items were dragged out of is no target, with Shift or
  without: its sidebar row and its part of the path bar show no ring and refuse the
  drop.
- The collection a dragged collection is directly inside, and "Collections" for a
  top-level one, is no target, as the Move To… chooser dims it. Reordering is a drop
  between tiles.
- A tile in the Trash's grid begins no drag. The alternative, a drop on a collection
  that restores and files in one step, was not taken: Restore is the way out.
- One item dragged is a selection of one: the mode begins with the drag, the item
  stays selected after an add, and the toast has Undo and stays. The alternative,
  ending the mode after the drop, was not taken.

## Consequences

- A drop never ends in "No items were changed" because of where it was aimed, only
  because every item was there already.
- The library still refuses a move into the collection the items come from, and a
  trashed item is still filed by someone who triages through the API; the apps never
  ask for either.
