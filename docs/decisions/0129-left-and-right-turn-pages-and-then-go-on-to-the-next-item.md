# 0129: Left and Right turn an item's pages and then go on to the next item

- Date: 2026-12-28
- Status: Accepted

## Context

M2's viewer steps through a grid's items with Page Up and Page Down, the side buttons,
the scroll wheel and, where there is no seek bar, Left and Right, and shows only the
first page of an item of several
([gnome-screens.md](../design/gnome-screens.md#pointer-and-keys)). M3's paged viewer
needed a way to turn pages that sits with those.

## Decision

The owner chose the recommended option on 2026-12-28: Left and Right, the scroll
wheel and the side buttons turn the pages of an item of several, and from its last
page go on to the next item; back from an item's first page they land on the last
page of the item before. Page Up and Page Down go from item to item at once, as in
M2, and arrive at the first page.

Over turning pages and stopping at an item's ends, and over leaving the wheel and the
side buttons to items with pages turned by Left, Right and a control of their own.

## Consequences

- Going forward through a run shows every page of everything in it. An item of 200
  pages is passed over with Page Down.
- Going through a run to tag it, with Page Down from inside the details, is as it
  was: tags are the item's.
- On a page that is a video or a sound, Left and Right seek. Ctrl+Left and Ctrl+Right
  turn a page on every kind.
- An item read only when it is stepped onto backwards shows its tile first and then
  its last page.
