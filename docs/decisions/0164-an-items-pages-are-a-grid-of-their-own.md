# 0164: An item's pages are a grid of their own, and every page has a thumbnail

- Date: 2026-12-28
- Status: Accepted

## Context

An item's pages have to be seen together to jump between them, to put them in order
and to pick some for splitting. The server made thumbnails for an item's first page
only (owner's choice, 2026-12-09).

## Decision

The owner chose the recommended option on 2026-12-28: a page of its own over the
viewer, opened from the viewer's page count, shows every page as a numbered tile. A
click shows that page; someone who may reshape drags tiles into order and selects
pages there as in any grid. The server makes a thumbnail for every page, which
changes the choice of 2026-12-09.

Over a list of pages in the details pane, which is 320 sp wide and long for a long
item, and over a strip of thumbnails under the media, which takes height from the
picture and reorders awkwardly in one row.

## Consequences

- Putting pages in a new order shows no toast and has no Undo: dragging the page
  back is the undo (the owner, 2026-12-28; over a toast with Undo for each move).
- Reshaping an item reuses the grid's tiles and the selection mode, and scales to
  hundreds of pages.
- Thumbnails cost storage and a job's time for every page; the building slice
  measures it and makes them for the libraries that exist.
- A page turned to shows its thumbnail at once, as an item does.
- The grid of pages has no model in the core: an item's pages are read with it, so
  an item holds a bounded number of pages.
