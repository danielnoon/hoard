# 0113: While items are selected, a plain click toggles the tile

- Date: 2026-12-28
- Status: Accepted

## Context

In M2 a click opens an item and nothing is ever selected
([gnome-screens.md](../design/gnome-screens.md#pointer)). The HIG's pattern for acting
on many items is a selection mode: a header with a count and Cancel, and an action bar
([interaction.md](../design/interaction.md#findings-that-bear-on-this)). The GNOME app is
also used by touch at 360 px, where there are no modifier keys and no rubber band.

## Decision

The owner chose the recommended option on 2026-12-28. Selecting is a mode.

- It is entered by Ctrl+click, Shift+click, a rubber band, Space, Ctrl+A or a button in
  the header.
- While it lasts a plain click or tap toggles the tile, the header shows the count and
  the foot of the grid an action bar.
- Escape or Cancel leaves it.

Over a click that always opens the item, with selecting by modifiers, the rubber band
and the tile's mark alone, which needs no mode and is hard by touch.

## Consequences

- A plain click no longer opens an item while the mode lasts. Enter and a middle click
  still do.
- A long press stays the tile's menu on a touch screen, so touch enters the mode by
  the menu's Select, at every width, and by the header's button where the header is
  wide enough to hold it.
- The mode is the grid's: it ends where the selection ends
  ([decision 0108](0108-a-selection-is-made-of-items.md)).
