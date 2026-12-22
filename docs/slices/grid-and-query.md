# Slice: grid-and-query

- Track: backlog-core
- Design areas: [core.md](../design/core.md) (grid, viewer, `kept.json`), [search-and-viewing.md](../design/search-and-viewing.md) ("At the cursor")
- Issues taken: #29, #145, #146, #147, #161, #168
- Model: medium. The hardest decision is where the grid's lock ends and the save of `kept.json` begins, and the plan says where.

## Goal

A grid recovers from a kept order its place refuses, `kept.json` holds no order of a
place found gone and no search the library refused, changing the order costs only the
lists' reads, the viewer's thumbnail follows its item, and the query cursor answers well
inside an operator or an escape.

## Acceptance checks

- [ ] #145: a grid of a place whose kept order sorts on a deleted custom field, and one of a collection that became smart with `collection` kept, come to show their items in the default order and are never `Failed`; a new core on the same store no longer starts in the old order. With the server down the kept order stays. An order just set and refused is `Failed { Refused }`.
- [ ] #146: after a grid finds its collection `Gone`, `kept.json` has no order for it and still has a recent search made in it.
- [ ] #147: `set_order` on a ready grid of a collection sends no `GET /api/collections/<id>` and no `GET /api/fields`; on a grid that has failed or `may_have_changed` it sends both.
- [ ] #161: a search kept at once and then refused as `invalid_query` is not in `recent_searches()`; one whose read got no answer is.
- [ ] #168: `records::read` builds the thumbnail from the first page's default version, and a viewer opened by item id has a thumbnail once `Ready`.
- [ ] #29: `expected_at` answers as search-and-viewing.md says at `rating:>|=4`, `rating:<|=`, `"a\|"b`, `"a\|"b"` and `"a\\|`; the property tests pass.
- [ ] `docs/design/core.md` and `docs/design/search-and-viewing.md` match the code.

## Out of scope

- Telling the user that an order fell back: the owner chose silence.
- Suggesting values at a cursor: #101.
- Child tiles' counts (#192) and a failed refresh read (#191).
- Any app change. No public type of the core changes.

## Plan

All in `crates/hoard-core/src` unless named. Write each test first and see it fail.

1. **`crates/hoard-query/src/cursor.rs`** (`expected_at`), after the character boundary:
   - Lex the full text once and use it for `token` too.
   - If the cursor is strictly inside a `String` token and between a backslash and the
     `"` or `\` that it escapes, move the cursor back before the backslash. Walk the
     token's escapes from its start as `lexer::string_content` does: a backslash is an
     escape only before `"` or `\`, and the second of a pair starts none. A backslash at
     the end of the text escapes nothing and moves nothing.
   - If it is strictly inside an `Operator` token: `set` is `[Operator, Value { key }]`,
     `editing` runs from the operator's start to the cursor, `typed` is that text, and
     `token` runs from the operator's start to the end of the value after it (a `Value`
     or `String` token that starts where the operator ends), else to the operator's end.
   - Correct the doc comments of `expected_at` and `Expected`. Unit tests beside
     `in_a_value`. In `tests/properties.rs`, `check_cursor` asserts that `editing.end` is
     the moved-back cursor: allow one byte less where the cursor is inside an escape,
     and nowhere else.
2. **`kept.rs`**:
   - `forget_order(&self, library: &str, place: Place, only: Option<&str>) -> io::Result<()>`:
     removes the order of `place`; with `only`, just when the kept text is that text.
   - `drop_search(&self, library: &str, search: &RecentSearch) -> io::Result<()>`: removes
     the entry with the same text (trimmed as `keep_search` trims), place and
     `everywhere`.
   - Neither writes the file when nothing changes (`change` does that already). Unit
     tests beside the existing ones.
