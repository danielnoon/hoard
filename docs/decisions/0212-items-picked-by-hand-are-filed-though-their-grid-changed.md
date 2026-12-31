# 0212: Items picked by hand are filed though their grid changed

- Date: 2026-12-31
- Status: Accepted

## Context

A selection of items picked one by one is a set of IDs. Filing it also names the grid it was
made in, as `order`, so that the items land in the order that grid showed. The library refused
an `order` as it refuses "everything" of a grid: when another device had deleted the tag, or
changed the smart collection's query, while the chooser was open, nothing was filed, and the
answer was the one for a target collection that is gone. The review of `vm-filing` found it.

## Decision

The owner chose that the filing is made. An `order` whose grid the library cannot read holds
none of the items, and they are added by their IDs, as items a grid does not hold always are.
"Everything" still refuses, since there the grid decides which items are meant.

## Consequences

- `CollectionGone` and `ResultChanged` say what they seem to: a collection the filing names is
  no more, or "everything" is of another query now.
- In that rare case the items land in the order they were added to the library, roughly, and
  nothing says that it is not the grid's.
- An `order` that never named a grid is not refused either, so a client's mistake there shows
  only in the order.
