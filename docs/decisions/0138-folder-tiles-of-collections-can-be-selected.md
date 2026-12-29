# 0138: Folder tiles of collections can be selected

- Date: 2026-12-28
- Status: Accepted

## Context

The selection's design made a folder tile unselectable and left acting on many of
them to this slice ([decision 0108](0108-a-selection-is-made-of-items.md)).

## Decision

The owner chose that collections can be selected, on the Collections page and in a
collection, over the recommended one at a time: several collections are dragged, moved
with Move To… or deleted together. A selection holds items or collections, never
both.

## Consequences

- It is a second kind of selection for the core's grid to hold, by collection IDs, and
  the library is asked to move and to delete several collections in one change.
- A tag's folder tile is still not selected: tags are arranged in the tag manager.
