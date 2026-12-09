# 0034: Item IDs are version-7 UUIDs

- Date: 2026-12-09
- Status: Accepted

## Context

The data model asked for a server-assigned, time-ordered item ID that never depends on
content. Planning `item-model` offered three forms: a 53-bit integer (milliseconds × 2048
plus a counter), which is SQLite's integer primary key and still exact as a JSON number
in a later web client; a version-7 UUID; and a plain AUTOINCREMENT integer like the
users table's, which is ordered by insertion but carries no time. The recommendation
was the 53-bit integer, for the smallest keys and indexes at a million items.

## Decision

An item's ID is a version-7 UUID: its first 48 bits are the millisecond the item was
made, the rest random. The owner chose it on 2026-12-09, over the recommendation, and
chose the `uuid` crate over writing the layout by hand. The database keeps its 16 bytes,
whose byte order is time order; the API writes it as the lowercase hyphenated string.
The same planning confirmed the page-and-version structure that
[decision 0006](0006-multi-file-items.md) left to be confirmed.

## Consequences

- An ID is unique beyond one library, so an import could keep the IDs it brings.
- Keys are 16 bytes, and `items` is a rowid table with a unique index on the ID, so
  each item costs one more index entry than an integer key would; tables that refer to
  an item carry the 16 bytes.
- IDs order by the millisecond only: two items made in one millisecond have no set
  order between them.
- `hoard-api`, and so the core, depend on `uuid`.
