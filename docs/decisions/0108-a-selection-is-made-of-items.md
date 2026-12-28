# 0108: A selection is made of items, not of positions

- Date: 2026-12-28
- Status: Accepted

## Context

[Decision 0015](0015-grid-own-selection-model.md) left open how a selection is named to
the library and kept right when the result changes. Read on 2026-12-28: the library's
snapshot does not hold a grid's positions still when an item leaves a place
([server.md](../design/server.md#grids)), so positions sent later can name other items
than the ones a person saw; and after Select All over a large place almost none of the
selected items are loaded.

## Decision

The owner chose the recommended option on 2026-12-28. A selection is one of two things:

- **these items**: a set of item IDs;
- **everything in this result**, less a set of item IDs: what Select All makes, and
  what stays of it when tiles are taken out again.

A range made by hand (Shift+click, a rubber band) over tiles that are not loaded reads
the IDs it lacks. A selection survives a reload and a new order of the same result, and
ends with a new search and with leaving the place.

Over positions frozen while anything is selected, which is cheapest and can act on an
item nobody selected; and over IDs alone, where Select All reads every ID first, which
is exact and slow at 100,000 items.

## Consequences

- "Everything" in a smart collection is what its query matched when it was read: the
  request carries the query, and the library changes nothing when the collection's
  query is another by then.
- What is acted on is what was picked, whatever the result has become since.
- "Everything in this result" is named to the library by the place or the search, with
  the grid's snapshot, so that items added after the grid was read are not acted on
  unseen. What came into the result otherwise since then is acted on
  ([server.md](../design/server.md#grids) lists what the snapshot does not hold still).
- The library needs a read that answers a range's IDs and little else, and the core a
  state between "range asked for" and "IDs known".
- A count of "everything less some" is the result's total less the exceptions, which
  the library's answer corrects when it acts.
