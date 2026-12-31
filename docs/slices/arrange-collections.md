# Slice: arrange-collections

- Track: server-collections, milestone M3
- Design areas: [server.md](../design/server.md#arranging-and-filing-many) ("Several collections at once", "Collections", "Errors", "Events"), [auth.md](../design/auth.md) (the table of operations)
- Issues taken: none
- Model: medium; `file-items` built the order's answer and the steps, and the plan settles the checks of names and parents

## Goal

`PATCH /api/collections` moves several collections in one write and puts them back with
`restore`, `POST /api/collections/delete` deletes several, and a `Collection` says how many
collections are beneath it.

## Acceptance checks

Each is shown through the API in `tests/arranging.rs` unless it says otherwise.

- [ ] A move puts the collections named inside `parent`, or at the top level with null, in
  the order given, before `before` or at the end, and answers 200 with `was`: each
  collection whose parent or position the write changed, those renumbered to make room
  included, with the parent and position it had. A move that changes nothing answers an
  empty `was` and announces nothing.
- [ ] With `keep` they take the order they have: those of one parent in their order there,
  the parents in the order the request first names one of theirs. A `before` among them
  means the first sibling after it that is not. `to` does for collections already in
  `parent` what it does for a collection's items; for any that is not, and without `keep`
  or with a `before`, it is `invalid_request`.
- [ ] `restore` with a `was` puts every collection back under its parent and at its
  position, exactly, after a move, after a move with a renumbering and after a step, and
  answers `was` in turn.
- [ ] `not_found`, with nothing applied: a collection named, a `parent`, or a parent in a
  `restore` that is no collection. `invalid_request`, with nothing applied: a smart parent;
  a parent that is one of them or beneath one, by the tree as the whole request would leave
  it; a `before` that is not a sibling after the move; a collection named twice in a
  `restore`; more than `SELECTION_IDS`; a position beyond `POSITIONS`; no `parent` in a
  move; `restore` beside another member; an unknown field.
- [ ] A name another collection has in the parent both end up in is `name_taken`, with
  `collection`, the ID of one the request moved there, and nothing applied: against one
  that stays, and between two that are moved. Two that swap parents and share a name are
  moved, so what counts is how the request leaves them.
- [ ] Smart collections' queries follow a move and a `restore`, as they follow the move of
  one.
- [ ] `POST /api/collections/delete` deletes each named with everything beneath it and
  answers 204; an ID that is none, one beneath another named, and one named twice are
  passed over; items stay with their changed dates.
- [ ] Both need `arrange_collections`. Each publishes one `collections_changed` with the
  device, and nothing when refused or when nothing changed.
- [ ] A `Collection` answers `collection_count`, the collections beneath it at every depth,
  0 for a smart one, wherever a `Collection` is answered.
- [ ] The core's client has both calls and `hoard-dev` a command for each.

## Out of scope

- What the core and the apps do with it: `vm-collections`.
- Whether a refused name and a refused parent of `POST /api/collections` are told apart: #413.
- Renaming or stepping one collection, built as `PATCH /api/collections/{id}`.

## Plan

1. **Types** (`crates/hoard-api/src/lib.rs`), requests refusing unknown fields:
   - `CollectionsMove { collections: Option<Vec<CollectionId>>, parent:
     Option<Option<CollectionId>>, before: Option<CollectionId>, keep: bool, to:
     Option<MoveTo>, restore: Option<Vec<CollectionPlace>> }`; the server checks that it is
     one of the two forms, as `Asked::of` does for a `SelectionChange`.
   - `CollectionPlace { id: CollectionId, parent: Option<CollectionId>, position: i64 }`,
     `parent` required to be present; `CollectionsMoved { was: Vec<CollectionPlace> }`;
     `CollectionsDelete { collections: Vec<CollectionId> }`.
   - `Collection` gains `collection_count: u64`. `ApiError` gains `collection:
     Option<CollectionId>`, for `name_taken` from a move, left out otherwise.
2. **The move and the restore** in `collections.rs`: `move_many` and `restore`, sharing one
   check of the outcome and one write. The check reads the tree's parents and the names
   where they matter, applies the request to them, and refuses a cycle and a doubled name.
   The write takes the names of the collections whose parent changes out of the way first
   (their `folded` made unlike any name, `/` being in none), then sets parents, positions
   and names, so that the index of one name per parent never meets a state between.
   Positions are `place`'s, once the collections moved are under their new parent, at its
   end; `was` holds the place each had before any write, and of the siblings what `place`
   answers. A collection whose place is as it was is left out. The steps are those of
   `file-items` (`destination`, `neighbour`), without the filter of what a grid shows, since
   every collection is seen: here the siblings are read whole, in order, and the target
   found among them. The queries follow with `names::named` and `names::follow` around the write, as in
   `collections::change`.
3. **The deletion**: `delete_many`, the walk of `delete` for each still there.
4. **`collection_count`** in `find`, by the recursive query of `subtree`.
5. **Endpoints** in `api/collections.rs`: `move_collections` (its route takes
   `SELECTION_BODY`) and `delete_collections`. A write that changed nothing publishes
   nothing.
6. **Core and developer client**: `ApiClient::move_collections` and
   `delete_collections`, in `OPERATIONS` and the coverage test; `ClientError::Refused`
   as it is; `hoard-dev collections-move BODY` and `collections-delete ID…`.
7. **Tests**, first: `tests/arranging.rs`, and unit tests beside the code for the cycle,
   the swap and a renumbering put back.
8. **Documents**: server.md's "Several collections at once" as built with the exact schemas
   and "not built" gone from the section, "Collections", "Errors" (`collection`), "Events";
   auth.md's table; `cargo xtask openapi`.

## Decisions made here

- A parent that is no collection is `not_found`, not `invalid_request`, so that an app can
  say the collection is gone (server.md).
- Collections of several parents moved with `keep` stay together by parent, the parents in
  the order the request first names one of theirs (server.md, with the plan).

## State

Approved by the owner, 2026-12-30. Built (c971552c, f2e69a12, 38197981). finish-slice:
acceptance checks shown (`tests/arranging.rs`, 14 passed, run by the orchestrator), scope and
documents compared, the review has run (once, large model) and found nothing that breaks.
Not verified: the review fixes below are not reviewed again; the two `hoard-dev` commands
were not run against a server.

## Next step

The implementer makes these and nothing else:

1. `tests/arranging.rs`: `both_need_to_arrange_and_are_told_once_when_something_changed`
   asserts the answer of each request that is refused or changes nothing; a `restore` that
   changes something is announced once and one that changes nothing is not; a smart query
   `in:one/same` follows when two collections of one name trade parents; `collection_count`
   counts a smart collection beneath a regular one.
2. server.md, "A restore": exact unless a position was first put near the bound
   (`POSITIONS`), and a `was` of more than `SELECTION_IDS` collections, those renumbered
   counted, is refused as any list of more is.
3. core.md: `collections-move` in the list of `hoard-dev` commands that take JSON, and beside
   `CollectionError` that the library answers the ID for `NameTaken` in `ApiError.collection`,
   which `ClientError::Refused` does not carry until `vm-collections` adds it.
4. Run `hoard-dev collections-move` and `collections-delete` against a scratch server
   started for it, and stop it.
