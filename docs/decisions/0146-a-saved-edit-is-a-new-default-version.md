# 0146: A saved edit is a new default version

- Date: 2026-12-29
- Status: Accepted

## Context

The data model said that an edit makes a version and makes it the default. Versions
now have a screen
([0141](0141-a-pages-versions-are-switched-over-the-media-and-managed-in-the-details.md)),
so edits could pile up in it.

## Decision

The owner chose the recommended option on 2026-12-29: each Save adds a version and
makes it the default, and the version it was made from stays. Undo on the toast takes
the new version out again.

Over an edit replacing the edit before it, which keeps one edited version a page and
moves the earlier to the Trash.

With the design's approval the same day, the owner chose that this Undo deletes the
version the edit made (recommended), over moving it to the Trash as an item, where
undone edits would collect.

## Consequences

- Editing never loses the picture as it was: it is a version of the page.
- A picture edited several times holds a version for each, until someone moves them to
  the Trash.
- Undo deletes the version the edit made, the one file an undo deletes: the library
  made it a moment before, from a version that stays.
