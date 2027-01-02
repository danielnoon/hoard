# 0213: Selecting ends when the last selected item is taken out again

- Date: 2027-01-01
- Status: Accepted

## Context

While items are selected a plain click toggles a tile
([0113](0113-a-plain-click-toggles-a-tile-while-items-are-selected.md)). As designed and
first built, the mode went on with nothing selected after the last tile was taken out, until
Escape or Cancel. The owner tried it in the development copy: it holds together logically and
feels wrong, because other apps leave the mode then.

## Decision

The owner decided on 2027-01-01. Taking the last selected item out again ends the mode, for
every app, since the core's grid holds the selection
([0109](0109-the-cores-grid-holds-the-selection.md)). It ends the same way when the last
selected item leaves the grid by an action on that one item, from the viewer say. The mode can still begin
with nothing selected, by a button that begins it, and then waits for the first item.

## Consequences

- A selection is dropped by taking its items out, as well as by Escape or Cancel.
- After the last tile is taken out the next plain click opens an item: someone who means to
  select another instead uses a way in again.
