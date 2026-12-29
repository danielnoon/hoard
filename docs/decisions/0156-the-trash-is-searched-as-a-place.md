# 0156: The Trash is searched as a place

- Date: 2026-12-28
- Status: Accepted

## Context

The Trash offered no search "until it has a query key" (owner, 2026-12-10), and whether it gets one was an open question for M3.

## Decision

The owner chose the recommended option: a search started in the Trash looks in the Trash alone, with no switch to widen it, and the language gains no word for it. A search anywhere else never finds a trashed item. The alternatives were a key, `is:trashed`, usable anywhere, and no search.

## Consequences

- The library gains the Trash as a scope of a search, for those who see the Trash.
- A search in the Trash is not saved as a collection: a smart collection never holds trashed items.
