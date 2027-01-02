# 0216: The details of a selection shrink the grid and move no tile

- Date: 2027-01-02
- Status: Accepted

## Context

The details of a selection take 320 sp from the grid's width
([decision 0120](0120-a-selection-is-edited-in-a-details-pane-beside-the-grid.md)). As
first built, the grid then counted its columns anew: at 1200 sp five became three, and
nearly every tile, the selected ones too, went to another row and column. The owner
tried it and found it jarring: "would it be possible to scale down the grid so that the
selected items stay in the same relative location".

## Decision

The owner's own request on 2027-01-02: beside the pane the grid keeps the columns it has
without it. Every tile keeps its row and column and shrinks to the width that is left,
and the row at the top stays there.

Over laying the tiles out again near their chosen size, which was built.

## Consequences

- At 1200 sp, medium tiles go from about 171 to 107 sp, and small ones from about 118 to
  73; in the narrowest window with the pane, 1000 sp, small ones come to about 54 sp.
  More rows show.
- The tile size a person chose names the most a tile measures, as before; with the
  details open it also counts for the width they take.
- The sheet of a narrow window takes no width, so nothing changes there.
