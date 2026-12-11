# 0061: The Trash's snapshot is its trashed date in every sort

- Date: 2026-12-11
- Status: Accepted

## Context

On 2026-12-09 (slice `sorting`) the owner approved one snapshot rule for every grid: the
newest added date, except the greatest position in a collection's own order and the
newest trashed date in the Trash's `trashed` sort. In the Trash's other sorts an item
trashed after a grid's first range therefore slid into its later ranges and shifted
them, and the Trash's count and snapshot in a field sort read its rows, since the
Trash's index does not hold the added date (issue #93).

## Decision

Owner's choice, 2026-12-11, in slice `search-cost`: in the Trash, every sort's snapshot
is the newest trashed date.

## Consequences

- Trashing an item never shifts an open Trash grid's later ranges; two items trashed in
  one millisecond still may.
- The Trash's count and snapshot are served by its partial index in every sort.
- An item restored from the Trash and trashed again gets a new trashed date and leaves
  an open grid's later ranges until it is reloaded.
