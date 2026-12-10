# Slice: vm-search

- Track: view-models, milestone M1
- Design areas: [interaction.md](../design/interaction.md#search) (Search; Grids; A
  grid), [core.md](../design/core.md) (Bindings: `grid()` and the `QueryEditor`;
  Platform seams: `kept.json`), [server.md](../design/server.md#search) (Search),
  [search-and-viewing.md](../design/search-and-viewing.md#query-language),
  [android-screens.md](../design/android-screens.md#search) (recent searches)
- Model: medium. The hardest decision left to the implementer is keeping the last good
  result on screen while a new search's first read is out or is refused, inside the
  grid's generations; this plan fixes the shape (a search's first read is made apart
  and installed only when it answers), and the pattern is the grid's own reload.

## Goal

A grid can show a search: its query text run in a scope (the place and everything
beneath it, or the whole library; a smart collection's search combined with its saved
query), with the query's state and the last good result kept on screen while the query
is incomplete or wrong, and each library keeps its last ten submitted searches.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step included.
- [x] Core, against a real `hoard-server` (`tests/grid.rs`):
  - `set_search(Some(GridSearch { text: "red", everywhere: false }))` on a grid of a
    regular collection shows only the matching items in that collection and those
    beneath it, flat (`children_count` 0), newest added first; `everywhere: true` shows
    the matches in the whole library; in a tag and in the Inbox likewise; in All and at
    the two top levels the search is of the whole library whatever `everywhere` says,
    and the state says the place has no scope switch;
  - in a smart collection the search finds only the items that match both its saved
    query and the typed one; a mistake against the library in the typed text (an unknown
    key) is `Wrong` with its span in the typed text, in the grid's units;
  - in the Trash `set_search(Some(..))` is `GridError::SearchNotOffered`;
  - an incomplete query (`"red` unterminated) and a wrong one (`rating:>x`, refused by
    the server as `invalid_query`) leave the last good result's tiles and counts as they
    were, with the query's state `Incomplete` or `Wrong` and its mistakes;
  - a search with no matches is `Empty { kind: NoMatches { scoped } }`, `scoped` true
    when it was limited to the place;
  - `set_order` while searching orders the results, offers no `Collection` or
    `Trashed`, and keeps nothing in `kept.json`; `set_search(None)` shows the place
    again in its kept order;
  - `keep_search()` adds the grid's search, when good, to the library's recent searches:
    newest first, at most ten, the same text once (the newest kept, with its place and
    scope), read by `recent_searches()` on any grid of that library and after a new
    `HoardCore` on the same store; another library's are its own; `forget_searches()`
    empties them.
- [x] Core, unit tests: composing a smart collection's query and mapping each mistake
  back (inside the typed part, inside the saved part, across both); the combined query
  over 4096 bytes; the recent list's rules; an answer to a superseded search dropped.

## Out of scope

- Suggestions: built by `core-query-editing` (`QueryEditor::suggest`); the app asks the
  editor, not the grid.
- Waiting for a pause in typing: the app's (GNOME follows after a short pause, Android
  on submit); each `set_search` runs, and an answer to an older one is dropped.
- Searching the Trash, and a scope for a smart collection on the server (issue #84);
  `in:` naming a smart collection stays the mistake it is.
- The words for each mistake: issue #88, with `gnome-search` and `android-search`.
- Keeping the scroll position of the place under a search: the app keeps the place's
  grid in its back stack and makes another grid for the search, so that leaving the
  search returns to the place as it was.

## Plan

Patterns: the grid's generations, `drop_stale` and `answered` in `hoard_core::grid`;
`QueryEditor::check` and `check_answer` in `hoard_core::query`; `kept.rs` for the file;
`tests/grid.rs` with `tests/support`.

1. **Units.** `HoardCore::grid(place, utc_offset_minutes, units: TextUnits)`: every
   span the grid reports is in those units, as the `QueryEditor`'s are. Update the
   callers and tests of `grid()`.
2. **Records** (`grid/records.rs`):
   - `GridSearch { text: String, everywhere: bool }`.
   - `GridState` gains `searchable: bool` (false in the Trash), `scoped_search: bool`
     (the place offers the switch: the Inbox, a collection, a tag), and `search:
     Option<SearchView>`; `SearchView { text: String, everywhere: bool /* as in force:
     true wherever the place has no switch */, check: QueryCheck /* of the text last set
     */ }`.
   - `EmptyKind` gains `NoMatches { scoped: bool }`.
   - `GridError` gains `SearchNotOffered`.
   - `MistakeKind` gains `TooLong` (the query, with a smart collection's, is over the
     server's 4096 bytes), spanning the whole typed text, `unfinished` false.
   - `RecentSearch { text: String, place: Place, everywhere: bool }`.
3. **`GridModel::set_search(search: Option<GridSearch>) -> Result<(), GridError>`.**
   - `SearchNotOffered` in the Trash.
   - The text is checked at once (`query::check` in the grid's units) and `search` set
     in the state. `Incomplete` or `Wrong`: nothing else changes; what is shown is the
     last good result, whatever it was (the place's items or an earlier search's).
   - `Good`: the search's first read is made apart from the grid's generation, page 0,
     `GET /api/search` with `q`, the scope and `utc_offset`, in the search's order: the
     scope is `inbox`, `collection:<id>` (a regular collection), `tag:<id>`, or `all`
     (everywhere, All, the top levels, and a smart collection, whose `q` is composed as
     below). Each `set_search` counts; an answer to an older one is dropped.
   - It answers: the grid begins a generation whose items are the search's (no
     children; `children_count` 0), installs the answer as the learned first page (its
     count and snapshot), and loads what is shown as any list does. The old tiles go.
   - It is refused as `invalid_query`: the mistakes become the `check` through
     `check_answer`, mapped back into the typed text for a smart collection; nothing
     else changes. Any other failure fails the grid as a first read does (`Failed`, with
     `can_retry`); `reload()` runs the search again.
   - `None`: the search ends; the grid begins a generation of its place in the place's
     kept order.
   - While a search is set, `set_order` offers the field sorts and random only, and keeps
     nothing; the search's order starts as `added:desc` with each `set_search` from
     `None` and lasts until `set_search(None)`. `reload()` reads the search again.
   - What may have changed: a search is touched by what touches All.
4. **A smart collection's search.** The saved query is the `query` of
   `collection(id)`, kept from the place's read (read again with each search's first
   read if not yet known). `q` is `(<saved>) (<typed>)`; a typed text that is empty
   (only whitespace) is no search. If `q` is over 4096 bytes, nothing is sent: the check
   is `Wrong` with one `TooLong` mistake. A mistake wholly inside the typed part is moved
   back by the prefix's length (`(` + saved + `) (`, in bytes, before units); one
   wholly inside the saved part fails the grid with `SavedQueryWrong`; one across both
   (nesting too deep, say) spans the whole typed text. A pure function, unit-tested.
5. **Recent searches.** `kept::Library` gains `#[serde(default)] recent_searches:
   Vec<RecentSearch>` (stored as text, place key as for `orders`, and `everywhere`). On
   `GridModel`: `keep_search()`, which adds the grid's search when its check is `Good`
   (newest first; an entry with the same text removed first; ten at most), and does
   nothing otherwise; `recent_searches() -> Vec<RecentSearch>`; `forget_searches()`.
   Each saves at once; a failed save is `GridError::Failed`.
6. **Docs.** core.md: `set_search`, the search's state and order, the smart
   collection's composed query, the recent searches in `kept.json`, the units of
   `grid()`.

## Decisions made here

From the owner, 2026-12-10, while `vm-library` was planned, already in interaction.md
(Grids; Search): a search's order lasts for that search and is not kept; a search in a
smart collection combines its saved query with the typed one; the Trash offers no search
until it has a key.

## State

Approved by the owner, 2026-12-10. Built: every step of the plan, and `cargo xtask check`
passes. Ready for the orchestrator's review.

Finishing (orchestrator, 2026-12-10): steps 1 and 2: `cargo xtask check` passed on its
third run; the first failed only in `hoard-server` `events.rs`
`a_quiet_stream_carries_a_keep_alive_comment` (filed as #160) and the second only in
`sharing.rs` `a_new_code_withdraws_the_shown_one` (#90), neither touched here; each
acceptance check is ticked from its test in `tests/grid.rs` (21 passed) and the unit
tests of `grid::search` and `kept`. Step 3: every changed file is the plan's, the
`pub(crate)` query functions and `MistakeKind::TooLong` being named fixes. Step 4:
core.md matches, but for `TooLong` in the `QueryEditor`'s list of reasons (added at
close). The implementer's two readings are kept: a blank text in a smart collection
sends the saved query alone, and `keep_search` skips a blank text. Step 5, the review
on Opus, ran once (2026-12-10): seven defects and one of its suggestions (the recent
list's duplicate texts) are sent to the implementer under Next step; filed as an issue:
`keep_search` can keep a search the server then refuses. Its other suggestions are
tests of the defects, written with their fixes.

## Next step

The implementer fixes these review findings, test-first, each with a unit test in
`grid/search/tests.rs` or `grid/data/tests.rs` (or `tests/grid.rs` where only a server
shows it), runs `cargo xtask check` and brings core.md to the code:

1. **`reload()` after a failed search.** When the search in the state is not the one
   whose results are installed (its first read failed, or has not answered), `reload()`
   runs that search's first read again; it never re-reads an older search's generation
   under a newer search's text. Test: search A answers, search B's first read fails,
   `reload()` reads B.
2. **The order of the generation on screen.** Each generation reads its pages in the
   order it was installed with: the sort travels with `SearchRead` (or the
   generation), never from `search_order` while a newer read is out. `set_order` during
   a search changes nothing on screen until the new first read answers, and with a text
   that is not good it changes only the order the next good search starts in. Test:
   `set_order` during a search, then `show` past page 0 before the answer: every page
   of the shown generation is in its own order.
3. **An empty or blank saved query.** A smart collection whose saved query is blank
   sends the typed text alone (scope `all`), with no prefix to map back. Test: in
   `tests/grid.rs`, a smart collection with an empty query and a typed search.
4. **A notice while a search's first read is out.** A notice that touches the place
   while a search's first read is out is not lost when that read is installed: another
   device's or the server's sets `may_have_changed` after the install; this device's
   reloads the installed search once.
5. **`reload()` with a text that is not good.** It reads again the generation on screen
   (the place, or the last good search), as a reload does, and clears
   `may_have_changed`; it starts no search.
6. **Nesting too deep.** A `TooDeep` mistake of a composed query is never the saved
   part's: it spans the whole typed text, as one across both parts does.
7. **Installing a search's results.** The place's info and the fields already read are
   kept (not read again), so the status follows the search's answer at once (`Empty {
   NoMatches }` or `Ready`), and the kind and saved query a search had to read are kept
   with the place's. Test: a search with no matches over a place that has items is
   `NoMatches` as soon as its answer is installed, and a search costs one request when
   the place is already read.
8. **The recent list's texts** are compared and kept trimmed, so `red` and `red ` are
   one entry.
