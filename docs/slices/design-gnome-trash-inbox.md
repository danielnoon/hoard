# Slice: design-gnome-trash-inbox

- Track: design-gnome-trash-inbox, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md),
  [interaction.md](../design/interaction.md), [core.md](../design/core.md), the
  [mockups](../design/mockups/README.md)
- Issues taken: none
- Model: extra large. A design slice has no implementer: the track's session does the
  work, and the hardest decision is what the core offers for an item's state so that
  M3's selection and Android's M4 screens grow from it and do not reshape it.

## Goal

Acting on one item's Inbox and Trash state in the GNOME app, and what the core offers
for it to both apps, are written down and drawn, approved by the owner, at the level
from which `vm-item-states` and the three GNOME slices of `gnome-trash-inbox` can each
be planned with no design question left open.

## Acceptance checks

- [ ] [gnome-screens.md](../design/gnome-screens.md) says, for a wide and a narrow
      window: Move to Trash and Mark as Triaged in the viewer (header, item menu, keys)
      and on a tile (menu, key), and what M3's selection grows from; what the viewer
      and the grid show once the item has left the place, with the toasts and Undo; the
      Trash in the sidebar, its grid, order, empty state, the row above its grid, its
      tile's menu, its viewer and its details; Restore; Delete Permanently and Empty
      Trash for an admin, each with its dialog; the progress of an emptying; the keys;
      what a role that may not triage, and one that may not delete, sees; each
      failure; the icons and the starting copy. Shown by reading the sections against
      this list.
- [ ] Mockups of these are in `docs/design/mockups/gnome/`, each with its render and
      its callouts cited from the text, the gallery regenerated, and the map
      (`map/gnome`), `library` and the legends of the two menus' pictures agreeing
      with the text. Shown by `git status` after `render.py` reporting nothing changed.
- [ ] [interaction.md](../design/interaction.md) says what acting on an item's state is
      in the model both apps share and what the shell, a grid and the viewer need from
      the core for it, and [core.md](../design/core.md) gives the surface: each command
      with its signature, the records, statuses and errors added or changed, and the
      rules (what shows at once, what the grid and the viewer do with this device's own
      change, a command after a step or a dropped viewer, the emptying's progress).
- [ ] The row for this slice is gone from the open questions of
      [README.md](../design/README.md), and nothing the four build slices depend on is
      marked Open or Proposed. Shown by `grep`.
- [ ] The roadmap lines of `vm-item-states`, `vm-viewer-run`, `gnome-item-states`,
      `gnome-trash-place` and `gnome-delete-for-good` name the sections each builds, recut if the design
      asks for it, and the reviewer, given those lines and the design, finds no question
      a plan of each would have to put to the owner.
- [ ] A decision record holds what the owner chose where it changes a design or a
      decision approved before, or goes against the recommendation.
- [ ] The owner has approved the text and the mockups, with the date in State.
- [ ] The diff from the commit before `Plan slice design-gnome-trash-inbox` touches
      only `docs/`. Shown by `git diff --stat`.
- [ ] Every job that runs for the pull request has passed on its head commit.

## Out of scope

- Selection, and each of these actions over many items: M3
  ([decision 0081](../decisions/0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md)).
  This slice says only what M3 grows from.
- A lasting way to put an item back in the Inbox, and marking an item sensitive: M3.
- Searching the Trash: M3's design slices.
- Android's screens for any of it: M4's design slice. This slice fixes only what the
  core offers, with Android in mind.
- Any change to the server: `PATCH /api/items/{id}`, `POST /api/trash/empty`, the
  `purge` job's events and `delete-one-item`'s `DELETE /api/items/{id}` are used as
  designed. The grid's answer does not gain an item's Inbox state (owner, below).
- App code and core code: the four build slices of `gnome-trash-inbox`.

## Plan

1. **The owner's choices**, by the question tool: made on 2026-12-23, below.
2. **gnome-screens.md**: the sidebar's Trash row; the tile's menu and the grid's keys;
   a new section for an item's state (Move to Trash, Mark as Triaged, the toasts and
   Undo, what the grid and the viewer do after, the failures); the viewer's header,
   item menu, keys and the page for a trashed item; a new section for the Trash (its
   grid, order, row above the grid, empty state, tile menu, viewer, details, Restore,
   Delete Permanently, Empty Trash and its progress); roles; Keyboard Shortcuts;
   icons; reasons in words; what is asked of the core; what is left to the slices
   that build it.
3. **Mockups** in `mockups/gnome/`: the tile's menu and the viewer's header and item
   menu with the new actions; the toasts; the viewer's page for a trashed item; the
   Trash place (sidebar row, row above the grid, grid, empty state, emptying); the
   Trash's viewer; the two dialogs; a narrow window. The mockups that draw the sidebar
   or the two menus, and the map, are brought into line. Rendered with `render.py`,
   gallery regenerated.
4. **interaction.md**: Places; a new section of the shared model for acting on an
   item's state; "A library that changes"; the GNOME flows and their key tables; the
   shell, a grid and the viewer under what each screen needs from the core; the cut of
   the view-model slices.
5. **core.md**: the surface for an item's state, following the editing commands'
   pattern (async, naming the item by its id, answering a typed error): move to the
   Trash, restore, mark triaged, put back in the Inbox (for Undo), delete for good,
   empty the Trash; the shell's abilities and the emptying's progress from `job`
   events; the viewer's item carrying its Inbox and Trash state and telling a trashed
   item from one that is gone; what the grid and the viewer do with this device's own
   change.
6. **README.md and ROADMAP.md**: the open question removed; the four build slices'
   lines point at the sections they build, recut if the design asks for it.
