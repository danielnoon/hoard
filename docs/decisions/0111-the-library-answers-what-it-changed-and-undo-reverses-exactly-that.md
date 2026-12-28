# 0111: The library answers what a bulk change changed, and Undo reverses exactly that

- Date: 2026-12-28
- Status: Accepted

## Context

Undo is a short-lived action of the client; the library keeps no change log
([data-model.md](../design/data-model.md#attribution)). Over a selection the inverse of
the request is not the undo of the action: "Mark as triaged" over items of which some
were triaged already must not put those back in the Inbox.

## Decision

The owner chose the recommended option on 2026-12-28. The library's answer to a change
over many items says which items it changed (and, for a field, the values they had).
The core keeps that answer while the action's toast shows, and Undo sends the inverse
for exactly those items.

Over the library keeping a short-lived record and answering a token to undo by, which
would be a change log in small; and over sending the inverse for the whole selection,
which is inexact.

## Consequences

- "There is no change log; undo is client-side" stays true.
- The answer to a change of 100,000 items lists 100,000 IDs, and so does its undo's
  request. Both are part of what the building slice measures.
- A request names a limited number of IDs, so a change of more items than that has no
  list to undo by: [decision
  0119](0119-a-change-of-more-items-than-a-request-can-name-asks-first-and-has-no-undo.md).
- An undo is gone with the app: a toast that was showing when Hoard quit leaves nothing
  to undo by.
- The count a toast gives is the count the library changed, not the count selected.
