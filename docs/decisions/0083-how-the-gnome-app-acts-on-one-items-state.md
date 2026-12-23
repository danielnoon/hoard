# 0083: How the GNOME app acts on one item's Inbox and Trash state

- Date: 2026-12-23
- Status: Accepted

## Context

[Decision 0081](0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md) pulled acting on
the Inbox and the Trash, one item at a time, into M2 on GNOME, and left the screens to
a design slice, `design-gnome-trash-inbox`. The slice put eight choices to the owner on
2026-12-23, each with a recommendation. Three facts read on that day bear on them:

- A grid's answer does not say whether an item is in the Inbox; the item the viewer
  reads does ([server.md](../design/server.md#grids)).
- The library's snapshot does not hold a grid's positions still when an item leaves a
  place, so a range read after an item left starts one item late.
- The `purge` job that empties the Trash reports to every device, counts only what
  every user may know of, and cannot be cancelled.

## Decision

The owner chose the recommended option of each.

- **In the viewer** the header has a button for Move to Trash and, while the item is
  in the Inbox, one for Mark as Triaged; both are in the item menu too. Over the menu
  and the keys alone.
- **After acting, the viewer shows the next item, and the run does not move:** the
  position and count stay, an item in the Trash that is stepped back to says so and
  offers Restore, and the grid catches up when it is returned to. Over taking the item
  out of the run at once, and over staying on the item.
- **Nothing is asked, and a toast offers Undo**, for Move to Trash and for Mark as
  Triaged. The undo of a mark puts that item back in the Inbox. This changes decision
  0081, which gave M2 no way to put an item back: there is still no action for it, only
  the undo of a mark, for as long as its toast shows. Over Undo for the Trash alone,
  and over no toasts.
- **In the grid, with no selection,** the tile's menu has the actions and Delete moves
  the focused tile to the Trash. Over a button drawn on the tile as well.
- **The Trash is the fourth row of the sidebar's first group**, with no count. Over a
  group of its own after the collections.
- **The Trash's viewer** is the same viewer, with Restore in the header and details
  that only show, for everyone. Over details that take edits there.
- **An emptying's progress shows in the Trash and nowhere else.** Over the foot of the
  sidebar as well.
- **A tile offers Mark as Triaged only in the Inbox and a search of it.** Elsewhere it
  is the viewer's. Over adding the Inbox state to the grid's answer.

## Consequences

- M3's selection replaces nothing: the same menu entries and keys act on the selection
  when there is one, and a tile's corner is free for its mark.
- A run that does not move, read from a library whose positions do, needs the core's
  grid to keep each item this device took out at its position while a viewer is open,
  and to read on past it by the count of such items
  ([core.md](../design/core.md#an-items-state)). This was not known when the choice was
  put as the smallest change in the core, and was put to the owner again with the
  design. What the core cannot tell has left still shifts what is read after it (issue
  #315).
- The build is two tracks where decision 0081 had one: `item-states` for the core,
  whose second slice is that work in the grid, then `gnome-trash-inbox` for the app
  (owner, 2026-12-23).
- A slip of Ctrl+M can be undone for five seconds and not after, until M3 or
  `hoard-dev`.
- An emptying started and then left is not seen from another place of the app; a
  failure is said in a toast.
- An item in the Inbox seen in All or a collection is marked triaged by opening it.
