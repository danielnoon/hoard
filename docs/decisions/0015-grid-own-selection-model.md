# 0015: The grid has its own selection model

- Date: 2026-12-08
- Status: Accepted; where the selection is held is changed by 0109

## Context

The design needs multi-selection over large ranges for bulk operations. GTK's
`GtkMultiSelection` fetches every item whose selection changes and holds a reference
to it, so it can follow items across list changes (`gtk_multi_selection_toggle_selection`
in `gtkmultiselection.c`, GTK 4.24.1, read on 2026-12-08). Over a sparse model that
turns "select all" into creating every item. Measured in `spike-grid-100k` on the
owner's desktop: select all took 41 ms and created 100k objects at 100k items, and
636 ms with 1M objects and 246 MB more resident memory at 1M, which stayed after the
selection was cleared. A selection model that is only a bitset of positions took
0.6 ms at either size and created nothing.

## Decision

The GNOME grid uses its own `GtkSelectionModel`: a `gtk::Bitset` of positions over the
sparse list model, which never asks the model for items. `GtkMultiSelection` is not
used for the library grid. The owner accepted this on 2026-12-08.

## Consequences

- Selecting any range costs the same at 1M items as at 100.
- The selection does not follow items on its own, and after "select all" over 1M items
  almost none of the selected positions are loaded. How a selection is named to the
  server for a bulk operation, and kept correct when the result changes, is open
  ([gnome.md](../design/gnome.md#grid)).
- Small lists elsewhere in the app may still use GTK's selection models.
