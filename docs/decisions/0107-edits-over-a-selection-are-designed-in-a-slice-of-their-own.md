# 0107: Tags and field values over a selection are designed in a slice of their own

- Date: 2026-12-28
- Status: Accepted

## Context

M3's roadmap gave selection one design slice, `design-gnome-selection`. Its line names
selecting, acting on a selection's state, undo and marking sensitive. Adding and
removing tags and setting a field's value over many items
([search-and-viewing.md](../design/search-and-viewing.md#selection-and-bulk-operations))
were in no design slice's line. The slice's plan recommended designing them here, as
the details pane of a selection.

## Decision

The owner's choice, 2026-12-28, over the recommendation and over giving tags to
`design-gnome-tags` and fields to `design-gnome-fields`: a second slice of the same
track, `design-gnome-selection-edits`, designs them after `design-gnome-selection`.

## Consequences

- `design-gnome-selection` leaves them their place and designs neither: F9 with items
  selected, and room in the library's operation over many items for a change of tags
  and of fields.
- The track's pull request holds both slices, so the tracks that start after it
  (`design-gnome-organising`, `design-gnome-items`) wait for both.
- Whether an edit over a selection has an undo is the second slice's question;
  [decision 0112](0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md)
  settles it for one item's details.
