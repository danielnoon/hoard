# 0115: A tile shows that its item is sensitive, to someone who sees sensitive items

- Date: 2026-12-28
- Status: Accepted

## Context

Someone who sees sensitive items meets them among the others in every grid, and nothing
on a tile tells them apart. Marking keeps their tiles in place
([decision 0114](0114-anyone-who-may-triage-marks-items-sensitive.md)), so without a
mark on the tile nothing shows that it worked, or which of a selection can be
unmarked. A grid's answer does not say whether an item is sensitive.
[Decision 0083](0083-how-the-gnome-app-acts-on-one-items-state.md) declined adding the
Inbox state to the grid's answer for a like purpose.

## Decision

The owner chose the recommended option on 2026-12-28, over no badge with both Mark and
Unmark always offered: a sensitive item's tile carries a small badge, the grid's answer
gains `sensitive`, and a menu offers Mark as Sensitive or the unmarking as fits what is
selected.

## Consequences

- Only someone who sees sensitive items ever receives a sensitive item, so only they
  ever see the badge. Whoever looks over their shoulder sees which tiles are marked;
  the thumbnails already show as much.
- The Inbox state stays out of the grid's answer: 0083 is not changed by this. A tile
  still offers Mark as Triaged only where every item is in the Inbox.
- Over "everything in this result" the app does not know every item's state, and
  offers both.
