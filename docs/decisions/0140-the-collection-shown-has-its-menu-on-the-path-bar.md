# 0140: The collection shown has its menu on the path bar

- Date: 2026-12-28
- Status: Accepted

## Context

A collection's actions are on its sidebar row and its folder tile. A nested
collection that is being shown has neither on screen.

## Decision

The owner chose the recommended option, over a section of View Options and over
going up a level: the path bar's last part, the place shown, is a menu button for a
collection, and a right-click on any collection in the path bar opens that one's
menu.

## Consequences

- The last part of the path bar did nothing in M2. For a tag, and for a role that
  cannot arrange collections, it still does nothing.
