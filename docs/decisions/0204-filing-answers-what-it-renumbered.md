# 0204: Filing answers what it renumbered

- Date: 2026-12-30
- Status: Accepted

## Context

A collection's order is kept in positions with gaps, and an undo puts items back at the
position they had. Items filed before another, where there is no room between two
positions, make some by renumbering the items before it. A reorder answered whom it
renumbered; `file` did not. So after a reorder and then a filing that renumbered, undoing
the filing left the order right but the positions changed, and undoing the reorder after it
put its item a few places off. The review of `file-items` found it.

## Decision

The owner chose to have it fixed at once, over the recommended choice of saying so in the
design. `file` with `before` answers `moved`, the items it renumbered with the position each
had, and `refile` takes several collections to put items back in, since a filing that also
takes items out of a collection is undone in two.

## Consequences

- Changes undone last first restore every position, not only the order.
- An older change undone while a newer one that renumbered stands can still put its item
  elsewhere, as it can after another device's change.
- Filing so many items that they and those renumbered are more than one request can name
  answers `moved` as null, and its undo restores the order alone.
- An app keeps what is answered and sends it back; a renumbered item is not told as one
  the filing changed.
- The case is also rarer: a renumbering ends where the gaps take up the shift, where it went
  on to the first item of the collection.
