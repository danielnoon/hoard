# 0133: A drag from a tile selects it, and carries the selection

- Date: 2026-12-28
- Status: Accepted

## Context

The selection's design kept a drag that begins on a tile for dragging items into a
collection. Out of the selecting mode such a drag could carry that one item and begin
nothing, or select the tile first as Files does.

## Decision

The owner chose the second, over the recommended first: a drag from a tile that is
not selected selects it, which begins selecting, and the drag carries what is selected.
After the drop the mode is still on, unless the drop was a move.

## Consequences

- There is one kind of drag from a grid: the selection's.
- A drag from an unselected tile while others are selected adds it to them, as a range
  adds.
