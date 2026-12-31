# Slice: manage-tags

- Track: server-tags, milestone M3
- Design areas: [server.md](../design/server.md#managing-tags) ("Managing tags", "Tags", "Errors", "Events"), [data-model.md](../design/data-model.md#tags), [auth.md](../design/auth.md) (the table of operations)
- Issues taken: none
- Model: medium; `arrange-collections` built the same shapes for collections, and the plan settles the matching, the checks and the notices

## Goal

The API finds tags by text anywhere in the tree, moves several with an undo, deletes
several with a guard for those in use, and says of a tag what a tag manager asks.

## Acceptance checks

Each is shown through the API in `tests/managing_tags.rs` unless it says otherwise.

- [x] `GET /api/tags?text=` answers a `TagRange` of the tags, anywhere in the tree, with a
  name or alias that matches as suggestions match, by folded name and then ID, each with
  its `path`. A tag whose name matches has no `alias`, also when an alias matches better;
  one matched by aliases alone has the best of them. `total`, `offset`, `limit` and
  `until` work as for children: a tag made after the first range is left out of the later
  ones and of the total. Blank text, and text of marks alone, is an empty range. `text` with
  `parent`, and a text over 128 characters after trimming, are `invalid_request`.
- [x] `PATCH /api/tags` with `tags` and `parent` moves them there, or to the root, and
  answers `was`: each tag whose parent changed, with the one it had. A tag beneath another
  named moves with it and is not in `was`; one named twice is moved once; one already
  there is not in `was`.
- [x] `PATCH /api/tags` with `restore` puts each back exactly, and answers `was` in turn.
- [x] Refused with nothing applied. `not_found`: a tag named, a parent, or a parent in a
  `restore`, that is no tag. `invalid_request`: a parent that is one of them or beneath
  one; a `restore` whose whole outcome has a tag beneath itself; a tag twice in a
  `restore`; more than `SELECTION_IDS`; `tags` with no `parent`; `restore` beside another
  member; neither form; an unknown field.
- [x] `POST /api/tags/delete` deletes each named and answers 204. The children of a
  deleted tag go to its nearest ancestor that is not deleted, or the root. An ID that is no
  tag, and one named twice, are passed over. The items keep their changed dates. More than
  `SELECTION_IDS` is `invalid_request`.
- [x] With `if_unused`, when a named tag is carried by any item or holds a tag not named,
  nothing is deleted and the answer is 409 `tags_in_use` with `in_use`: `items` (distinct,
  untrashed, ready and seen by the caller, carrying one itself), `more` (any other item
  carries one: trashed, processing or hidden) and `children` (tags directly beneath them,
  not named). A chain of unused tags all named is deleted.
- [x] A `Tag` answers `own_item_count`, `in_use` and `child_count` wherever one is
  answered, and a tag of a list `child_count`. A client reads an older server's answer
  without them (a unit test in `hoard-api`).
- [x] `name_taken` from `POST /api/tags` and `PATCH /api/tags/{id}` (its name and its
  added aliases) carries `taken_by` (`id`, `name`, `alias` or null, `path`) and `refused`,
  the text the request gave. Other `name_taken` errors carry neither.
- [x] The move and the deletion need `manage_tags`, the text range `view`. Each write that
  changed something publishes one `tags_changed` with the device; one refused or that
  changed nothing publishes nothing. A deletion that took a tag off ready items publishes
  `items_changed` too, `DELETE /api/tags/{id}` included, by `Changed::notices`: hidden items
  apart, processing ones in none, `many` above 500.
- [x] Measured by hand in release mode, medians of five, and written into server.md:
  in 100,000 items, 10,000 top-level tags read whole in ranges of 500 (budget 1 s) and a
  `?text=` range of 100 over 10,000 tags (budget 100 ms), a text that matches most and one
  that matches few; the same in 1,000,000, for the record; in 1,000,000, a deletion of a
  tag 100,000 items carry (budget 5 s).
- [x] The core's client has both new calls and `hoard-dev` a command for each and
  `tags --text`.

## Out of scope

- Merging: `merge-tags`.
- What the core and the apps do with it, `ClientError::Refused` carrying `taken_by` and
  `in_use` included: `vm-tag-lists`, `vm-tag-commands`.
- A parent that is no tag in `POST /api/tags` and `PATCH /api/tags/{id}` stays
  `invalid_request`, as built.

## Plan

1. **Types** (`crates/hoard-api/src/lib.rs`), requests refusing unknown fields:
   - `TagsQuery` gains `text: Option<String>`. `TagSummary` gains `child_count: u64`
     (`serde(default)`, as `Collection::collection_count`), `path: Vec<TagRef>` and `alias:
     Option<String>`, both defaulted and left out when empty: a list of children has
     neither.
   - `Tag` gains `own_item_count: u64`, `in_use: bool`, `child_count: u64`, defaulted.
   - `TagsMove { tags: Option<Vec<TagId>>, parent: Option<Option<TagId>>, restore:
     Option<Vec<TagPlace>> }`, `TagPlace { id: TagId, parent: Option<TagId> }` with
     `parent` required to be present, `TagsMoved { was: Vec<TagPlace> }`: as
     `CollectionsMove`, `CollectionPlace` and `CollectionsMoved`.
   - `TagsDelete { tags: Vec<TagId>, if_unused: bool }`, `if_unused` false when left out.
   - `ErrorCode::TagsInUse`, status 409. `ApiError` gains `taken_by: Option<TakenBy>`,
     `refused: Option<String>` and `in_use: Option<TagsInUse>`, each left out otherwise;
     `TakenBy { id, name, alias: Option<String>, path: Vec<TagRef> }`, `TagsInUse { items:
     u64, more: bool, children: u64 }`.
2. **The text range** in `tags.rs`: take the scan and match of `suggestions` out into one
   function both use, so that they cannot come to differ; the range takes from it whether
   the name matched and otherwise the best alias. Sort by folded name and ID in Rust, cut
   the page, then read path, aliases, counts and `child_count` for the page's tags alone.
   `until` is the greatest ID among the matches when first read. `suggestions` answers
   what it did: its tests stay as they are.
3. **`child_count`** of a range in one grouped query, as `item_counts` is; of a `Tag` in
   `find`, with `own_item_count` and `in_use` (an `EXISTS` over `item_tags`).
4. **The move and the restore**: `tags::arrange(tx, &TagsMove) -> Result<Vec<TagPlace>,
   Error>`, on the pattern of `collections::arrange` with no positions or names: read the
   parents, build the changes, check that no changed tag is beneath itself by the tree as
   the whole request leaves it, write the parents. For a move, first drop each tag that
   has another named above it. No query names a tag's place, so none is followed.
5. **The deletion**: `tags::delete_many(tx, &TagsDelete, actor) -> Result<Option<Changed>,
   Error>` (`None` when it deleted nothing), and `delete` of one goes through the same
   code, still `NotFound` for no tag. Read the items that carry any of them, distinct,
   with their state, into a `Changed` by `Changed::add(id, &state, &state)`, writing no
   item. Move each surviving child to the nearest ancestor not deleted. `tags.parent_id`
   is `ON DELETE RESTRICT`, so take the named tags out from under each other before
   deleting them.
6. **`name_taken`**: `Error::NameTaken` carries the `TakenBy` and the refused text
   (boxed), made in `refuse_taken` and `rename`; `ApiFailure` gains what it needs to carry
   them, as `with_collection`.
7. **Endpoints** in `api/tags.rs`: `move_tags` (its route takes `SELECTION_BODY`, since a
   `was` of 100,000 tags is over the default) and `delete_tags`; `list` takes `text`;
   `remove` publishes the notices.
8. **Core and developer client**: `ApiClient::move_tags` and `delete_tags`, in
   `OPERATIONS` and the coverage test; `hoard-dev tags --text`, `tags-move BODY` and
   `tags-delete [--if-unused] ID…`.
9. **Tests**, first: `tests/managing_tags.rs`, and unit tests beside the code for the
   nearest surviving ancestor, a restore that swaps two tags, and the alias rule of the
   text range.
10. **Measure**: `tests/selection_at_scale.rs` gains two ignored tests, `filled` taking the
    number of items; the 10,000 tags are made by SQL, two on each item. Run each alone,
    with `CARGO_BUILD_JOBS=2`, `TMPDIR` a folder on the disk and a time limit; remove the
    scratch library after. If the top level at 100,000 takes over a second, stop and return
    with the figure.
11. **Documents**: server.md ("Managing tags" with the exact schemas, "not built" gone but
    for the merge; "Tags"; "Errors"; "Events"; the figures; "Where code goes"), auth.md's
    table; `cargo xtask openapi`.

## Decisions made here

- A parent that is no tag is `not_found` in a move of several, as for collections, and so
  is a merge's `into` (owner, 2026-12-31; server.md).
- A notice of items names no tag, and `DELETE /api/tags/{id}` sends it too (owner,
  2026-12-31; server.md).
- Budgets: the lists at 100,000 items, a merge and a deletion of 100,000 within 5 s at
  1,000,000 (owner, 2026-12-31; server.md).
- `name_taken` says which text was refused in `refused`, in place of the design's `field`,
  whose values "`name` or the alias" could not tell an alias called "name" from the name;
  `tags_in_use` holds its three figures in `in_use` (server.md, with the plan).

## State

Approved by the owner, 2026-12-31. Built (`aac92a89`, `a5222134`). The orchestrator ran the
tests of `managing_tags`, `tags` and `tags::`, read the diff against the plan and repeated
the measurements; every check holds and every changed file is the plan's. Reviewed once,
on the large model: no wrong behaviour; what it found is under Next step, all of it to be
fixed now. The owner kept `in_use` for everyone who may view, 2026-12-31. The fixes are not
reviewed again (for "Not verified").

## Next step

The review's findings, for the implementer:

1. auth.md, the accepted channels of a hidden item: add `GET /api/tags/{id}`'s `in_use`,
   which counts trashed, processing and hidden items for whoever may view (owner's choice,
   2026-12-31), and `more` of `tags_in_use`, an admin's.
2. server.md, "The limit on IDs": `PATCH /api/tags` takes `SELECTION_BODY` too.
3. server.md, "Events", "Publishing a change": `PATCH /api/tags` and `POST /api/tags/delete`
   publish `tags_changed`, and both deletions of tags `items_changed`, `many` included; the
   sentence that says who alone sends `many`, there and in the table, follows.
4. `hoard-api`: the comment "A date is an integer…" goes back to
   `a_field_values_schema_is_any_of_its_branches`, which it was split from.
5. core.md, the developer client's commands with a JSON body: add `tags-move`.
6. Tests in `managing_tags.rs`: the text range's `item_count`, as a caller who does and one
   who does not see sensitive items; an item on `held`, so that `items` is shown to count
   only what a named tag carries itself; a restore that moves something publishes one
   `tags_changed`; `DELETE /api/tags/{id}` with a sensitive and a processing item sends the
   notices apart and names no processing one.
