# 0112: Every action of a selection that destroys nothing has an Undo, for as long as its toast stays

- Date: 2026-12-28
- Status: Accepted

## Context

For one item, [decision 0083](0083-how-the-gnome-app-acts-on-one-items-state.md) gave
Move to Trash and Mark as Triaged a toast with Undo for five seconds, and Restore
nothing. [interaction.md](../design/interaction.md#editing-in-the-details) promised an undo for edits
in the details "with M3's selection". A slip over 400 items costs more than one over
one item, and five seconds is short for reading "400 items moved to Trash".

## Decision

The owner chose the recommended option on 2026-12-28.

- Every action of a selection that destroys nothing has an Undo: Move to Trash, Mark as
  Triaged, marking and unmarking sensitive, and Restore too.
- Its toast stays until it is dismissed or the next action replaces it, and Ctrl+Z
  undoes while it shows.
- One item's toast, outside a selection, keeps its five seconds, and one item's Restore
  still says nothing.
- An edit in the details gets no undo. The sentence that promised one goes.

Over the same with the last edit in the details undoable too; and over a selection
behaving as one item does today.

## Consequences

- Deleting for good still asks first and has no undo.
- Only the latest action has its undo, as before: acting again gives up the one before.
- Ctrl+Z means one thing in the app, the Undo of the toast that shows, for one item's
  toast too. It is not a history.
- Whether an edit over a selection has an undo is
  `design-gnome-selection-edits`' to ask.
