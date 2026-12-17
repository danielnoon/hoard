# Slice: design-gnome-editing

- Track: design-gnome-editing, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md#details),
  [interaction.md](../design/interaction.md#viewer-and-details),
  [core.md](../design/core.md#what-lives-in-the-core), the
  [mockups](../design/mockups/README.md)
- Issues taken: none
- Model: extra large. A design slice has no implementer: the track's session does the
  work, and the hardest decision is what the core's viewer offers for an edit so that
  Android's M4 screens do not reshape it.

## Goal

The GNOME details pane while it is edited, and what the core's viewer offers for an
edit, are written down and drawn, approved by the owner, at the level from which
`vm-item-editing` and the GNOME slices that build the pane's editing (`gnome-details-tags`
and `gnome-details-fields`, which this slice proposes to split into
`gnome-details-text` and `gnome-details-picks`) can each be planned with no design
question left open.

## Acceptance checks

- [ ] [gnome-screens.md](../design/gnome-screens.md#details) says, for the pane beside
      the media and for the sheet in a narrow window: how a tag is added with
      suggestions, made by typing its name, and removed; how the title, the description,
      each built-in field a person sets and a custom field's value of each of the six
      types is edited, set where it was empty and cleared; when an edit saves; how one
      that is not valid, one that fails and one overtaken from another device show; the
      keys; what someone who may not edit sees. Shown by reading the section against
      this list.
- [ ] Mockups of the pane while edited are in `docs/design/mockups/gnome/`, each with
      its render and its callouts cited from the text, and the gallery is regenerated.
      Shown by `git status` after `render.py` reporting nothing changed.
- [ ] [interaction.md](../design/interaction.md) says what editing is in both apps'
      shared model and what the viewer needs from the core for it, and
      [core.md](../design/core.md) gives the viewer's edit surface: each command with
      its signature, the records and errors it adds or changes, and the rules (order,
      what shows at once, what is read again, a step or a dropped viewer).
- [ ] The row for this slice is gone from the open questions of
      [README.md](../design/README.md), and nothing the three build slices depend on is
      marked Open or Proposed. Shown by `grep`.
- [ ] The roadmap lines of `vm-item-editing`, `gnome-details-tags` and the slices
      that build the fields name the sections each builds, and the reviewer, given
      those lines and the design, finds no question a plan of each would have to put to
      the owner.
- [ ] A decision record holds what the owner chose where it changes a design approved
      before or goes against the recommendation.
- [ ] The owner has approved the text and the mockups, with the date in State.
- [ ] The diff from the commit before `Plan slice design-gnome-editing` touches only
      `docs/`. Shown by `git diff --stat`.
- [ ] Every job that runs for the pull request has passed on its head commit.

## Out of scope

- Defining custom fields, filing an item into collections from the pane, edits over a
  selection, and the tag manager: M3
  ([decision 0066](../decisions/0066-gnome-details-are-edited-in-m2.md)).
- Marking an item sensitive or triaged, and moving it to the Trash, from the pane: M3,
  with the actions that need `triage`.
- Android's screens for editing: M4's design slice. This slice fixes only what the core
  offers, with Android in mind.
- Undo of an edit: with M3's selection and bulk operations
  ([data-model.md](../design/data-model.md#attribution)).
- Edits kept while the library cannot be reached and sent later: not designed; an edit
  that cannot be sent fails.
- Any change to the server: the two endpoints and tag suggestions are used as built.
- App code and core code: the three build slices.

## Plan

1. **The owner's choices**, by the question tool, recommended option first:
   - which fields someone who may edit sees: every field, set or not, or only those
     with a value and a way to add another;
   - the title and the description while editable: rows like the fields, or the large
     text edited in place;
   - when typed text saves: on Enter and on leaving the field, with an apply button, or
     while typing;
   - how a save that fails shows: in the row, as a toast, or both by kind;
   - what shows when another device changes the field being typed in;
   - how a date is edited, and whether its time of day is;
   - whether Page Up and Page Down step to the previous and next item with the focus in
     the pane, the focus staying in the same field, which changes
     [the keys approved](../design/gnome-screens.md#pointer-and-keys).
2. **gnome-screens.md, Details**: what an editor sees and what a viewer sees; the tag
   entry of [Add With Options](../design/gnome-screens.md#add-with-options) in the
   pane, saving each chip as it is made; a row per type (text, web address, number,
   rating, date, yes or no, single choice), empty and set; saving, not valid, failed,
   overtaken; the pane updating in place from item to item with the focus kept; the
   keys; the narrow sheet; closing and quitting with an edit on its way; the icons and
   starting copy; what is left to the slices that build it.
3. **Mockups** in `mockups/gnome/`: the pane as an editor sees it; tags being typed with
   suggestions; the rows by type with a date and a choice open; the states (not valid,
   not saved, changed elsewhere, someone who may not edit); the sheet in a narrow
   window. `viewer-details`'s legend, which says editing is M3's, is corrected.
   Rendered with `render.py`, gallery regenerated.
4. **interaction.md**: "Viewer and details" (the shared rules of an edit), GNOME's
   viewing keys, "The viewer" under what each screen needs from the core, and the table
   of view-model slices.
5. **core.md**: the viewer's edit surface, following `make_collection`'s pattern (an
   async command answering a typed error): commands for a tag added and removed and a
   field set and cleared; `Details` listing every field with its type, whether it can
   be edited and a choice field's choices; the abilities the shell adds; how an edit
   shows at once, is sent in order, is read again, and survives a step or a dropped
   viewer.
6. **README.md and ROADMAP.md**: the open question removed; the three build slices'
   lines point at the sections they build.
7. **A decision record** for the owner's choices of step 1, numbered against `main`
   when the track merges.
8. **Approval**: the owner reads the sections and the rendered mockups.
9. **`finish-slice`**: the review on the extra-large model, its findings fixed, the
   slice closed.

## Decisions made here

The owner chose on 2026-12-16, by the question tool, the recommended option of each
([decision 0074](../decisions/0074-the-gnome-details-pane-while-it-is-edited.md)):

- Someone who may edit sees every field as a row on every item, set or not.
- The title and the description are rows like the fields.
- Page Up and Page Down step from anywhere on the viewer's page, the details included,
  the focus staying on the same control.
- Typed text saves on Enter and on leaving its row.
- A save that fails: typed text stays, marked, with Try Again; a pick goes back, with a
  toast.
- Text being typed stays when another device changes its field, with a note.
- A date is edited as its day, typed or picked; the time of day is kept, and a new
  value is at noon.

Settled by the session in writing the design, and put to the owner with the design for
approval:

- Artist is among the built-in fields a person sets, as the server's endpoint has it.
- The order of the fields: Rating, Artist, Source, Created, the custom fields by name,
  Added, Changed.
- Ctrl+T, "Add tags", puts the focus in the tag entry.
- Escape's order on the viewer's page gains two steps: put back unsaved text, then
  move the focus from the details to the media.
- Backspace in the empty tag entry moves the focus to the last chip and removes
  nothing; a second press removes.
- A tag added shows when the library has answered; a tag removed and a field edited
  show at once.
- Quitting waits two seconds at most for edits on their way.
- `gnome-details-fields` is split into `gnome-details-text` (the rows typed in) and
  `gnome-details-picks` (the rows picked from), which makes `gnome-editing` a track of
  four slices. A roadmap change: the owner's to agree.

## State

Planned on 2026-12-16. The owner answered the plan's design questions and left the
question that approves the plan itself unanswered; the session went on, on the
assumption that the plan stands, to be confirmed with the design's approval.

Written on 2026-12-16: the Details sections of `gnome-screens.md`, "Editing in the
details" and the viewer's needs in `interaction.md`, "Editing an item" in `core.md`,
five mockups (`details-edit`, `details-tags`, `details-fields`, `details-states`,
`details-narrow`), decision 0074, the roadmap's lines and the open question's row. Not
yet approved by the owner; not yet reviewed.

Read for the track: decision 0066, the
roadmap, `gnome-screens.md` (the viewer, Details, Add With Options), `interaction.md`,
`core.md` (the viewer), `data-model.md` (tags, fields), `server.md` (items, fields,
tags, events, errors), `auth.md` (capabilities), the built pane
(`crates/hoard-gnome/src/viewer/details_pane.rs`) and the core's viewer
(`crates/hoard-core/src/viewer/`).

What the reading found that the design stands on:

- Neither endpoint takes a version or a precondition: a field is last write wins, and
  tags are pairs added and removed, so two devices never overwrite each other's tags.
- The server puts no limit on the length of a title, a description, an artist or a
  custom text; a web address is at most 2048 characters and a tag's name 128.
- A tag added by a name no tag has is made at the root and needs
  `create_tags_and_collections`; a tag added by an ID that is no tag is
  `invalid_request`.
- The built pane redraws every section at each change of the viewer's state and sends
  the focus back to the media, which an edit in progress cannot live with.
- While a viewer is open its grid does not reload, so an edit never moves the run of
  items being gone through.
- libadwaita 1.10 and GTK 4.24 have no date picker and no entry row of several lines.

## Next step

Put the design and the rendered mockups to the owner for approval, with the plan's
approval, the split of `gnome-details-fields` and the points the session settled. Then
`finish-slice`.
