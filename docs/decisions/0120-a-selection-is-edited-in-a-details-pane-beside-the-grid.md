# 0120: A selection is edited in a details pane beside the grid

- Date: 2026-12-28
- Status: Accepted

## Context

The roadmap gave tags and field values over a selection to "the details pane of a
selection" ([decision 0125](0125-edits-over-a-selection-are-designed-in-a-slice-of-their-own.md)).
In the GNOME app the details pane existed only in the viewer, beside one item's media
([gnome-screens.md](../design/gnome-screens.md#details)). The grid's page had none.

## Decision

The owner chose the recommended option on 2026-12-28: while items are selected, a
pane 320 sp wide at the end of the grid holds the selection's details, shown and
hidden by F9 and a Details button in the action bar, and a bottom sheet in a narrow
window as the viewer's details are.

Over a dialog, "Edit 12 Items…", which is simpler and the same at every width, and
covers the grid so that the selection cannot change while it is open.

## Consequences

- The grid stays in use beside the pane: tiles are selected and taken out, and the
  pane follows.
- An edit does not end the mode, unlike a selection's other actions.
- F9 means the details while selecting, at every width; in a narrow window the
  sidebar is then opened by its button alone.
- The pane reuses the rows of one item's form, without the parts decision 0123 leaves
  out.