7. **A decision record** for the owner's choices, numbered against `main`.
8. **Approval**: the owner reads the sections and the rendered mockups, on the private
   page the mockups' README describes.
9. **`finish-slice`**: the review on the extra-large model, its findings fixed, the
   slice closed.

## Decisions made here

The owner chose on 2026-12-23, by the question tool, the recommended option of each:

- **The viewer:** a trash button in the header, and a check-mark button beside it only
  while the item is in the Inbox; both also in the item menu. Over the item menu and
  keys alone.
- **After acting in the viewer:** it shows the next item at once, and the run being
  gone through does not move, as with an edit: the position and count stay, a trashed
  item stepped back to shows a page that says so, with Restore, and a triaged one
  shows as it is. The grid catches up when it is returned to. Over taking the item out
  of the run at once, and over staying on the item.
- **Undo:** Move to Trash and Mark as Triaged ask nothing and each shows a toast with
  Undo. Undo of Mark as Triaged puts that item back in the Inbox, which
  [decision 0081](../decisions/0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md)
  had left out of M2: the owner allows it as an undo, with no action of its own. Over
  Undo for the Trash alone, and over no toasts.
- **The grid, with no selection:** the tile's menu gains the actions and Delete
  trashes the focused tile; M3's selection uses the same menu and key. Over a button
  on the tile as well.
- **The sidebar:** Trash is the fourth row of the first group, after Tags, with no
  count. Over a group of its own after the collections.
- **The Trash's viewer:** the same viewer, stepping through the Trash, with Restore
  and, for an admin, Delete Permanently in the header's place of the two buttons; the
  details only show, for everyone. Over details that take edits there.
- **Emptying:** its progress shows in the Trash, in the row above its grid, and
  nowhere else but a toast when it fails. Over the sidebar's foot as well.
- **Mark as Triaged on a tile** is offered in the Inbox and in a search of the Inbox
  only; elsewhere it is the viewer's. Over adding the Inbox state to the grid's answer.

## State

Approved by the owner, 2026-12-23.

Planned on 2026-12-23. The owner answered the eight design questions above, then
approved the plan by the question tool.

Read for the track: decisions 0081, 0082, 0049, 0016; the roadmap; `interaction.md`;
`gnome-screens.md` (the window, a grid, the viewer, the details' saving and failures,
the main menu, icons, findings); `core.md` (the shell, a grid, the viewer, editing);
`data-model.md` (state); `auth.md` (capabilities); `server.md` (Trash, the `purge` job,
events, items); `hoard-api`'s `GridItem`, `Item` and `ItemStateChange`; the slice file
of `design-gnome-editing`.

What the reading found that the design stands on:

- `PATCH /api/items/{id}` takes `inbox`, `sensitive` and `trashed`, needs `triage`, and
  a trashed item keeps its Inbox state, so Restore brings it back as it was.
- A grid's item (`GridItem`) does not carry the Inbox state; the item the viewer reads
  (`Item`) carries `inbox` and `trashed_at`.
- The core's viewer already calls a trashed item `Gone` unless its grid is the Trash,
  reads a gone item again at a notice naming it, and is `Ready` again if it is back.
  While a viewer is open its grid does not reload for this device's own change.
- `job` events go to every stream and name the job's kind, so any device can show an
  emptying under way, whoever asked. `purge` reports progress per batch of 500 and
  counts only ready items that are not sensitive; sensitive ones are purged all the
  same, so the dialog promises no count. The server has no way to cancel the job.
- The shell has `see_trash` (`triage`) and `administer`; nothing yet says `empty_trash`.
- The description row saves on Ctrl+Enter, so that key is not free for triage.

Written on 2026-12-23: in `gnome-screens.md` the sections An item's state and The
Trash, with the sidebar, the tile's menu, the grid's and the viewer's keys, the
viewer's header, item menu and states, the details in the Trash, Keyboard Shortcuts,
reasons in words, what the core is asked for and what is left to the build; in
`interaction.md` Acting on an item's state, GNOME's Inbox and Trash, and what the
shell, a grid and the viewer need from the core; in `core.md` An item's state; six
mockups (`item-actions`, `viewer-trashed`, `trash`, `trash-states`, `trash-viewer`,
`item-states-narrow`), with `library`, the map and two legends brought into line;
decision 0083; the roadmap's lines; the open question's row. Issue #315 filed for the
flaw the design found and closes only in part.

Found in writing it: the library's snapshot does not hold positions still when an item
leaves a place, so a run that does not move needs the core's grid to keep departed
items and read on past them. Put to the owner again with the design.

Approved by the owner on 2026-12-23, by the question tool: the design and the
mockups; keeping the run still, knowing what it asks of the core; and the build cut
into two tracks, `item-states` (`vm-item-states`, `vm-viewer-run`) and
`gnome-trash-inbox` (its three GNOME slices).

A change to the plan, told to the owner with the approval: only `library` and `trash`
draw the sidebar's Trash row; the other pictures of the sidebar are left as they are,
and `gnome-screens.md` says so.

Settled by the session in writing the design, and listed to the owner at approval:
Ctrl+M marks triaged, Delete moves to the Trash, and in the Trash Delete is Delete
Permanently; Restore has no key and no toast; the Trash's header shows its name where
the search is; the row above its grid holds the count and Empty Trash. Settled by the
session and not listed: the tile dims while its action is on its way; Undo in the
viewer goes back to the item; one toast at a time; the wording of the toasts, the
dialogs and the failures; the commands are the shell's; `TrashEmptying` and when it is
`Failed`.

## Next step

`finish-slice`, step 5: the review on the extra-large model over the diff from
`d75d2eaa^`, then sort and fix its findings, tick the checks and close.
