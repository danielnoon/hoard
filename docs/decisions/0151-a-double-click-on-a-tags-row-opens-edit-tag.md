# 0151: A double-click on a tag's row opens Edit Tag

- Date: 2026-12-28
- Status: Accepted

## Context

In the tag manager's tree a click selects a row and the arrow at its start opens it. The recommended option for a double-click and Enter was to show the tag's items.

## Decision

The owner chose Edit Tag: a double-click on a row, and Enter, open the dialog that renames it, for someone who may manage tags. Show Items is in the row's menu. Opening and closing the row was the other alternative.

## Consequences

- For someone who may not manage tags a double-click does nothing.
- The tree is for changing tags; the Tags place is for going to their items.
