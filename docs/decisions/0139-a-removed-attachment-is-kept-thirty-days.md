# 0139: A removed attachment is kept for thirty days

- Date: 2026-12-28
- Status: Accepted

## Context

An attachment is not media, so it cannot become an item in the Trash as a page does
([0136](0136-a-page-leaves-its-item-by-the-trash.md)). That decision kept every action
that destroys away from an editor.

## Decision

The owner chose the recommended option on 2026-12-28: Remove acts at once, with a
toast and Undo. The library keeps a removed attachment for 30 days, as it keeps a
refused item's record, and then deletes it.

Over a question that deletes for good, which gives an editor an action that destroys;
and over removing being an admin's alone.

## Consequences

- Nothing an editor does to an attachment destroys it at once.
- After the toast is gone no screen reaches a removed attachment: the 30 days serve an
  Undo that is still showing and nothing else.
- The library holds removed attachments and their bytes until the purge.
