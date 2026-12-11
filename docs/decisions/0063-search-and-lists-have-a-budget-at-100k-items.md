# 0063: Search and lists have a budget at 100k items, not 1M

- Date: 2026-12-11
- Status: Accepted

## Context

Positional fetching was given no budget and measured at 1M items (2026-12-09, issue
#19). The roadmap asked `search-cost` to measure search, suggestions and the Trash's
field sorts at 1M items too. The owner's desktop crashed under load twice on 2026-12-10
and 2026-12-11, and the owner doubts a library reaches 1M items.

## Decision

Owner's choices, 2026-12-11, in slice `search-cost`:

- Measure at 10k and 100k items and extrapolate from the slope, in release with two
  build jobs, one run at a time, after the owner's go-ahead and with nothing else
  building on the machine.
- At 100k items, a range of 200 (a grid, a search, the Trash) or a list of 100 tags or
  collections with their counts takes at most 100 ms, and a tag suggestion at most
  20 ms; a miss is fixed in the slice that measures it or put to the owner.

## Consequences

- The numbers are in [server.md](../design/server.md#measured-at-10k-and-100k-items);
  everything met its budget but a 20-term `title:` query, accepted (issue #220).
- What reads each item's row grows linearly, so 1M items would be about ten times the
  100k figures; nothing is promised there.
- A slice that changes search or the lists' SQL measures again the same way.
