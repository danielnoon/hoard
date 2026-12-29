# 0159: A search is saved as either kind of collection

- Date: 2026-12-28
- Status: Accepted

## Context

data-model.md said saving a search offers both kinds: a smart collection that stays live, and a regular one that copies the current results. The Save Search dialog designed under [decision 0155](0155-a-search-is-saved-from-the-row-above-its-results.md) made a smart one only, and the review found the two apart. The recommended option was smart only, with Select All and Add to Collection… as the way to copy.

## Decision

The owner chose both, in the dialog: "Keeps Updating" makes a smart collection, "These Results Only" a regular one filled with the items found now, in the order shown.

## Consequences

- The copy is a collection made and then one change of the items, so it can end with the collection made and empty; the app says so and offers to try again.
- It needs the right to edit items as well as to make collections.
