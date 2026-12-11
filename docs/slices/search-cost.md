# Slice: search-cost

- Track: backlog-server-organising, milestone M2
- Design areas: [server.md](../design/server.md) (Grids, Tags, Collections, Search,
  Migrations)
- Issues taken: #85, #86, #93, #102, and the timing bullets of #74 and #78 (closed with
  `server-organising`, their timing moved here)
- Model: medium. The hardest decision left to the implementer is the migration that
  gives the full-text table a stable key; the fixes after measuring are chosen from the
  options named below.

## Goal

Search, tag suggestions, the Trash's field sorts and the tag and collection lists'
counts are measured at 10k and 100k items and meet their budget at 100k, the full-text
table is keyed on something a `VACUUM` keeps, and the Trash bounds every sort by its
trashed date.

## Acceptance checks

**The Trash's snapshot (#93)**

- [ ] In the Trash, every sort's snapshot is the newest trashed date: an item trashed
      after a field-sorted first range is left out of later ranges sent with that
      `until` and of their total, and is there after a reload (socket test in
      `tests/sorting.rs`). The plan test shows the Trash's count and snapshot in a field
      sort served by the Trash's index (`items::grid` plan tests).

**A stable full-text key (#86)**

- [ ] Migration `0014-item-text-key` (numbered after `names-and-values`' 0013) gives
      `items` an integer column `text_key`, unique and not null, set for every existing
      row and at every insert, and rebuilds `item_text` keyed on it, with its triggers
      reading it in place of `rowid`. A test fills a library, deletes some items, runs
      `VACUUM`, and finds `text:` still matching the right items (`tests/search.rs` or a
      `db` test).

**Measured (#85, #102, #74, #78)**

- [ ] `tests/search_at_scale.rs`, ignored like `grid_at_scale.rs`, fills a library of
      `HOARD_SCALE_ITEMS` items (default 10,000; 5 % sensitive, 2 % trashed, 30 % in the
      Inbox, titles of a few words, a custom text field on half, tags (one per 20
      items, in a tree three deep, each item carrying two) and collections (one per 50
      items, regular and smart)) and prints the median of five of:
      - a search of 200 items: an empty query; `text:` of a common and a rare word;
        `title:` contains; a tag term; an `in:` term; a 20-term query; in `added:desc`
        and in a title sort;
      - a tag suggestion of one and of three letters;
      - the Trash's first range in a field sort, with its count;
      - `GET /api/tags` and `GET /api/collections` ranges of 100 with their counts
        (the API functions they call, not HTTP).
- [ ] The orchestrator has run it once at 10,000 and once at 100,000 items, in release,
      with the owner's go-ahead (see Plan, step 4), and server.md records the numbers
      with the date, machine and SQLite version, and the slope between the two sizes.
- [ ] Every measured operation meets its budget at 100,000 items, or the plan was
      changed with the owner: a range of 200 (search, the Trash) and a list of 100 with
      counts within 100 ms; a tag suggestion within 20 ms. What was changed to meet it is
      named in server.md, with the numbers after.

## Out of scope

- 1M items: the owner, 2026-12-11, doubts a library reaches it; 10k and 100k,
  extrapolated.
- Positional fetching's own cost (issue #19): unchanged.
- Faster ways to a position than OFFSET, or a count kept apart, unless a measured
  operation misses its budget because of one.

## Plan

Work test-first. Run only aimed commands: `cargo test -p hoard-server <name or file>`,
`cargo clippy -p hoard-server`, `cargo fmt --all`; no `cargo xtask check`, no
workspace-wide build, lint or test (CI runs those), one cargo command at a time. No
test waits a fixed time (`docs/design/tooling.md`, "Tests and time"). **Do not run the
measuring test in release mode, nor at 100,000 items: step 4 is the orchestrator's.** A
debug run at a small size (`HOARD_SCALE_ITEMS=500`) to see it works is fine.

1. **The Trash's snapshot** (`src/items/grid.rs`, `src/items/order.rs`): in
   `Place::Trash`, the snapshot is `Snapshot::Trashed` whatever the sort. Update the plan
   tests; the test above.
2. **A stable full-text key** (`migrations/0014-item-text-key.sql`,
   `db::migrations::MIGRATIONS`): add the column (`ALTER TABLE items ADD COLUMN
   text_key INTEGER`, filled from `rowid`, then a unique index; an insert trigger, or
   the insert in `items::create` and the import paths, sets it to the greatest plus
   one); drop and remake `item_text` and its triggers on `text_key`; `search::compile`'s
   `text:` condition joins on it. Follow server.md, "Adding to the schema".
3. **The measuring test**, as the acceptance check describes, following
   `grid_at_scale.rs` (straight SQL fills, `Instant` for timing only, medians of five).
   Commit, write in State that step 4 is next, and **return with a question**: "ready
   to measure".
4. **Measuring (the orchestrator).** With the owner's go-ahead and no other track
   building on the machine: `CARGO_BUILD_JOBS=2 cargo test --release -p hoard-server
   --test search_at_scale -- --ignored --nocapture`, at 10,000 then 100,000 items, one
   run at a time. The numbers go into State and then server.md.
5. **Fixes** (the implementer again, for what misses its budget), each re-measured by
   the orchestrator as in step 4:
   - suggestions: bound the candidates whose counts are read (rank by match first, count
     only the top `limit` per rank), or an index of word starts;
   - list counts: one query per range for the tags' or collections' counts (a recursive
     CTE over the range's subtrees grouped by root), in place of one per tile;
   - a smart collection's count: the same, or cached per request;
   - search: FTS5's `prefix='2 3'` option for `text:` prefixes; an index on a searched
     column that a measured query scans;
   - the Trash: an index for a field sort's range, if step 1's change leaves it over.
   Anything over budget that none of these fixes goes back to the owner.
6. **Design text**: server.md's Grids (the Trash's snapshot; Indexes), Search (the full
   text's key, the measured numbers in a "Measured" section beside "Measured at 1M
   items"), Tags (suggestions, counts), Collections (counts).

## Decisions made here

Owner's choices, 2026-12-11, through the question tool:

- Measured at 10k and 100k items in release, two build jobs, one run at a time, after
  the owner's go-ahead and with nothing else building; numbers in server.md with date.
- Budgets at 100k items: 100 ms for a range of 200 or a list of 100 with counts, 20 ms
  for a tag suggestion; a miss is fixed in this slice.
- The full-text table is keyed on a stable integer column of `items` (#86).
- The Trash bounds every sort by the newest trashed date (#93).

## State

Approved by the owner, 2026-12-11.

Built 2026-12-11: step 1 (the Trash's snapshot, `grid::snapshot_of`, unit plan test and
`tests/sorting.rs` test), step 2 (migration `0014-item-text-key`, the `text:` join, two
tests in `db::migrations`), step 3 (`tests/search_at_scale.rs`, tried in debug at 500
items). server.md's Grids and Full text bullets are brought to the code; its Measured
section, Tags and Collections text wait for the numbers (step 6).

Step 4, measured by the orchestrator, 2026-12-11, owner's desktop (AMD Ryzen 5 5600X,
Bazzite), SQLite 3.54.1, release, `CARGO_BUILD_JOBS=2`, nothing else building; the test
as of 368741a (one title in ten holds an accented word). Medians of five:

```text
10,000 items
running 1 test
filled 10000 items in 202.9642ms
SQLite 3.54.1; AMD Ryzen 5 5600X 6-Core Processor; 10000 items
search, an empty query, added:desc: median 953.807µs
    9300 matches, 200 items returned
search, an empty query, title:asc: median 9.380923ms
    9300 matches, 200 items returned
search, text: of a common word, added:desc: median 6.328095ms
    3100 matches, 200 items returned
search, text: of a common word, title:asc: median 7.091522ms
    3100 matches, 200 items returned
search, text: of a rare word, added:desc: median 223.289µs
    10 matches, 10 items returned
search, text: of a rare word, title:asc: median 291.779µs
    10 matches, 10 items returned
search, text: of a prefix, added:desc: median 5.351919ms
    3302 matches, 200 items returned
search, text: of a prefix, title:asc: median 10.680589ms
    3302 matches, 200 items returned
search, title: contains, added:desc: median 2.972139ms
    2636 matches, 200 items returned
search, title: contains, title:asc: median 7.65164ms
    2636 matches, 200 items returned
search, a tag term, a root, added:desc: median 43.559271ms
    380 matches, 200 items returned
search, a tag term, a root, title:asc: median 54.09422ms
    380 matches, 200 items returned
search, a tag term, a leaf, added:desc: median 9.014485ms
    40 matches, 40 items returned
search, a tag term, a leaf, title:asc: median 9.079665ms
    40 matches, 40 items returned
search, an in: term, added:desc: median 22.363032ms
    100 matches, 100 items returned
search, an in: term, title:asc: median 22.709282ms
    100 matches, 100 items returned
search, a 20-term query, added:desc: median 28.48273ms
    3100 matches, 200 items returned
search, a 20-term query, title:asc: median 54.198389ms
    3100 matches, 200 items returned
tag suggestion of "a": median 4.99994ms
    10 suggestions
tag suggestion of "ani": median 4.804731ms
    10 suggestions
the Trash, first range, title:asc: median 667.607µs
    200 trashed, 200 items returned
the Trash, first range, added:asc: median 432.008µs
    200 trashed, 200 items returned
tags, a range of 100 with counts: median 19.724353ms
    50 top-level tags, 50 returned
collections, a range of 100 with counts: median 11.913674ms
    50 top-level collections, 50 returned
collections, a range of 100 of a parent's children with counts: median 524.478µs
    3 children, 3 returned
.
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.92s

100,000 items
running 1 test
filled 100000 items in 2.657130659s
SQLite 3.54.1; AMD Ryzen 5 5600X 6-Core Processor; 100000 items
search, an empty query, added:desc: median 5.13087ms
    93000 matches, 200 items returned
search, an empty query, title:asc: median 70.904064ms
    93000 matches, 200 items returned
search, text: of a common word, added:desc: median 57.408846ms
    31000 matches, 200 items returned
search, text: of a common word, title:asc: median 70.783665ms
    31000 matches, 200 items returned
search, text: of a rare word, added:desc: median 1.164075ms
    100 matches, 100 items returned
search, text: of a rare word, title:asc: median 1.107666ms
    100 matches, 100 items returned
search, text: of a prefix, added:desc: median 57.618066ms
    33002 matches, 200 items returned
search, text: of a prefix, title:asc: median 67.169819ms
    33002 matches, 200 items returned
search, title: contains, added:desc: median 28.834448ms
    26336 matches, 200 items returned
search, title: contains, title:asc: median 73.173305ms
    26336 matches, 200 items returned
search, a tag term, a root, added:desc: median 539.115382ms
    380 matches, 200 items returned
search, a tag term, a root, title:asc: median 638.775645ms
    380 matches, 200 items returned
search, a tag term, a leaf, added:desc: median 106.797095ms
    40 matches, 40 items returned
search, a tag term, a leaf, title:asc: median 108.509398ms
    40 matches, 40 items returned
search, an in: term, added:desc: median 80.776186ms
    0 matches, 0 items returned
search, an in: term, title:asc: median 82.170601ms
    0 matches, 0 items returned
search, a 20-term query, added:desc: median 262.00483ms
    31000 matches, 200 items returned
search, a 20-term query, title:asc: median 539.69671ms
    31000 matches, 200 items returned
tag suggestion of "a": median 56.4502ms
    10 suggestions
tag suggestion of "ani": median 54.652288ms
    10 suggestions
the Trash, first range, title:asc: median 4.803892ms
    2000 trashed, 200 items returned
the Trash, first range, added:asc: median 3.314167ms
    2000 trashed, 200 items returned
tags, a range of 100 with counts: median 100.714758ms
    500 top-level tags, 100 returned
collections, a range of 100 with counts: median 13.932495ms
    500 top-level collections, 100 returned
collections, a range of 100 of a parent's children with counts: median 159.06µs
    3 children, 3 returned
.
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 17.86s
```

Over budget at 100k: a tag term (root 539/639 ms, leaf 107/109 ms), the 20-term
`title:` query (262/540 ms), a tag suggestion (55 ms), the tags' range of 100 with
counts (101 ms). `in:col1` found 0 items at 100k against 100 at 10k: unexplained.

## Next step

Step 5, for the implementer (owner's choice, 2026-12-11: all four here). Each fix
test-first where behaviour could change (the existing search, tags and collections
tests must pass unchanged), plan tests where a query plan is the point; then commit and
return with "ready to re-measure". Do not run the measuring test in release or at
100,000 items; a debug run at 500 to see it still works is fine.

1. **Why `in:col1` finds 0 items at 100,000** and 100 at 10,000. Find out whether the
   fill in `tests/search_at_scale.rs` or the search is wrong; fix the one that is (a
   search bug gets a test at a small size first).
2. **A tag term and an `in:` term start from their pairs** (`src/search/compile.rs`):
   rewrite the `EXISTS` on `item_tags` / `collection_items` with `tag_id IN (SELECT value
   FROM json_each(?))` so that SQLite can drive from the pairs by their key, e.g.
   `items.id IN (SELECT item_id FROM item_tags WHERE tag_id IN (SELECT value FROM
   json_each(?)))`, keeping every condition 0 or 1, never NULL, so a negation still
   includes items with no tags. A plan test (beside the grid plan tests) shows the pairs
   read by key for a lone tag term. Check `tags::carries_sql` and
   `collections::holds_sql` (a scope) the same way.
3. **A searched text column is folded once per item** however many terms name it: e.g.
   compile text-key terms against a per-row value computed once (a subquery or `WITH`
   that selects `hoard_fold_value(title) AS ...` for the columns the query names), or
   any other shape that calls the fold once per column per item. Behaviour unchanged.
4. **Tag suggestions within 20 ms**: read item counts only for the candidates that can
   still be answered: rank by match first (exact name, start of name or alias, start of
   a later word; name before alias), and count only within the rank that holds the
   `limit`-th candidate, as server.md's ranking needs counts only to break ties there.
   If one rank holds many candidates, count them in one query (grouped), not one each.
5. **The tags' range within 100 ms**: the item counts of a range of tags in one query
   (each tag's subtree, the untrashed ready items the caller sees, distinct per tag),
   in place of one query per tag. Do the same for collections' counts if it shares the
   shape.

