# 0066: An item's tags and fields are edited in the GNOME details pane in M2

- Date: 2026-12-16
- Status: Accepted

## Context

The interaction model gave both apps one details surface and split it across
milestones: it shows an item in M2 and edits it from M3 on GNOME and M4 on Android
([interaction.md](../design/interaction.md#viewer-and-details)). The roadmap carried the
edit as "Tag editor" in M3's list, and `gnome-details`, merged on 2026-12-15, built the
pane with nothing in it editable.

On 2026-12-16 the owner tried that build on their desktop and asked where editing was:
"it should be possible to edit fields on items and add/remove tags with suggestions in
the image viewer properties panel". Nothing in M2's slices or backlog built it.

What is already there: the server's `PATCH /api/items/{id}/tags` and
`PATCH /api/items/{id}/fields`, tag suggestions in the server and the core, and the tag
entry with suggestions that
[Add With Options](../design/gnome-screens.md#add-with-options) designs and
`gnome-add-with-options` builds. What is not: an approved design of the pane while it
is edited, and edits in the core's viewer.

## Decision

The owner decided on 2026-12-16.

- Editing an item's tags and fields in the details pane was M3 on GNOME; it is M2 now,
  because a basic client that shows a library but cannot tag or correct what it shows is
  not yet useful day to day. Android's stays M4.
- What M2 edits: tags, added with suggestions and removed, a new tag made by typing its
  name; the title and the description; the built-in fields a person sets (rating,
  source, created); the values of custom fields that exist. Each edit saves itself.
- What stays M3: defining custom fields, filing an item into collections from the pane,
  edits over a selection, and the tag manager.
- The design comes first ([decision 0016](0016-app-design-before-app-code.md)): a track
  of one design slice, `design-gnome-editing`, which starts now and may run beside
  `gnome-adding` because it writes no app code. The build is a second track,
  `gnome-editing`, which starts when the design is approved and `gnome-adding` has
  merged, and reuses that track's tag entry.

## Consequences

- M2 on GNOME grows by one design slice and three build slices, and by an edit path in
  the core's viewer that Android inherits in M4.
- The core's edits are built before Android's screens for them are designed. The design
  slice settles what the core offers with both apps in mind, as the interaction model
  did for M2's view-models, so M4 does not reshape it.
- `gnome-editing` waits for `gnome-adding`. If that track is delayed, editing is too;
  the owner may reorder them, and the tag entry then moves to whichever is built first.
- M3's list loses the tag editor and keeps the tag manager and custom fields'
  definitions.
