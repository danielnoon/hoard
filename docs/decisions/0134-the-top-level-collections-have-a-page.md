# 0134: The top-level collections have a page of their own, and their sidebar rows a menu

- Date: 2026-12-28
- Status: Accepted

## Context

`AdwSidebar` takes a drop on a row, and has no drag source and no drop between rows
(read in libadwaita 1.10.0's source, 2026-12-28), so the top-level collections cannot be
dragged in the sidebar. On GNOME the top level of collections had no screen: the sidebar
listed it.

## Decision

Offered menu and keys on the sidebar's rows (recommended), a page of the top-level
collections as folder tiles, or rows of the app's own, the owner asked for the first two
together. The page is reached from the sidebar's "Collections" heading, the owner's own
idea. That heading is a plain label in libadwaita 1.10; asked how to put it, the owner
chose the recommended course: the design says the heading opens the page, the slice
that builds it confirms that with the real widget first, and where it cannot be done
cleanly it falls back to a first row "All Collections" and comes back to the owner.

## Consequences

- The path bar of every collection starts at "Collections", and Alt+Up from a
  top-level collection goes there.
- Top-level collections are dragged, to reorder and to nest, on that page and nowhere
  else.
- The core already has the place (`Place::Collections`).
