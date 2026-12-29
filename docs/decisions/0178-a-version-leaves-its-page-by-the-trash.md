# 0178: A version leaves its page by the Trash

- Date: 2026-12-28
- Status: Accepted

## Context

Removing a version would delete a file, as removing a page would
([0170](0170-a-page-leaves-its-item-by-the-trash.md)).

## Decision

The owner chose the recommended option on 2026-12-28: Move to Trash on a version makes
it an item of its own in the Trash, with Undo. The default never goes: another
version is made the default first, and a page's only version leaves as the page. The
original goes only with its page.

Over removal that the library keeps for 30 days out of sight, as an attachment's is.

## Consequences

- Removing a version destroys nothing; an admin deletes it for good from the Trash.
- A version restored from the Trash comes back as an item, not as a version.
- Versions and attachments leave differently, because an attachment cannot be an item.
