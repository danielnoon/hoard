# 0136: A page leaves its item by the Trash

- Date: 2026-12-28
- Status: Accepted

## Context

Taking a page out of an item for good would delete a file. Only an admin deletes for
good, from the Trash ([auth.md](../design/auth.md#users-and-roles)), and only what
destroys asks first.

## Decision

The owner chose the recommended option on 2026-12-28: Move to Trash on a page makes
it an item of its own in the Trash, with Undo. Nothing deletes a page directly.

Over deleting the page and its file at once, behind a question, which would give an
editor an action that destroys.

## Consequences

- Removing a page destroys nothing and asks nothing. The file goes when the Trash is
  emptied.
- A page restored from the Trash comes back as an item, and is combined again if it
  is wanted back in its item after the Undo is gone.
