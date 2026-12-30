# 0188: A saved query is rewritten when a name in it changes

- Date: 2026-12-28
- Status: Accepted

## Context

A smart collection stores its query as the text typed. Renaming a tag, a collection, a
field's key or a choice that the text names made the query a mistake, or let it find
something else that took the old name (issue #212). Saved sorts already followed a
renamed key ([server.md](../design/server.md#collections)).

## Decision

The owner decided on 2026-12-28, planning the slice `names-and-queries`:

- **The text is rewritten**, in the write that makes the change, so that it names the
  same thing. This over storing IDs beside or in the text, and over warning before the
  change.
- **Six changes are followed**: the rename of a tag, a collection, a field's key and a
  choice, a collection's move, and the removal of an alias a query uses.
- Deleting what a query names is not followed: the name stays, a mistake.

## Consequences

- The text stays the only form of a query: what someone reads and edits is what runs.
- Every way of renaming one of these has to go through the function that follows
  (`tags::change`, `collections::change`, `fields::change`). A new thing a query can name
  needs its own following; a user's rename has none yet (issue #410).
- A rewrite that would not find what the query found, or is too long, is not stored: the
  query then has a mistake, and only the server's log says why.
