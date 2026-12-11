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

## Next step

Step 4, the orchestrator's: measure at 10,000 then 100,000 items in release, as the plan
says. The test prints SQLite's version and the CPU; the 20-term query is 20 `title:`
terms joined by `or`, and every search is measured in `added:desc` and `title:asc`.
