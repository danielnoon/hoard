# 0014: Grid contents are fetched by position

- Date: 2026-12-08
- Status: Accepted; what it says of other lists is superseded by 0105

## Context

The design said every list is fetched with cursor pagination. The `spike-grid-100k`
slice showed how the GNOME grid works at 100k and 1M items: a `GtkGridView` over a
sparse list model that knows the total count up front and asks for items at any
position. Dragging the scrollbar to the middle, or jumping to a position, asks for
positions far from anything loaded; with cursors the client would have to walk every
range in between.

## Decision

Whatever a grid shows (the All view, search results, the contents of a collection or
tag) is fetched by position: a request names an offset and a limit, and the response
carries that range of the grid's contents and the total count. ("Range", because
"page" is a glossary word for part of an item.) Other lists the server serves, such as
devices, users and jobs, keep cursor pagination. The owner chose this on 2026-12-08,
over keeping cursors (a grid that grows as it loads, with no jumping) and over leaving
it open.

## Consequences

- The client can size the grid from the total and load any range directly, so
  scrollbar drags and jumps cost one request.
- Positions shift when items are added or removed while someone is browsing. The event
  stream says only that a result changed, so the client cannot tell where unloaded parts
  shifted. How the grid, and a selection held as positions, follow such a change is
  open ([gnome.md](../design/gnome.md#grid)).
- A plain SQL offset scans the rows it skips. At 1M items that must be measured by the
  slice that builds item listing; if it is too slow, that slice chooses a faster way to
  reach a position (for example keyset seeks from cached range boundaries) without
  changing the API.
- The viewer's previous and next work by position too.
