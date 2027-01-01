# Slice: vm-collections

- Track: core-collections, milestone M3
- Design areas: [core.md](../design/core.md#collections) ("An order changed by hand", "A collection's commands"), [server.md](../design/server.md#arranging-and-filing-many) ("Several collections at once")
- Issues taken: none
- Model: medium; the calls follow `make_collection` and filing, and the children's tiles move by the rules `vm-item-order` built

## Goal

The core renames, moves, reorders and deletes collections, a move undone exactly, and a
place's child collections are put in another order by hand in its grid, shown at once.

## Acceptance checks

Against a real `hoard-server`, in a new `tests/collections.rs`, unless it says otherwise.

- [ ] `collection` answers a collection's name, kind, path from the top level and how many
  collections are inside it at every depth; `Gone` for one that is no more.
- [ ] `rename_collection` renames a regular and a smart one. `InvalidName` for an empty name,
  one with `/` or a control character, with nothing sent, and for one too long; `NameTaken`
  with the name given; `Gone`.
- [ ] `move_collections` moves several from different parents into one, to the top level, at the
  end and before a sibling. `undo_move` puts each back under its parent and in its place
  exactly, after a renumbering too. Of a `Moved` that changed nothing it sends nothing.
- [ ] A move answers `NameTaken` with the name of the collection it was refused for, `Refused`
  into itself, into one inside it and into a smart one, and `Gone` when a collection or the one
  it was to go into is no more. Nothing is moved.
- [ ] `delete_collections` deletes each with what is inside it, passes over one that is no
  more, and leaves the items.
- [ ] `place_children` moves children before the one at `before`, or to the end, also when
  `before` is one of them, and brings in collections that are elsewhere. `step_children` moves
  the one at `position` by each `Step`. While the request is held at the gate `tiles` already
  shows the new order of those that are children; after the answer the order is the library's,
  and so is a second grid's of the place.
- [ ] Pages of children asked for before a reorder never overwrite the new order, and steps given
  while one is out show no older order.
- [ ] A refusal reloads the grid; with no answer the tiles go back and `may_have_changed` is
  true.
- [ ] `Refused`, with nothing sent and no tile moved: a place that holds no collections, a search,
  and a position that is an item, a tag or not loaded.
- [ ] Commands are sent in the order given, with the other commands on the library: a filing
  into a collection followed by its deletion files, then deletes.

## Out of scope

- Selecting several folder tiles, and stepping them together: `vm-select-collections`.
- Telling a refused name from a refused parent when a collection is made (#413): the
  library's answer. A rename has no parent, so it does not meet the question.
- Menus, dialogs, drags and toasts: the `gnome-collections-*` slices.
- New developer commands: `collection`, `collection-change`, `collections-move` and
  `collections-delete` already send every request here.

## Plan

1. **`ClientError::Refused` gains `collection: Option<CollectionId>`** (`api/mod.rs`,
   `refusal`), from `ApiError.collection`. Every place that builds or matches it whole follows.
2. **`shell/collections.rs`** (new): `CollectionInfo`, `Moved` (library, client and the `was`
   answered, as `Filed` holds them), `CollectionError`, and the calls of core.md on `ShellModel`
   in `shell/mod.rs`. Each is sent through `ItemStates::take_over`, taken at the first poll and
   sent though its future is dropped. `NoAnswer`, `Refused` and `Failed` carry a `detail`, as
   `FilingError`'s do. A 500 and a transport failure are `NoAnswer`, as `FilingError` has them.
   - The name is checked by `checked_name`; a 400 to a rename is then a name too long.
   - `NameTaken { named: Option<String> }`: the name given, for a rename; for a move, the name
     of `ApiError.collection`, read with `collection` after the refusal, `None` when that read
     fails.
   - `move_collections` sends no `keep`: the order is the one given. `undo_move` is `restore`
     of `was`, by the library and client that made the move, and answers `Ok` with nothing sent
     when `was` is empty.
3. **`grid/placing.rs`**: `Before` holds the pages of both lists, and while `waits` no page of
   children is asked for either and an answer to one asked for before is dropped; the rest of
   `Placing` is as it is. The one reload after the last answer reads both lists.
   `reorder_taken` takes the `ListKind`.
4. **`GridModel::place_children` and `step_children`** (`grid/mod.rs`), as core.md has them, on
   `Inner::reorder`'s pattern and its drop guard. They need `Place::Collections` or a regular
   collection, with no search; the items' order does not matter. The request is `PATCH
   /api/collections` with the place as `parent`, `keep`, and `before` or `to`. Of the
   collections named, those loaded among the children are shown moved; those from elsewhere come
   with the reload. A step is of one child, so where it goes is always known.
5. **Tests first**: the pure ones in `grid/placing/tests.rs` for the children's list beside the
   items', then the server's.
6. **Documents**: core.md, "Collections": its "Not built" sentence, the signatures as built, and
   "An order changed by hand" for children. The roadmap's line says the developer client has the
   commands already.

## Decisions made here

- `NameTaken`'s name is optional: `None` when the collection's name cannot be read after the
  refusal (owner, 2026-12-31, with the plan; core.md when built).
- A collection's commands wait their turn with the library's other commands (owner,
  2026-12-31, with the plan; core.md when built).

## State

Built, 2027-01-01: steps 1 to 6 of the plan, but for the roadmap's line, which is the
orchestrator's. `cargo test -p hoard-core` and `-p hoard-dev` pass, clippy clean with
`-D warnings` for both. Beyond the plan: `pairing.rs` allows `result_large_err`, which the
new field of `ClientError::Refused` made clippy raise.

Checked by the orchestrator, 2027-01-01, on bebb73d2: `tests/collections.rs` 13 passed, the
core's unit tests 475, filing 10, item order 18; the diff read against the plan. Pushed; CI is
out. Reviewed once, on the same commit: three low defects and missing tests, under Next step.

Replanned, 2027-01-01: step 2 said that a 400 to a rename is a name too long. A name of
invisible characters alone passes `checked_name` and is refused as empty, so only a name over
`MAX_NAME_CHARS` as sent is `TooLong`, as `make_collection` has it; another 400 is `Refused`.

## Next step

The implementer fixes these, each behaviour with a test that fails before it, and reports:

1. **Putting back touches only what moved** (`grid/placing.rs`). `Before` keeps each list only
   once that list was shown moved, and `put_back` writes back only those.
   `forget_in_before` gives up the items alone, never the children. What changed meanwhile is
   not hidden by the tiles kept: `recount_children` marks the kept children to be read again
   too, and kept items put back at a viewer's closing are read again as they are shown, since
   a page may have been refreshed in place under it.
2. **`rename_collection`**: as replanned above.
3. **server.md**, last bullet of "Several collections at once": stepping one among its
   siblings is `PATCH /api/collections` with `keep` and `to`; the other route only renames and
   places before a sibling.
4. **Tests missing:** a recount while a reorder is out and then lost; a child step lost under a
   viewer, with an item refreshed and with one departed; a child reorder and an item reorder
   out at once; a rename to U+200B; `NameTaken` with `None` when the name cannot be read;
   `undo_move` after another library became active; a command whose future is dropped after its
   first poll is still sent; `Refused` for a search at the top level and in a tag's own grid.
5. `pages_of_children_asked_for_before_a_reorder_do_not_overwrite_it` waits for a request that
   does not prove the grid took the old answers: make it wait for what it checks, or say in it
   that the unit test holds the rule. The comment in `a_refusal_reloads_the_grid` says moved
   where the test deletes.
