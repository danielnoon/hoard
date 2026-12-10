# 0052: A search in a smart collection combines its saved query with the typed one

- Date: 2026-12-10
- Status: Accepted

## Context

interaction.md scopes a search started inside a place to that place and everything
beneath it. Planning `vm-library` (then holding search), the server's search had no
scope for a smart collection (`scope=collection:{id}` refuses one, issue #84) and none
for the Trash. Three ways were put to the owner: search the whole library with no scope
switch (recommended), offer no search there, or have the core send the saved query and
the typed one together.

## Decision

Owner's choice, 2026-12-10, against the first recommendation: a search scoped to a smart
collection sends `(saved) (typed)` with the scope `all`. The grammar's parentheses keep
either part from changing how the other parses. The core maps each mistake the server
reports back into the typed text; one wholly inside the saved part is the collection's
own (`SavedQueryWrong`); one across both, and any nesting too deep, spans the whole typed
text; a query over the server's 4096 bytes is not sent. The Trash offers no search until
it has a query key (M3's design slice decides). Built by `vm-search`.

## Consequences

- A smart collection has the same scope switch as any other place, with no server
  change; issue #84 keeps the server-side scope and `in:` naming a smart collection.
- The server's limits apply to the combined text: 4096 bytes and 32 levels of nesting,
  of which the parentheses take one.
- The saved query is read with the collection, so one changed by another device since is
  used only from the next read of the place (collections' own changes are not announced,
  issue #75).
