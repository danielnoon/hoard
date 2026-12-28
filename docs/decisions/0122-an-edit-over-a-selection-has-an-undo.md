# 0122: An edit over a selection has an Undo, for tags and for fields

- Date: 2026-12-28
- Status: Accepted

## Context

An edit in one item's details saves as it is made and has no undo
([decision 0112](0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md)
left an edit over a selection to this slice). Over a selection one slip rewrites many
items, and setting a field replaces values that differed from item to item, which no
opposite change can bring back.

## Decision

The owner chose the recommended option on 2026-12-28: each edit over a selection
saves as it is made and its toast offers Undo, for tags and for fields. For a field
the library answers the values it replaced, grouped by value, and Undo puts each back
in one request.

Over an Undo for tags only, with a question before a field's overwrite; and over no
undo, as in one item's details.

## Consequences

- One tag or one field to a request, so that what it changed can be reversed exactly
  ([decision 0111](0111-the-library-answers-what-it-changed-and-undo-reverses-exactly-that.md)).
- `PATCH /api/items` gains a `restore` change, which sets different values on
  different items in one write. The answer to a field's change can hold as many values
  as items; the building slice measures it.
- Undo puts back what was there whatever the item holds by then, as a state's undo
  does.
- Above the limit on IDs an edit asks first and has no Undo
  ([decision 0119](0119-a-change-of-more-items-than-a-request-can-name-asks-first-and-has-no-undo.md)).
- Typed text over a selection is saved by a Save button on its row, or Enter, and
  never by leaving the row (the owner asked for the button on 2026-12-28, "to avoid
  mistakes", and chose it for typed rows over every field and over one Save for the
  whole pane): the Undo does not excuse saving what was half typed when a tile is
  clicked.
