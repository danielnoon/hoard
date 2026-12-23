# 0081: The GNOME app acts on the Inbox and the Trash in M2, one item at a time

- Date: 2026-12-22
- Status: Accepted; the undo of a mark is set by 0083

## Context

The interaction model made the Inbox a place to browse in M2 and left acting on it to
M3: marking an item triaged, moving one to the Trash, and the Trash place itself
([interaction.md](../design/interaction.md#every-area-of-v1)). The roadmap carried them
as "Inbox and Trash" in M3's list, beside selection and bulk operations.

On 2026-12-22, with M2's GNOME app showing, adding to and editing a library, the owner
asked for them sooner: "I kind of want to pull trash and inbox up soon so that I can
delete some things in my library. I think that's the last thing that I *need* need to
start curating my personal library. and the dev library can start to be used
exclusively for debugging and user testing".

What is already there: the server's `PATCH /api/items/{id}` for the three states, the
Trash's grid, `POST /api/trash/empty` and its `purge` job; in the core, both calls, the
Trash as a grid's place with its own order, and the shell's ability to see the Trash.
What is not: commands in the core's viewer and grid that change an item's state, the
Trash in the GNOME sidebar, any control that trashes, restores or marks triaged, and an
approved design of those screens.

## Decision

The owner decided on 2026-12-22.

- Acting on the Inbox and the Trash in the GNOME app was M3's; one item at a time it is
  M2's now, because deleting is the last thing needed to start curating a real library,
  which frees the development library for debugging and user testing. Android's stays
  M4.
- What M2 builds on GNOME: moving an item to the Trash from the viewer and from the
  grid; the Trash as a place, for those who may see it, with Restore on an item,
  deleting one item for good and Empty Trash
  ([decision 0082](0082-one-trashed-item-can-be-deleted-for-good.md)); marking an item
  triaged from the viewer and from the grid, which takes it out of the Inbox.
- Marking triaged is the only way out of the Inbox, as
  [data-model.md](../design/data-model.md#state) has it: nothing leaves on its own when
  it is tagged or filed. M2 offers no way to put an item back in the Inbox (owner's
  choice, over offering both directions).
- What stays M3: selection, and every one of these actions over many items; searching
  the Trash.
- The design comes first ([decision 0016](0016-app-design-before-app-code.md)): a track
  of one design slice, `design-gnome-trash-inbox`, which writes no app code and may run
  beside any GNOME track. The build is a second track, `gnome-trash-inbox`, which starts
  when the design is approved and `delete-one-item` has merged.

## Consequences

- M2 on GNOME grows by one design slice and four build slices, the first of them in the
  core, and by one server slice. The core's commands are built before Android's screens
  for them are designed; the design slice settles them with both apps in mind, as it
  did for editing ([decision 0066](0066-gnome-details-are-edited-in-m2.md)).
- The grid gains actions on one item before it has a selection. The design slice says
  how an item in the grid is acted on without one, in a way M3's selection can grow
  from rather than replace.
- An item triaged by mistake stays out of the Inbox until M3, or until `hoard-dev` puts
  it back.
- M3's list keeps selection and bulk operations and loses "Inbox and Trash".
