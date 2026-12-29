# 0130: A drop on a collection adds, and with Shift moves

- Date: 2026-12-28
- Status: Accepted

## Context

interaction.md said that items dropped on a collection are added there and stay
wherever else they were. Dragged out of one collection into another, that leaves the
person to take them out of the first by hand.

## Decision

The owner chose "Adds; Shift moves" over the recommended "always adds" and over
moving by default between collections. A plain drop adds. Held with Shift, the desktop's
convention for a move, the items are also taken out of the regular collection they were
dragged from. From any other place (All, the Inbox, a tag, a search, a smart collection)
there is nothing to take them out of, and Shift changes nothing.

## Consequences

- A move is one change for the library, both collections or neither, and the toast's
  Undo reverses both.
- The drag's cursor shows which of the two a drop would do.
