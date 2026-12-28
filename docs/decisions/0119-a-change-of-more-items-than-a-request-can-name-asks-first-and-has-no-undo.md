# 0119: A change of more items than a request can name asks first and has no Undo

- Date: 2026-12-28
- Status: Accepted

## Context

A request names items by ID up to a limit the library sets, 100,000 or more
([server.md](../design/server.md#many-items-at-once)). "Everything in this result"
([decision 0108](0108-a-selection-is-made-of-items.md)) has no such limit, and Undo
sends back the IDs the library changed
([decision 0111](0111-the-library-answers-what-it-changed-and-undo-reverses-exactly-that.md)).
The slice's review found the hole between them: Select All over 300,000 items could be
moved to the Trash and its Undo would be refused, and a range picked by hand over that
many could not be acted on at all, each with a Try Again that could never work.

## Decision

The owner chose this on 2026-12-28.

- Everything in a result of more items than the limit can be acted on. The app asks
  first, saying that it cannot be undone from the app, and the toast afterwards has
  no Undo. The library answers such a change with its count and no list.
- A selection picked by hand of more items than the limit is not acted on: the app
  says so and keeps the selection.

Over refusing every action above the limit (the recommended option), which keeps one
behaviour and an Undo for everything that happens, and stops Select All in a very
large library; and over the library keeping the list for a while and undoing by a
handle, which reverses decision 0111.

## Consequences

- [Decision 0112](0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md)
  holds up to the limit and not beyond it.
- One action behaves in two ways by its size. The limit is high enough that few
  libraries meet the second.
- Whether the toast has Undo follows the library's answer, not the question: a result
  that shrank below the limit by the time of the request is undoable after all.
- The limit is a constant of the API, which the core reads to say how a selection
  stands to it.
