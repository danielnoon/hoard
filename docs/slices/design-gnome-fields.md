# Slice: design-gnome-fields

- Track: design-gnome-library, milestone M3
- Design areas: [interaction.md](../design/interaction.md#library-settings),
  [gnome-screens.md](../design/gnome-screens.md#library-settings),
  [mockups](../design/mockups/README.md), [data-model.md](../design/data-model.md#fields),
  [server.md](../design/server.md#fields), [core.md](../design/core.md),
  [README.md](../design/README.md)
- Issues taken: #49 (hiding built-in fields a library does not use: decided, and
  designed for the server; the issue is closed by the slice that builds it)
- Model: extra large, a design slice: no implementer. The orchestrator writes the
  documents with the owner; the review is on the extra-large model.

## Goal

The design files say, with mockups the owner has approved, how an admin in the GNOME
app defines, changes, orders and deletes custom fields and hides built-in ones, and
what that does on every screen that shows fields, and the roadmap holds the slices
that build it.

## Acceptance checks

- [ ] `interaction.md` has the rules every app shares for fields (who; the built-in
  fields that can be hidden and what hiding does; making a field: name, type, key,
  choices; changing each and when the type cannot change; the order; deleting and
  what it asks), and the details, sort options and suggestions say they follow them.
- [ ] `gnome-screens.md` has "Fields" under Library Settings: the row on the first
  page, the Fields page (built-in switches, the custom list, its order by drag and
  by keys, New Field), a field's page (name, key, type, choices with adding, renaming,
  ordering and removing, Delete Field with its question), each refusal and toast with
  its copy, the narrow window; and the details, View Options and "Not confirmed"
  agree with it.
- [ ] Mockups exist as `docs/design/mockups/gnome/fields-*.html` with their `.png`,
  every part the text cites has a callout, and `index.html` is regenerated.
- [ ] `data-model.md` says what hiding and the order are; `server.md` names what is
  asked of the library, marked designed and not built; `core.md` names the state and
  commands as signatures.
- [ ] Each answer of the owner's that the rules for records call for is a record
  from 0207 on, indexed.
- [ ] `docs/ROADMAP.md` holds the slices that build the design, and the owner has
  approved the design (date in `docs/design/README.md`).
- [ ] `docs/design/mockups/options/` is absent at close.

## Out of scope

- Editing an item's field values: built, in the details.
- Fields of several values, new field types, a time of day in a date: not designed.
- Hiding a custom field without deleting it; hiding title, description or the
  library's own fields (added, kind, size and the rest).
- Fields on Android and Windows: M4's design slices, from the shared rules.
- Any code.

## Plan

No implementer: the orchestrator does this with the owner.

1. Put the questions to the owner. (Done 2026-12-30: three answers, below.)
2. Write the shared rules in `interaction.md` and the screens in `gnome-screens.md`.
3. Write what is asked of the data model, the server and the core.
4. Put to the owner each choice the writing turns up that is theirs.
5. Draw the mockups: `fields-page` (the Fields page; dragging a row), `fields-one`
   (a field's page for a choice field and a text field, New Field, Delete's
   question, a type that cannot change), `fields-narrow`.
6. Cut the build slices into `docs/ROADMAP.md`.
7. Put the gallery on the owner's review page, show the documents and mockups,
   record the approval.
8. `finish-slice`, with the review on the extra-large model.

## Decisions made here

The owner's answers of 2026-12-30:

1. Fields are a page of Library Settings, for an admin: built-in fields with a switch
   each, then the custom fields, each with a page of its own.
2. A hidden built-in field is out of sight on every device (the details, the sort
   options, the suggestions) and keeps its values, which a typed query still finds
   (0207).
3. Custom fields are in an order the admin sets, and every list of fields follows it.

4. A field's name in searches is made from its name as that is typed, and editable.
5. Removing a choice that items have is refused, saying how many.

## State

Approved by the owner, 2026-12-30. Steps 1 to 7 are done: the owner approved the design
on 2026-12-30. Decision 0207.

finish-slice: the review ran on the extra-large model (one pass, 12 findings); all
fixed in this slice's files, not reviewed again.

## Next step

Step 8: the review on the extra-large model, fix, close.
