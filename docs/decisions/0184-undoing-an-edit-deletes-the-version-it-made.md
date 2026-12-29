# 0184: Undoing an edit deletes the version it made

- Date: 2026-12-28
- Status: Accepted

## Context

Every other undo in Hoard puts something back and deletes nothing: a version taken out
of its page is an item in the Trash. The Undo offered when an edit is saved
([0180](0180-a-saved-edit-is-a-new-default-version.md)) has a version to be rid of
that the library made itself, from a version that stays.

## Decision

The owner chose the recommended option on 2026-12-28: that Undo makes the earlier
version the default again and deletes the version the edit made.

Over moving it to the Trash as an item, where undone edits would collect until the
Trash is emptied.

The independent review of the design then bounded it: the library takes this undo only
from the person who saved the edit, for 24 hours, while the edit is still the page's
default, nothing has been edited from it and the earlier default is still the page's.
A blob another version refers to is kept.
The owner kept that bound on 2026-12-29, over an undo taken only while the toast
shows and over one with no bound of time or person.

## Consequences

- A person without the right to delete for good can delete one thing: an edit of their
  own, within a day.
- An edit that no longer meets those conditions is a version like any other and leaves
  by the Trash.
- The app says "The edit couldn't be undone" when the library refuses.
