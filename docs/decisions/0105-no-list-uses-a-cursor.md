# 0105: No list uses a cursor

- Date: 2026-12-25
- Status: Accepted

## Context

[Decision 0014](0014-grid-fetched-by-position.md) fetches a grid's contents by position and
says that other lists, such as devices, users and jobs, keep cursor pagination. None was
built that way. The children of a tag and of a collection, which can be many, are drawn as
folder tiles in a grid and are read by offset and limit with a snapshot. Users, devices,
and custom fields are few and are returned whole, and tag suggestions are the best few up
to a limit. No operation lists jobs.

## Decision

The owner's choice, 2026-12-25: record what is built, over keeping cursors as the goal.

- A list that a person scrolls through is a range by position, as a grid is.
- A list bounded by something small is returned whole.
- No list uses a cursor.

## Consequences

- 0014 stands for grids; its sentence about other lists no longer holds.
- A list of jobs, if one is built (issue #41), follows the same two rules.
