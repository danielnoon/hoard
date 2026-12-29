# 0166: Pages are split out as separate items or as one

- Date: 2026-12-28
- Status: Accepted

## Context

Pages can be split back out of an item
([data-model.md](../design/data-model.md#adding-and-reshaping)). Selected pages could
each become an item, which is the way back from a combine, or become one new item
together, which takes a chapter out of a set.

## Decision

The owner chose the recommended option on 2026-12-28: both are offered on selected
pages, Split Into Separate Items and Move to a New Item. A new item takes the tags,
collections, field values and sensitive mark of the item it left, and not its title
or description. An item keeps at least one page.

Over offering either alone. Written with the design and approved with it: the new
item also takes the Inbox state and the added date of the item it left, and is filed
straight after it in its collections.

## Consequences

- Two actions in the pages grid's action bar; with one page selected they are the
  same and one is unavailable.
- A split has an Undo, which needs the library to know which items a split made.
- A new item is found where the item it left is, since it carries the same tags and
  collections.
