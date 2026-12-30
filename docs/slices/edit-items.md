# Slice: edit-items

- Track: server-selection, milestone M3
- Design areas: [server.md](../design/server.md#many-items-at-once) ("Edits over a selection", "What a selection has in common"), [data-model.md](../design/data-model.md#fields), [auth.md](../design/auth.md) (the boundary, the table of operations)
- Issues taken: none
- Model: large; the values a field's change must answer and put back exactly

## Goal

`PATCH /api/items` gives a tag to a selection, takes one off it, sets or clears one field
and puts the replaced values back, and `POST /api/items/summary` says what a selection has
in common.

## Acceptance checks

- [ ] `add_tag`, by ID and by name or alias, gives the tag to every item of the selection
  that does not carry it itself, and answers `count`, `changed` and `tag`. A name no tag
  has makes a tag at the root, announced by `tags_changed`; without
  `create_tags_and_collections` it is `forbidden` and nothing is applied. `remove_tag`
  takes it off every item that carries it itself, not a tag beneath it. An ID that is no
  tag is `not_found` for both, with nothing applied.
- [ ] `field` sets, or with null clears, one editable field, built-in (rating, artist,
  album, source, date) or custom of each of the six types, on every item whose value is
  another, and answers `was`: one entry for each value held, null for none, naming between
  them exactly the items of `changed`. `title`, `description`, a key that cannot be edited,
  an unknown key and a value the field does not take are `invalid_request`.
- [ ] `restore` with that `was` puts back every item's value exactly, for each of those
  fields and with many different values in one request, whatever the items hold by then. A
  field that is gone, a value its field does not take by now (another type, a removed
  choice), an item named twice and
  more than `SELECTION_IDS` items are `invalid_request` with nothing applied. An item that
  is gone or that the caller does not see is passed over.
- [ ] A selection by a query that the edit makes false (`tag` of the tag removed,
  `rating:3` while the rating is set to 4, `changed:` of a range) is edited in full, and its
  changed dates are set.
- [ ] Items already as asked are in neither `count` nor `changed`, and keep their changed
  date. Notices are those of every change over a selection; a processing item is in none.
- [ ] More than `SELECTION_IDS` items changed answers `changed: null` and `was: null`; so
  does a `field` change whose replaced values are together too long to send back in one
  request. Whatever `was` a `field` change answers is accepted as a `restore`.
- [ ] `POST /api/items/summary` answers `count`, the tags every item carries itself and, for
  each field a person sets but the title and the description, in the designed order, `held`
  as `none`, `same` with its `value`, or `mixed`. Shown for no item, one item, items that
  agree, items that differ, and some with no value (`mixed`), through the sensitive filter.
- [ ] Capabilities: each change needs its own and no other; `in` the Trash, and trashed items
  named by `items`, need `triage`, without which the first is `forbidden` and the others are
  passed over. The summary needs `view`.
- [ ] Measured at 100,000 items in a library of 1,000,000: `add_tag` and `remove_tag` within
  2 s, `field` replacing 100,000 different values and its `restore` within 5 s, the summary
  within 1 s; the figures and budgets are in server.md.
- [ ] The core's client has both calls and `hoard-dev` sends them.

## Out of scope

- `file`, `unfile`, `refile`: `file-items`. The tag manager's operations: `manage-tags`.
- The summary in the core's grid, and every screen: `vm-selection-edits`,
  `gnome-selection-details`.
- A `title` or `description` over a selection (decision 0123).

## Plan

1. **Types** (`hoard-api`): `SelectionChange.of` becomes `Option<Selection>`, and the struct
   gains `add_tag: Option<TagChoice>`, `remove_tag: Option<TagId>`, `field:
   Option<FieldEdit { key, value: Option<FieldValue> }>` (value required to be present, null
   clears) and `restore: Option<FieldRestore { key, was: Vec<FieldWas> }>`; `FieldWas {
   value: Option<FieldValue>, items: Vec<ItemId> }`. `of` is required with every change but
   `restore`, which refuses it. `ItemsChanged` gains `tag: Option<TagRef>` and `was:
   Option<Vec<FieldWas>>`, each left out where the change does not answer it, `was` null
   where it could not be sent back. `SummaryRequest { of }`, `SelectionSummary { count, tags:
   Vec<TagRef>, fields: Vec<SummaryField { key, held, value }> }`, `Held { None, Same, Mixed }`.
2. **Capabilities.** The boundary reads one capability per operation. It also takes a list of
   alternatives, as OpenAPI writes them (`security(("device" = ["triage"]), ("device" =
   ["edit_items"]))`): whoever asks needs one of them (`Requirement::AnyOf`), and anything
   it does not understand stays refused for everyone. The handler then checks the
   capability of the change sent before it writes. `selection::resolve` takes whether the
   caller may triage.
3. **The items first.** An edit changes what its own selection's condition reads (a tag, a
   value, the changed date), so each edit reads the items it will change, and the values
   they hold, once; what it writes then goes by those IDs, never by the condition again.
   The writer may keep them in a temporary table; readers cannot.
4. **Tags** in `tags.rs`, sharing with `change_item` how a choice is resolved or made. An
   added pair records who added it and when.
5. **Fields** in `fields.rs`, sharing `resolve`, `built_in_value` and `custom_value`. The
   values are compared and grouped as stored, and answered as `of_item` answers one. A
   `restore` checks every entry before it writes any. What `was` may weigh is a constant
   under the route's body limit, which is raised to hold it, both named beside
   `SELECTION_IDS`.
6. **The summary** in `items/selection.rs`: one read over the resolved items; the tags are
   those of one item that as many pairs name as there are items; a field is `same` when
   every item has a value and the least equals the greatest.
7. **Endpoints**: `PATCH /api/items` as it is; `POST /api/items/summary`, `operation_id =
   "summarise_items"`, with the same body limit.
8. **Core and developer client**: `change_items` as it is, `summarise_items`; `hoard-dev
   items-summary BODY`.
9. **Tests**, first: `tests/selection.rs` for the checks through the API, unit tests beside
   the code; `tests/selection_at_scale.rs` gains tags and a custom text field and the figures.
10. **Documents**: server.md and auth.md as built; `cargo xtask openapi`.

## Decisions made here

- Budgets at 100,000 items: 2 s for a tag, 5 s for a field and its undo, 1 s for the summary.
- A field's change whose replaced values are too long to be sent back is answered as one of
  too many items: done, with no undo.

- A `restore` to a field of another type now is refused by its values: one that the new type
  takes is put back (the owner, 2026-12-29; the request carries the field's key alone).

## State

Built, 2026-12-29 (e62e9876, c40c30b7, 03dbee69), with main merged since. finish-slice:

- Step 1 done: the slice's tests run and pass for the orchestrator too, on the merged tree.
  One failure of `api_client` was issue 431, a race older than the track.
- Steps 3 and 4 done. Beyond the plan's words: `serde_json`'s `float_roundtrip`, without
  which an undo of a number is not exact.
- Step 5: the review ran on 03dbee69 and the merge. Fixed: server.md on a type changed since,
  and on a choice renamed since. Dropped: a test of the handler's own capability check (no
  role has `edit_items` without `triage`, so none can reach it), budgets asserted by the
  at-scale test (none of them does), and a body limit for clients that escape every
  character (the core does not).
- Step 2 (CI) is outstanding.

## Next step

Step 2 of finish-slice, then close.
