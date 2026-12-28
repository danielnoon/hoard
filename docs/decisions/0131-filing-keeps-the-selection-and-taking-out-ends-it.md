# 0131: Adding a selection to a collection keeps it selected; taking it out of the collection shown ends selecting

- Date: 2026-12-28
- Status: Accepted

## Context

An action of a selection ends the mode and an edit over it does not
([decision 0120](0120-a-selection-is-edited-in-a-details-pane-beside-the-grid.md)).
Filing could be read either way.

## Decision

The owner chose the recommended option. Adding to a collection is like adding a tag:
the items stay where they are and stay selected, to be filed again or acted on.
Removing from the collection shown takes the tiles away, so it ends the mode as Move to
Trash does. Both have an Undo by
[decision 0112](0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md).

## Consequences

- The Undo of a removal puts each item back where it was in the collection's own
  order, which the library must answer with the removal.
- A Shift-drop that moves a selection takes it out of the grid shown, and ends the mode
  too.
