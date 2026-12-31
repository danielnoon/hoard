# 0200: A layout is views split in two, with overlays

- Date: 2026-12-29
- Status: Accepted

## Context

Decision 0186 made a layout any arrangement of tiled views and overlay layers and left how free it is to this design. Tiles could come from a few presets, from splitting any view in two again and again, or from rectangles placed freely. An overlay could cover the whole slideshow only, one view or the whole, or any rectangle. A limit on views was asked too, since every playing video is a player.

## Decision

The owner chose, as recommended: a tile is split in two, side by side or one above the other, as often as wanted, and the line between the halves is dragged; an overlay covers one tiled view or the whole, and several can be stacked; a slideshow holds at most eight views, tiles and overlays together. Each view has Fit or Fill for how a picture fills it, Fit at first.

## Consequences

- A layout is shares of the area, so it keeps its shape in any window and nothing overlaps by accident.
- Presets are not needed: two splits make any of them.
- Free rectangles, an overlay placed freely, and more than eight views are not designed.
- The saved slideshow's stored form becomes views and a tree; the slice that first stores slideshows builds that form with one view.
