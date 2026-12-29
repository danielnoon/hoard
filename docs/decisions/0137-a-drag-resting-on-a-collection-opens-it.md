# 0137: A drag resting on a collection opens it

- Date: 2026-12-28
- Status: Accepted

## Context

The sidebar is flat, so a collection inside another is not on screen when a drag
begins. `AdwSidebar` can activate a row a drag rests on for 500 ms
(`drag-motion-activate`), and Files opens a folder under a resting drag after the same
time.

## Decision

The owner chose the recommended option: a drag held still for half a second over a
sidebar row, a folder tile or a part of the path bar shows that place. For folder tiles
and the path bar the timer is the app's.

## Consequences

- M2 turned `drag-motion-activate` off, because the whole window was one drop target;
  M3 turns it on.
- A selection ends with leaving its place, so a drag carries its items by themselves
  from the moment it begins, and the drop still files them.
