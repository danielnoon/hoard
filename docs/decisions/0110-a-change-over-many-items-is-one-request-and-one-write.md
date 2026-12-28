# 0110: A change over many items is one request and one write

- Date: 2026-12-28
- Status: Accepted

## Context

A selection's actions change the state of many items: marked triaged, moved to the
Trash, restored, marked sensitive or not. The library changes one item per request
today (`PATCH /api/items/{id}`), and empties the Trash by a job in batches of 500
because that removes files and would hold every other write for seconds
([server.md](../design/server.md#jobs)).

## Decision

The owner chose the recommended option on 2026-12-28. A change of state over many items
is one request and one write: all of it or none. Items already in the state asked for,
and items gone or no longer seen by the caller, are skipped and not an error. The slice
that builds it measures it at 100,000 items and sets its budget there.

Deleting a selection for good is a job, as emptying the Trash is: it removes files.

Over a job in batches for every change, which survives a restart and can end half
done; and over one write up to a bound with a job above it, which is two behaviours for
one action.

## Consequences

- A change of state over a selection has no progress to show and no half-done state to
  explain: it happened or it did not, and its undo has one thing to reverse.
- One write over 100,000 rows holds the library's other writes while it runs. If the
  measurement misses the budget, that comes back to the owner; it is not answered by
  quietly batching.
- The notice of such a change cannot list every item
  ([server.md](../design/server.md#events)), so the event stream gains a way to say
  "many items in these places changed".