3. **`grid/data.rs`, `grid/mod.rs`: orders (#145, #146).**
   - `Data` gains `just_set: bool`: the order asked for was set by the app and no read
     has answered in it. `set_order` sets it, the items' first good answer in the place
     clears it. An order from `kept.json` starts with it false.
   - `Data::answered` and the `Info` arm of `Inner::run` report what to forget: nothing;
     the order that was refused (its `Sort` text); or whatever order the place has.
     Return it from the `mutate` closure and save **after** `mutate` returns, never under
     the grid's lock. Ignore the save's error, as forgetting a library does.
   - Refused: the items' first read of a generation (`!learned`), no search shown
     (`reading` is `None`), `requested` is some, not `just_set`, and the error is
     `ClientError::Refused { status: 400, code: ErrorCode::InvalidRequest, .. }`. Then
     `requested = None`, `state.order = None`, `begin_generation(false)`, and no
     `failure`. It cannot loop: the next read asks for no order.
   - Gone: the place is a `Collection` or a `Tag`, no search shown, and the error is
     `Refused { status: 404, code: ErrorCode::NotFound, .. }`, from the info or a list.
     The grid still fails as it does now.
4. **`grid/mod.rs` `set_order` (#147).** Use `begin_generation_keeping_place(false)` (make
   it `pub(super)`) when `failure` is `None`, `reload_pending` is false and
   `state.may_have_changed` is false; else `begin_generation(false)` as now. The three
   conditions are there because a new generation clears each of them, and only a full read
   earns that.
5. **`grid/search.rs`, `grid/mod.rs`: recents (#161).**
   - `run_search` keeps the job's text, place and `everywhere` as a `RecentSearch`.
     `Data::search_answered` returns whether the library refused the text: true only
     for `SearchOutcome::Check` of the search still set. Then `drop_search`, after
     `mutate`, its error ignored.
   - `keep_search` saves after it lets go of the grid's lock, so a refusal can come in
     between. After saving, look again: if the search set is still that one and its
     check is no longer `Good`, `drop_search` it.
6. **`viewer/records.rs`, `viewer/mod.rs` (#168).** `Read` gains `thumbnail:
   Option<Thumbnails>`, built from `version` in `read` as `GridItem::from_api` builds a
   tile's. The `ViewerItem` made at a read takes it in place of the old one's.
7. **Tests** in `tests/grid.rs` and `tests/viewer.rs`, on the patterns there: `core_in`
   for a second core on the same store, `sent` for the requests, `until` and `ready` to
   wait, `Harness::pause` for a server that is down. No fixed waits.

Run only `cargo test -p hoard-query`, and for hoard-core the unit tests and test files
touched, with `-j 2`. Formatter and clippy on those two crates. Never the whole
workspace.

## Decisions made here

- 2026-12-19, #145: fall back silently (core.md, "A kept order the place refuses").
- 2026-12-19, #146: drop the place's order only (core.md, same).
- 2026-12-19, #161: still kept at once, dropped on refusal (core.md, "Recent searches").
- 2026-12-19, #29: fixed in `hoard-query` (search-and-viewing.md, "At the cursor").

## State

Approved by the owner, 2026-12-22. Built: 57888f1b, e98594aa, 5b187001. finish-slice:

- Step 1: the orchestrator ran hoard-query (54 + 11), `--test grid` (37), `--test viewer`
  (35) and the `kept` unit tests (15), all passing; every named check has its test. Open:
  a unit test that `records::read` takes the thumbnail from a default version that is
  not the page's first.
- Step 2: CI runs on 5b187001 (run 51189001556), not read yet.
- Step 3: scope matches the plan, with two accepted departures: `refreshing` is kept over
  the fallback, and `Thumbnails::of` is shared by tile and viewer.
- Step 5: reviewed on Opus: 4 defects, 6 missing tests, 1 hardening. All to be fixed as
  under Next step.

## Next step

The implementer makes these review fixes, test first, then reports:

1. **`set_order` after a failed or stale place read** (review 1). `Step::Done` means
   answered, not read. `Data` gains `place_stale: bool`: what is held of the place or the
   fields is not known to be as the library has it. Set by a failed read of the info or
   the fields, and by `begin_generation_keeping_place` when `may_have_changed` or
   `reload_pending` was set as it began. A full `begin_generation` clears it, a keeping
   one carries it over. Move the body of `set_order`'s `mutate` into a method of `Data`;
   it reads the lists alone only when `place_stale` is false too. Unit tests on `Data`:
   each condition alone (failure, `reload_pending`, `may_have_changed`, a failed info, a
   failed fields read, `may_have_changed` then a search installed and left) gives a full
   read; none gives a light one. Integration: fields fail once, then `set_order` offers
   the custom field.
2. **A refused search leaves the recents whatever the user did since** (review 2).
   `search_answered` goes back to returning nothing. `run_search` drops the search on any
   `SearchOutcome::Check`, before the `stopped` check and before `mutate`, so the list is
   right when the state is announced; and once more after `mutate`, for a `keep_search`
   that came in between. Say both reasons in a comment. Tests: kept, then the search left
   while its read is held, then refused: gone from the list. A text too long to send,
   kept, is gone too.
3. **The fallback keeps a search's failure** (review 3). In `drop_refused_order`, when
   `failure_is_search`, `failure` and that flag survive `begin_generation`. Test the
   sequence: the place's first items read held, a search that fails, then the 400: still
   `Failed` with `SearchAnswer::Failed`; after `set_search(None)` the place is shown in
   its default order.
4. **A suggestion inside an escape of an open quote** (review 4). In
   `crates/hoard-core/src/query/mod.rs`, `replaced` for an unterminated string runs to
   the real cursor: the later of `editing.end` and the cursor's byte. Correct its
   comment. Test with `"a\|"b`.
5. **Missing tests**: a tag found gone forgets its order; an order another grid kept
   while the refused read was out stays; `keep_search`'s second look, made a small
   method of `Data` and unit tested; `records::read` takes the thumbnail from a default
   version that is not the page's first.

Bring core.md to match where it says less than this.
