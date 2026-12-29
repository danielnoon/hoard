# 0132: Deleting a collection asks first and has no Undo

- Date: 2026-12-28
- Status: Accepted

## Context

Deleting a collection deletes every collection beneath it; their items stay in the
library ([decision 0040](0040-deleting-a-collection-deletes-its-subtree.md)). The HIG
prefers an Undo to a question, and an Undo here would have the library keep a deleted
tree, its members and their order for a while.

## Decision

The owner chose the recommended option: a question that names the collection, says
how many collections are inside it and that the items stay in the library, and that it
cannot be undone. Nothing new is asked of the library.

## Consequences

- It is the rule "only what destroys asks first": the grouping and its order are
  destroyed, though no item is.
- An empty collection asks too. Asking only for one that holds something was offered
  and not chosen.
