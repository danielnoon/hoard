# 0124: Typed text over a selection is saved by a button on its row

- Date: 2026-12-28
- Status: Accepted

## Context

In one item's details typed text saves on Enter and when the focus leaves its row
([decision 0076](0076-the-gnome-details-pane-while-it-is-edited.md)). In the details
of a selection ([decision 0120](0120-a-selection-is-edited-in-a-details-pane-beside-the-grid.md))
the grid stays in use, and a click on a tile leaves the row: saving then would put a
half-typed value on every selected item. The design as first drawn saved on Enter
alone.

## Decision

The owner's own answer on 2026-12-28, "maybe we should actually have a Save button to
avoid mistakes": a row that is typed in shows a Save button at its end. Pressing it,
or Enter, saves the value for every selected item; leaving the row without it puts
back what the selection holds.

Asked how far the button should reach, the owner chose the typed rows (the
recommended option), over a Save on every field, picks included, and over one Save
for the whole pane with everything staged.

## Consequences

- A star, a day, a choice and a tag still save when they are picked, each with its
  Undo ([decision 0122](0122-an-edit-over-a-selection-has-an-undo.md)).
- No text is ever kept unsaved in a row of this pane: what is not valid is marked
  while the focus stays, and a save the library did not answer puts the row back and
  offers Try Again in a toast, for the items it was typed for.
- The pane differs here from one item's details, which have no button.
- The button is the entry row's own apply button; its tooltip and style are among
  what the building slice confirms.
