# 0091: A reload under an open viewer keeps the departed at their places

- Date: 2026-12-23
- Status: Accepted

## Context

[Decision 0083](0083-how-the-gnome-app-acts-on-one-items-state.md) has the run stay
still while a viewer goes through it: an item this device took out keeps its position
until the viewer closes. The design made one exception, that any reload of the grid
forgets those items. Building it (`vm-viewer-run`) showed what follows: the viewer keeps
its position while the run closes up under it, and the next step skips one item for each
item taken out before it. With three items trashed and the viewer on item 5, a reload
made Next show item 9.

It is within reach: F5 reloads the grid behind the viewer in the GNOME app, and by its
code so does another device's change while the grid is at its top.

## Decision

A reload in the same order under an open viewer keeps the departed at their positions,
and a command answered for an item whose page is not read again yet makes it depart from
the position it was held at (owner, 2026-12-23). A new order or a new search still
forgets them. Over moving the viewer's position along with the run, which changes the
position and the count under the person looking, and over accepting the skip.

The owner had this change land with the code in the track's own pull request, as no other
branch has the rule.

## Consequences

- Nothing moves under a viewer by what this device did, reloads included.
- Where another device changed the list as well, the kept positions are off by that
  change, as a reload's always were for the viewer (issue #315).
- A reload can no longer be counted on to clear the departed: only the last viewer's
  drop, a new order and a new search do.
