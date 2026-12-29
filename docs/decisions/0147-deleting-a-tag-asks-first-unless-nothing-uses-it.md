# 0147: Deleting a tag asks first, unless nothing uses it

- Date: 2026-12-28
- Status: Accepted

## Context

Deleting a tag removes it from every item and moves its children up (owner, 2026-12-09). Nothing brings it back.

## Decision

The owner chose the recommended option: a question naming the tag and how many items carry it, Cancel the default, and no Undo, as deleting a collection ([decision 0132](0132-deleting-a-collection-asks-first-and-has-no-undo.md)). A tag that no item carries and that has no child tags is deleted without the question. The alternatives were always asking, and deleting at once with an Undo the server would have to keep the pairs for.

## Consequences

- Tidying unused tags is one action each.
- The count in the question is of the tag itself and the items the caller sees.
