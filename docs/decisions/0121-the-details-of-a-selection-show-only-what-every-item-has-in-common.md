# 0121: The details of a selection show only what every selected item has in common

- Date: 2026-12-28
- Status: Superseded by 0217

## Context

A selection can be everything in a result of 100,000 items
([decision 0108](0108-a-selection-is-made-of-items.md)). Its details could list every
tag any selected item carries, marking those only some carry, and that list has no
bound: a large selection of a well-tagged library carries thousands of tags.

## Decision

The owner's own answer on 2026-12-28: the pane shows only what all the selected items
have in common, "with very large lists who knows how huge the chip entry would get".
The tags every item carries are chips; a field shows its value where all hold the
same.

Over also showing the tags some carry as dimmed chips, the recommended option; and
over showing nothing and adding and removing blind.

## Consequences

- What the library answers of a selection does not grow with it
  (`POST /api/items/summary`, [server.md](../design/server.md#many-items-at-once)).
- A tag only some carry is not listed, so it is removed by its name, in an entry of
  its own.
- A field the items differ in shows "Mixed" and no value: that one word is the
  design's, so that a value is not replaced unseen; it lists nothing.
- The library works the summary out, and its cost at 100,000 items is the building
  slice's to measure.
