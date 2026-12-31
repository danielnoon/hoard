# Slice: merge-tags

- Track: server-tags, milestone M3
- Design areas: [server.md](../design/server.md#managing-tags) ("Managing tags", "Events"), [data-model.md](../design/data-model.md#tags) ("Merging"), [auth.md](../design/auth.md) (the table of operations)
- Issues taken: none (#67 closed with the design)
- Model: large; one write that moves pairs, names and children for 100,000 items and keeps the one namespace of names whole

## Goal

`POST /api/tags/merge` merges one tag or several into another, in one write.

## Acceptance checks

Each is shown through the API in `tests/merging_tags.rs` unless it says otherwise.

- [x] Every item that carried a merged tag carries `into`, trashed, processing and hidden
  ones included. A pair the item had with `into` stays as it is. Any other keeps who added
  it and when; where an item carried several of the merged tags, the earliest.
- [x] Each merged tag's name and aliases are aliases of `into`, spelled as they were; its
  children that are not merged themselves are children of `into`; the merged tag is gone.
  `into` keeps its name, its parent and its own aliases.
- [x] Tags beneath one another, and tags beneath `into`, merge in one request. A tag named
  twice is merged once.
- [x] Every item whose pairs changed has its changed date and changed by set, one that
  carried `into` already included; no other item has.
- [x] A smart collection whose query names a merged tag, by name or alias, has no mistake
  and finds what a query for `into` finds. No query's text is changed.
- [x] 200 with the `Tag` merged into, as the caller sees it. No tags named is 200 too,
  and changes nothing.
- [x] Refused with nothing applied: `invalid_request` for `into` among `tags`, `into`
  beneath one of them, more than `SELECTION_IDS`, an unknown field; `not_found` for a tag,
  or an `into`, that is none.
- [x] It needs `manage_tags`. It publishes one `tags_changed` with the device, and
  `items_changed` by `Changed::notices` for the items whose pairs changed; nothing when
  refused or when nothing changed.
- [x] Measured by hand in release mode, medians of five, in 1,000,000 items, and written
  into server.md: a merge of a tag 100,000 items carry into one that none carries, and
  into one that 100,000 carry, half of them the same (budget 5 s each).
- [x] The core's client has the call and `hoard-dev` a command `tags-merge`.

## Out of scope

- An undo: a merge has none ([decision 0146](../decisions/0146-a-merged-tags-names-become-other-names.md)).
- What the core and the apps do with it: `vm-tag-commands`, `gnome-tag-actions`.
- A slideshow whose source is a merged tag: `slideshow-sources`.

## Plan

1. **Types** (`hoard-api`): `TagsMerge { tags: Vec<TagId>, into: TagId }`, unknown fields
   refused.
2. **The write**: `tags::merge(tx, &TagsMerge, actor) -> Result<Option<Changed>, Error>`,
   beside `delete_many`, `None` when no tag is named. In this order:
   - `check_count`; read the tree; `into` or a tag that is none is `NotFound`; `into`
     named, or with a named tag above it, is `Invalid`.
   - Gather the items that carry a merged tag, each once, through `items::selection::Edited`
     (whose `changed` sets the dates and makes the notices), before any pair is written. No
     filter of what the caller sees: the merge is the library's.
   - The pairs: one `INSERT … SELECT` of the merged tags' pairs as `into`'s, ordered by
     `added_at` and then tag ID, `ON CONFLICT DO NOTHING`, so that `into`'s own pair stays
     and otherwise the earliest is kept.
   - The names: `tag_names` of the merged tags get `into`'s ID and `alias = 1`, in one
     statement, so that the namespace's key and the index of one name per tag hold.
   - The children: every tag whose parent is merged gets `into` as its parent, the merged
     ones among them included, so that `ON DELETE RESTRICT` lets them go. Then the merged
     tags are deleted, and what is left of their pairs with them.
   - No query is rewritten: a name it uses is `into`'s alias from then on.
3. **Endpoint** `merge_tags`, `POST /api/tags/merge`, in `api/tags.rs`: the write, then
   `tags::find` of `into` in the same transaction; notices as `delete_tags` sends them.
4. **Core and developer client**: `ApiClient::merge_tags`, in `OPERATIONS` and the coverage
   test; `hoard-dev tags-merge --into ID ID…`.
5. **Tests**, first: `tests/merging_tags.rs`; unit tests beside the code for the pairs
   (kept, earliest, tie) and nested merged tags; a check after each merge of the tests that
   no name, pair or parent refers to a tag that is gone (`PRAGMA foreign_key_check`).
6. **Measure** in `tests/selection_at_scale.rs`, on the library of a million items, as the
   deletion is: run alone, `CARGO_BUILD_JOBS=2`, a time limit, and a short `TMPDIR` on the
   disk (`mktemp -d /var/tmp/hst.XXXX`; a long one is over a socket's path), removed after.
   A median over 5 s that a better statement does not fix is a question to return with.
7. **Documents**: server.md ("Managing tags": the merge built, exact schema, figures; "Events"; "Where code goes"), data-model.md ("Merging": built,
   and the earliest pair), auth.md's table, core.md where it lists what a call or command is;
   `cargo xtask openapi`.

## Decisions made here

- An item that carried several of the merged tags and not `into` keeps the earliest pair
  (owner, 2026-12-31; data-model.md).
- An `into` that is no tag is `not_found`; notices name no tag; budget 5 s (owner,
  2026-12-31, with manage-tags; server.md).

## State

Goal, checks and scope approved by the owner, 2026-12-31 (ahead, while manage-tags was
being built). Built, measured and documented; every acceptance check passes. One
statement departs from step 2: the pairs are written by item, then `added_at`, then tag
ID, which keeps the same pairs and took 2.6 s where by date alone took 4.6 s.

Checked by the orchestrator, 2026-12-31: `merging_tags` (6) and the unit test pass;
`hoard-dev tags-merge` on a scratch server merged two tags, one with a child, and was
refused for `into` itself (400) and a tag that is gone (404); scope and documents match
the plan. Open: the full check on `737bb9aa` (run 53051415967).

Reviewed once (extra large), 2026-12-31: no wrong behaviour; one place in server.md that
disagrees with the code, and missing tests. The findings to fix are under Next step.
Dropped: the tie through the API (the unit test shows it, as planned), and a test of the
developer command (run by hand; the client's call is covered).

For "Not verified": no merge that names 100,000 different tags was run; the orchestrator
did not repeat the measurements of the merges.

## Next step

The review's findings, for the implementer:

1. server.md, "Events", does not know the merge: the `tags_changed` row of the table of
   events (what causes it, and what brings `items_changed`), the list of endpoints that
   publish `tags_changed`, and the paragraph on who publishes `Changed::notices` after it,
   with its "Only these two ..." on `many`. Look for the same in the other design files and
   in the comments of `hoard-api`'s event types (then `cargo xtask openapi`).
2. `tests/merging_tags.rs`: a merge over more than 500 items answers a notice with `many`
   that names none, as `a_deletion_over_more_than_500_items_names_none` does for a deletion.
3. `tests/merging_tags.rs`: the two 403 cases show that nothing was applied and nothing
   announced.
