# 0059: Android's folder tiles are the item tiles' square

- Date: 2026-12-11
- Status: Accepted

## Context

[android-screens.md](../design/android-screens.md#collections-and-tags) drew Android's
folder tiles apart from the item tiles. They were at most 160 dp, with 8 dp between them
and 16 dp margins, whatever the tile size, so a collection's first rows had fewer,
larger, inset squares, and the edge-to-edge items followed. GNOME's folder tiles are the
item tiles' own square ([gnome-screens.md](../design/gnome-screens.md), "Folder tiles").

On 2026-12-11 the owner ran the `android-places` build of track `android-library` on a
Pixel 11 Pro. They found the two sizes side by side wrong, and asked for Android to match
GNOME.

## Decision

The owner decided on 2026-12-11.

- On Android, a folder tile is the same square as an item tile: the same columns for the
  tile size, the same 3 dp gaps, edge to edge with no side margins. This holds inside a
  place and at the top levels of Collections and Tags, and the tile size option changes
  folder tiles as it changes items.
- The items still begin on a new row after the last folder tile, as on GNOME.
- What a folder tile holds is unchanged: the tinted well, its icon, its name on one
  line, and the count beneath. Its corners are the item tiles' 4 dp.

## Consequences

- Android and GNOME lay out a collection the same way, and one rule for columns serves
  both kinds of tile.
- At Small, a folder tile is narrow: its name is cut short sooner, and the count may need
  a smaller style. What fits at each size is checked on the phone.
- The `android-places` code on track `android-library` (folder rows with columns of
  their own) is rebuilt by a new slice, `android-grid-fixes`, which comes before
  `android-view-options`. That moves `android-search` to a one-slice track of its own,
  `android-search`, after `android-library`, so the track stays at four slices.
- The mockup [collections](../design/mockups/android/collections.png) still draws the old
  sizes. The text is the rule.
