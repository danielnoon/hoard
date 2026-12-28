# 0109: The core's grid holds the selection; changes 0015

- Date: 2026-12-28
- Status: Accepted

## Context

[Decision 0015](0015-grid-own-selection-model.md) gave the GNOME grid a selection model
of its own, a bitset of positions, and left open who owns the selection. Android and
Windows need the same state and the same rules for a result that changes, and the
core's grid already keeps what this device took out of a run
([core.md](../design/core.md#an-items-state)).
[Decision 0108](0108-a-selection-is-made-of-items.md) makes a selection items, which a
bitset of positions cannot hold.

## Decision

The owner chose the recommended option on 2026-12-28, over each app holding its own
selection and handing it to the core to act: the selection is state of the core's grid,
one for GNOME, Android and Windows. GNOME's `GtkSelectionModel` stays a model of the
app's own and reads the core's selection; it holds no selection itself.

## Consequences

- 0015 stands in what it measured and in what it rules out: `GtkMultiSelection` is not
  used for the library grid, and selecting costs the same at any size. Its bitset of
  positions is no longer the selection: at most it is GNOME's picture of the core's,
  for the positions GTK asks about.
- The rules for a selection under a reload, a new order and items that leave are
  written and tested once, in the core.
- A selection belongs to one grid: two windows, or a grid and a search, do not share
  one.
