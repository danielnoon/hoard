# Slice: android-search

- Track: android-search, milestone M2
- Design areas: [android-screens.md, "Search"](../design/android-screens.md#search),
  [interaction.md, "Search"](../design/interaction.md#search) and "A grid",
  [strings.md](../design/strings.md)
- Issues taken: #88 (strings for a query's mistakes)
- Model: medium. The hardest decision left to the implementer is how the results page
  enters the places' `NavDisplay` with no page move while leaving with the usual one.
  It follows the frame's existing patterns, and the core already does all the search
  logic.

## Goal

On Android a search can be typed, in the whole library or in the place it was opened
in, with suggestions, recent searches and mistakes underlined with their reason in
words, and submitted to a results screen that behaves like any grid.

## Acceptance checks

- [ ] Tapping the search bar at a top level opens `ExpandedFullScreenSearchBar` under
      600 dp wide or under 480 dp high, otherwise `ExpandedDockedSearchBar` (a panel
      under the bar, as wide as the bar). The field has focus and the keyboard is up.
      Back, Escape and the field's `arrow_back` close it. Seen on the emulator at a
      phone size and at a wide size.
- [ ] Inside a collection or tag, the place bar's `search` button puts the search bar in
      the place bar's place, expanded in the same way. Closing search brings the place
      bar back.
- [ ] In the Inbox, a collection or a tag (`GridState.scopedSearch`), two `FilterChip`s
      show under the field: "In <place>" (chosen at first) and "Everywhere". The
      placeholder is "Search in <place>" while "In <place>" is chosen, else "Search". In
      All and at the top level of Collections and Tags there are no chips.
- [ ] With text typed, up to eight suggestions from `QueryEditor.suggest` complete the
      word at the cursor: a tag with `sell`, its typed part in bold, a dimmed "in <parent>"
      or "also called <alias>", and its item count at the end; a field with no icon. A
      tap replaces the span the suggestion names and adds a space, with the cursor after
      it. Unit tests cover applying a suggestion.
- [ ] With nothing typed: "Recent" with a text button "Clear", then the library's recent
      searches (at most ten, newest first) with `history`. A tap runs one in the place
      and scope it was made in. "Clear" empties the list. With none, the area is empty.
- [ ] A syntax mistake that is `Wrong` is underlined in the error colour as it is typed,
      through the field's `outputTransformation`, and the first wrong mistake's reason
      replaces the suggestions: `warning` and the sentence, in the error colour. An
      `Incomplete` query is not marked. Search does nothing on either.
- [ ] On Search with a good syntax check, typing stays open until the library answers.
      A good answer (ready, empty or failed) closes typing into the results screen and
      keeps the search in the recent list (`keepSearch` only then). A mistake the library
      found is underlined with its reason, like a syntax mistake, until the text changes.
- [ ] The results screen: the collapsed search bar holding the query, with `arrow_back`
      ("Back") and `close` ("Clear search"), which both return to where the search
      started; the scope chips when the search's place has them; at the end of that row
      an `AssistChip` with `sort` and the order (below), which opens view options; then
      "<n> results" ("1 result"); then the flat grid with tile size, the scroll handle,
      pull to reload, New items and the grid's states.
- [ ] The order chip says "Newest first" or "Oldest first" for Date added, and the field's
      name for any other order ("Title", "Rating", "Random"). Unit tests cover the label.
- [ ] Tapping the query on the results screen opens typing with the query in the field;
      back from there returns to the results as they were. Submitting a new query
      replaces the results. Changing the scope chip on the results screen reloads them.
- [ ] Submitting moves no page: the expanded search collapses with the results already
      under it. Back from the results (gesture, arrow, `close`, Escape) uses the frame's
      page move and back gesture and returns to the place as it was: same grid, same
      scroll position.
- [ ] On a phone (under 600 dp) the navigation bar is hidden while the results screen is
      shown; the rail stays in a wide window.
- [ ] No matches: `search`, "No results", "Nothing in <place> matches this search" and a
      tonal "Search everywhere" button that widens the search; for a search of the whole
      library, "Nothing in the library matches this search" and no button.
- [ ] Turning the device keeps the typing view (open, text, cursor, scope) and the results
      screen (query, scope, order). After process death the results screen comes back
      with its query and scope. Unit tests cover the encoding of a search on the stacks.
- [ ] #88: the strings catalog has one sentence for every `MistakeKind`, with the words of
      the marked text in it where the sentence names them, generated into Android's
      `strings.xml`. Unit tests cover choosing the sentence and its words for each kind,
      including the field reasons, whose span runs from the key to the value's end.
- [ ] Every new test waits for a state or event; none sleeps or polls a fixed time. The app's unit tests and lint for the slice's code pass in CI.

## Out of scope

- Opening a result in the viewer: `android-viewer`.
- Saving a search as a smart collection: M3.
- Searching the Trash: the Trash is not a place on Android in M2.
- The GNOME app's use of the mistake sentences: `gnome-search` adds its notes to the same
  keys.
- #161 (the core keeping a search the library then refuses): Android avoids it by keeping
  a search only once the library has answered it good; the core's fix stays with #161.
- A new `GridModel` for a search first starts reading its place before the search
  replaces it. If that read costs anything visible, it is filed as an issue, not fixed
  here.

## Plan

The core already has everything: `GridModel.setSearch`, `keepSearch`, `recentSearches`,
`forgetSearches`, `GridState.searchable`, `scopedSearch`, `search: SearchView?`,
`EmptyKind.NoMatches { scoped }`, and `HoardCore.queryEditor(TextUnits.UTF16)` with
`check(text)` and `suggest(text, cursor, limit)`. No Rust changes are expected; if one is
needed, return with the question.

1. **Strings** (`strings/catalog.toml`, then the generator per `docs/design/strings.md`).
   Notes say "Android search, …". Starting copy, sentence case, no full stop:
   - `search_in` {place}: "Search in {place}"; `search_scope_in` {place}: "In {place}";
     `search_everywhere_chip`: "Everywhere"; `search_recent`: "Recent";
     `search_recent_clear`: "Clear"; `search_clear`: "Clear" (the field's `close`);
     `search_clear_search`: "Clear search" (the results bar's `close`);
     `search_tag_parent` {parent}: "in {parent}"; `search_tag_alias` {alias}:
     "also called {alias}"; `search_results` plural {count}: "1 result" /
     "{count} results"; `search_no_results`: "No results"; `search_no_results_in`
     {place}: "Nothing in {place} matches this search"; `search_no_results_library`:
     "Nothing in the library matches this search"; `search_everywhere`:
     "Search everywhere" (label).
   - The Inbox's name in "In Inbox" and "Search in Inbox" is the existing tab label's
     text; a collection's or tag's is `GridState.name`.
   - One key per `MistakeKind`, `query_<snake_case kind>`, using `{key}`, `{value}` or
     `{text}` as listed:
     - `query_unterminated_string`: "A quote is never closed"
     - `query_missing_operand`: "Something is missing here"
     - `query_missing_key`: "A field's name is missing before the colon"
     - `query_missing_value`: "A value is missing after the colon"
     - `query_unclosed_group`: "A bracket is opened and never closed"
     - `query_unexpected_close_paren`: "A bracket closes that was never opened"
     - `query_too_deep`: "Too many brackets inside each other"
     - `query_unknown_key` {key}: "No field is called “{key}”"
     - `query_no_such_tag` {text}: "No tag is called “{text}”"
     - `query_no_such_collection` {value}: "No collection is called “{value}”"
     - `query_smart_collection` {value}: "“{value}” is a smart collection, which in: cannot name"
     - `query_no_such_user` {value}: "No user is called “{value}”"
     - `query_no_such_choice` {key} {value}: "“{value}” is not one of the choices for {key}"
     - `query_not_a_value` {key} {value}: "“{value}” is not a value {key} can take"
     - `query_operator_not_allowed` {key}: "{key} cannot be compared with <, > or ="
     - `query_list_not_allowed` {key}: "{key} takes one value, not a list or a range"
     - `query_empty_not_allowed` {key}: "{key} needs a value inside the quotes"
     - `query_too_long`: "This search is too long"
     - `query_other`: "This part of the search cannot be read"
     Use the catalog's existing apostrophe and quote characters (see #214; do not fix
     the catalog's mix here).
   - Icons: add `history` (Material Symbols, outlined) as a vector drawable like the
     others in `res/drawable`.

2. **Mistake words** (`ui/search/Mistakes.kt`, pure, host-tested in
   `MistakesTest.kt`). `fun mistakeWords(text: String, mistake: Mistake): MistakeWords`
   picks the catalog key and its arguments. The marked text is `text` over the span
   (UTF-16 positions). For `UnknownKey`, `NoSuchCollection`, `SmartCollection`,
   `NoSuchUser`, `NoSuchChoice`, `NotAValue`, `OperatorNotAllowed`, `ListNotAllowed` and
   `EmptyNotAllowed` the server's span runs from the key to the end of the value
   (`hoard-server/src/search/validate.rs`, `field`): `{key}` is the marked text before
   its first colon, `{value}` what follows, without a leading `<`, `>`, `<=`, `>=` or
   `=` and without one pair of surrounding quotes. `NoSuchTag`'s `{text}` is the marked
   text without surrounding quotes. A span that is empty or has no colon where one is
   expected falls back to `query_other`. `fun firstWrong(check: QueryCheck): Mistake?`
   is the first mistake that is not unfinished, or null.

3. **Query text helpers** (`ui/search/SearchText.kt`, pure, host-tested):
   `applySuggestion(text, suggestion): Pair<String, Int>` replaces `suggestion.replaces`
   with `replacement` plus a space (no second space when one already follows; a key's
   replacement ends in its colon and gets no space), returning the text and the cursor;
   `orderChipLabel(order: GridOrder?, sortable: List<SortField>): SortLabel` per the
   acceptance check, reusing `sortName` and `directionsFor` from `ViewOptions.kt`;
   `canSubmit(check: QueryCheck, text: String): Boolean` is a `Good` check on non-blank
   text.

4. **The typing logic** (`ui/search/SearchLogic.kt`, host-tested in
   `SearchLogicTest.kt` with the doubles in `testing/Doubles.kt` and
   fakes that signal what the test waits for). A plain class, no Compose, holding:
   text and cursor; the scope (`everywhere: Boolean`) and whether the place offers one;
   the syntax check of the text (`QueryEditor.check`, at once on each change); the
   suggestions, read with `QueryEditor.suggest(text, cursor, 8)` on each change of text
   or cursor, the newer cancelling the older (`mapLatest`/`collectLatest`, no debounce);
   the recent searches; and the library's mistakes from the last submit, cleared when the
   text changes. Submitting asks `GridsViewModel` for a new search holder (step 5) and
   waits for its first answered state: `search.check.state == Wrong` (show the
   mistakes, stay), or a status of `Ready`, `Empty` or `Failed` with a good check (call
   `keepSearch`, hand the holder to the results). Tests: suggestions follow the cursor
   and an older answer never replaces a newer; a wrong syntax check blocks submit; a
   library mistake keeps typing open and clears on the next edit; a good answer keeps
   the search and hands the holder over; a failure still opens the results.

5. **Search grids** (`ui/grid/GridsViewModel.kt`, `GridLogic.kt`). `GridLogic` gains
   `setSearch(text: String, everywhere: Boolean)`, `keepSearch()`,
   `recentSearches(): List<RecentSearch>` and `forgetSearches()`, each wrapping the
   model and catching `GridException` as `setOrder` does. `GridsViewModel` keeps search
   holders apart from place holders, keyed by a `SearchId` (an increasing number),
   made by `searchHolder(library, place, text, everywhere): Pair<SearchId, GridHolder>`
   (a new `GridLogic` for the place, then `setSearch`) and closed when their entry leaves
   the stacks and no page draws them, as `retain`/`release` do for places; `startOver`
   and `closeAll` treat them as they treat places (a search's holder made again after
   `startOver` is set to its search again). A pending holder dropped from typing (back,
   a new submit) is closed at once.

6. **The stacks** (`ui/library/TabStacks.kt`, host-tested in `TabStacksTest.kt`). A
   search is always on top of its tab, and at most one per tab: add
   `searches: Map<PlaceTab, ShownSearch>` with
   `data class ShownSearch(val id: Long, val place: Place, val text: String, val everywhere: Boolean)`.
   `withSearch(s)` puts it on the shown tab (replacing one there); `back()` with a search
   on the shown tab removes it first; `tap` on the shown tab with a search goes to the
   tab's top and drops it; another tab keeps its search; `open` drops the tab's search
   (cannot happen from flat results, but keeps the rule simple). `encode`/`decode` save
   searches as extra entries `"s|<tab>|<place token>|<0/1>|<text>"`, split with a limit so
   the text may hold any character; a malformed one is dropped, not the whole state.
   After decode, a search's holder is remade (step 5) and set without waiting.

7. **The results page** (`ui/search/Results.kt`, wired in `library/Places.kt` and
   `library/LibraryFrame.kt`). `PlacesArea` adds a `SearchKey(library, id)` after the
   tab's place keys when the tab has a search. Its entry carries `NavDisplay`
   transition metadata so that pushing it runs no transition (it appears under the
   collapsing search bar), while popping it runs `pageTransition(forward = false)` and
   the back gesture decorator as a place does. The page draws, in place of
   `PlacePage`'s bar: a collapsed `SearchBar` whose `InputField` is read-only and shows
   the query, with `arrow_back` and `close`, a tap opening typing over it with the
   query; the chip row (`FilterChip`s from the search's place, then a spacer, then the
   order `AssistChip`, which opens the same view options sheet or card a place opens,
   with tile size); the count; then `GridArea` with the search's holder. `GridPage` gains
   `NoMatches(place name or null when everywhere)` from `EmptyKind.NoMatches`, drawn with
   `StatusPage` and the tonal button. `NavigationSuiteScaffold`'s layout type is
   `NavigationSuiteType.None` under 600 dp while the shown tab shows a search.

8. **The typing view** (`ui/search/SearchTyping.kt`). `FrameSearchBar` stops being
   inert: a `rememberSearchBarState()` the field expands, and the expanded content
   chosen by width and height (`ExpandedFullScreenSearchBar` under 600 dp wide or under
   480 dp high, else `ExpandedDockedSearchBar`, 720 dp at most). `PlaceBar` gains the
   `search` action that swaps in the same search bar, expanded at once, and swaps back on
   close. The field: `SearchBarDefaults.InputField` with a `TextFieldState`, the
   keyboard's action Search, `arrow_back` ("Back") leading, `close` ("Clear") trailing
   while non-empty, the placeholder per scope, and an `OutputTransformation` adding an
   underline span in `colorScheme.error` over each wrong mistake's span. Under it: the
   chips, then the mistake row, the suggestions (`ListItem`s, bold via an
   `AnnotatedString` from `Suggestion.bold`), or the recent list. Text, cursor, scope and
   being open are `rememberSaveable`. If `InputField` cannot take an
   `OutputTransformation`, stop and return with the question.

9. **Docs.** `docs/design/android-screens.md` already holds this slice's decisions;
   under "Left to the slices that build it", rewrite the bullet on the mistake's
   underline with what was found (date it), and add what was found about the results
   page's no-move entry if it needed anything unusual.

## Replan: the review round (2026-12-11)

The independent review (Opus) found the defects below. The plan's "No Rust changes are
expected" is replaced by step R1: the core says how far a search has been answered, and
the app stops forcing a reload to find out. All of R1 to R10 are this slice's; each gets a
test where a host test can show it.

R1. **The core says how far a search is answered** (`crates/hoard-core/src/grid/`,
   `records.rs`, `search.rs`, `data.rs`; tests in `grid/search/tests.rs` or beside them).
   `SearchView` gains two fields, set wherever `search_out`, `installed_seq`, `reading`,
   `failure_is_search` or the check change (in `derive` is simplest):
   ```rust
   /// How far the text last set has been answered.
   #[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
   pub enum SearchAnswer {
       /// The text is not good, so nothing is read: see `check`.
       Unread,
       /// Its first read is out.
       Reading,
       /// Its results are shown.
       Results,
       /// The library found mistakes in it: `check` holds them.
       Refused,
       /// Its first read failed: the status says why.
       Failed,
   }
   pub struct SearchView { /* … */ pub answer: SearchAnswer, pub results_shown: bool }
   ```
   `results_shown` is true while the tiles and counts are a search's results (this text's
   or an earlier one's on the same grid), not the place's. A failure of the place's own
   reads while the search is out leaves `answer` at `Reading`, and the search's results
   still install when it answers (test this sequence). Document both fields in
   `docs/design/interaction.md`, "A grid", "Given back", beside the query's state.
R2. **The app uses it** (`GridLogic.kt`, `SearchLogic.kt`, `GridsViewModel.kt`). Remove
   the `tracked` reload and every reading of `refreshing` for a search. A pending search
   has answered when `answer` is `Results`, `Refused` or `Failed`. The results page draws
   the grid only while `results_shown`; before it, the loading page, or for `Failed` the
   failure's page from the status. This also covers a search grid remade after process
   death or `startOver` (no place items labelled "N results"). Update
   `android-screens.md`, "Left to the slices", to the present (the bullet on telling the
   answer apart).
R3. **Library switch** (review 1): the effect in `LibraryFrame.kt` that takes answers
   writes to the current `stacks`, not the first composition's (key it on `libraryId` or
   go through `rememberUpdatedState`); an accepted holder is always either on the stacks
   or closed.
R4. **Turning the device** (review 4): reopening typing on recreation keeps what
   `SearchLogic` holds when it is already open for the same place: the pending search,
   the library's mistakes and the suggestions (which are read again if they were dropped).
R5. **A grid closed under a pending search** (review 5): when `GridsViewModel` closes a
   pending holder (`startOver`, `closeAll`, `discard`), the wait in `SearchLogic` ends
   (typing stays open, nothing pending), through a signal the real code gives; the test
   double does what the production flow does.
R6. **The keyboard after submit** (review 6): only the bar that is expanded on screen
   draws an expanded view and asks for focus and the keyboard; the results page's bar,
   composed while the shared state is still collapsing, does neither.
R7. **A recent search that answers with a mistake** (review 7): typing takes on the
   recent's place and scope wholly (its chips, placeholder and place name, from the
   pending grid's state), so a resubmit runs where the recent was made.
R8. **The scope changed while a submit is pending** (review 8): the pending search is
   dropped and submitted again in the new scope; the chip stays as tapped.
R9. **Back while a submit is pending** (review 9): back drops the pending search at
   once, in the same call that closes typing, so a late answer is not pushed.
R10. **Leaks** (review 10): `SearchViewModel.onCleared` closes its `QueryEditor`;
   `PlacesArea` forgets a `ShownSearch` once its page has left; an answered search whose
   answer is never taken is discarded when `SearchLogic` closes.

## Emulator round (2026-12-11, e746dfa's debug build, API 37 emulator)

Seen working: typing full screen with the keyboard up; suggestions as the mockup (bold,
"in anatomy", "also called sketchbook", counts); a tap on one completes it with a space;
Recent with Clear; a syntax mistake underlined in the error colour inside the field with
its reason; a library-found mistake ("No field is called “xqzv”") marked the same way
while typing stays open; the results screen (bar, chips, order chip, "10 results", grid);
the scope chip reloading (35 results); the order chip saying "Title" after choosing it in
the sheet; no matches for a whole-library search; back from the results to the place as it
was; the navigation bar hidden on a phone and the rail in a wide window; turning the
device on the results screen and while typing (text, scope and suggestions kept).

To fix (E1 to E5), each checked again on the emulator by the orchestrator:

E1. **Typing does not close after a good answer.** Full screen and docked alike: Search
    pushes the results page (it is there underneath, right), but the expanded view stays
    drawn over it with the field and the keyboard up, for good; only back reveals the
    results. The expanded view must collapse into the results screen's bar and the
    keyboard go down. (Seen on the first submit of a fresh start, and every time after.)
E2. **The docked panel is narrower than the bar.** In a window 1800 × 2400 px (686 dp
    wide), the expanded docked bar is about half the bar's width, and the collapsed bar's
    view options and avatar show beside it. As the mockup's (10) and the design say, the
    panel is as wide as the bar (the bar's own width, 720 dp at most) and covers it.
E3. **Tapping the query on the results screen** opens typing with the cursor where the tap
    fell; put it at the end of the query.
E4. **"0 results" shows above the no-matches page.** The count line is left out while the
    no-matches page is shown, as in the mockup's (9).
E5. **The chosen scope chip has no check mark.** The mockup's (2) chosen chip has
    `check` as its leading icon; give the chosen `FilterChip` that icon.

## Decisions made here

Owner, 2026-12-11, written into `docs/design/android-screens.md`, "Search":

- A mistake only the library finds: Search keeps typing open until the library answers;
  a mistake is marked in the field, a good answer shows the results.
- A recent search runs in the place and scope it was made in, whatever place search
  was opened in; its results' chips are that place's, and back returns to where search
  was opened.
- Submitting moves no page: the expanded bar collapses into the results screen's bar;
  back from the results is the usual page move and gesture.
- The order chip says the direction for Date added ("Newest first"), and the field's
  name for any other order.

## State

Approved by the owner, 2026-12-11. Implementer: steps 1 to 9 built and committed, host-tested
(`ui/search/*Test`, `GridLogicSearchTest`, `GridsViewModelTest`, `TabStacksTest`). Nothing
was run on a device or emulator: the typing view, the results screen, the page-move
behaviour and the keyboard are for the owner's eyes. `kotlinx-coroutines-test` was not added
(a new dependency, not approved here); the tests run on `runBlocking`'s own event loop and wait
for states and events.

Orchestrator, finish-slice (2026-12-11): built through d164f65, pushed; CI run 48926116358
on d164f65 running. Scope checked: every changed file serves a plan step (the small
supporting changes the report lists are kept). Test waits: no timer is waited on in the
search logic, so channel-signalled fakes meet "Tests and time" without virtual time; the
plan's mention of `kotlinx-coroutines-test` is dropped, no dependency added. Open for the
review round: the app tells the search's answer by forcing a reload (double first read,
leaning on `refreshing`); the orchestrator wants a core flag instead (replan pending).
Independent review (Opus) done: eleven findings. 1, 3, 4, 5, 7, 8, 9 and 10 are defects
or hardening in this slice's code, fixed in R3 to R10; 2, 3 and 11 come from the app not
knowing when a search answered, fixed by the core flag in R1 and R2 (11 was to be filed;
R2 fixes it instead); 6 needs a device and gets the guard in R6. None dropped, none filed.
Emulator checks of the screens come after the fixes.

## Next step

Implementer (2026-12-11): E1 to E5 fixed and seen on the emulator (phone and 1800 x 2400
window); `ui.*` unit tests 245 passed. Not seen: the collapse animation itself (screenshots
are of the settled screens), the results bar while the bar collapses under TalkBack, a
physical keyboard. The orchestrator rechecks on the emulator, reruns CI and closes the slice.
