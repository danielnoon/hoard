# Slice: android-places

- Track: android-library, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) ("The top level",
  "Collections and Tags", "Back", "A grid's states", "Opening the app", "Left to the
  slices that build it"), [android.md](../design/android.md) ("The app's structure"),
  [interaction.md](../design/interaction.md) ("Places", "Browsing", "A grid")
- Issues taken: none (#187 stays with `backlog-android`)
- Model: medium. The hardest decision left to the implementer is how folder tiles and
  items share one scroll in one lazy grid; the plan fixes the back stacks, the motion
  and the states, and the rest follows `android-grid`'s patterns.

## Goal

Collections and Tags are places on Android: their top levels of folder tiles, a place's
top bar, folder tiles before the items, and each of the four places keeping its own back
stack, with Android's page motion between the levels.

## Acceptance checks

- [ ] Collections shows the top-level collections and Tags the top-level tags as folder
  tiles: a square on the tinted well with 12 dp corners, the icon (`folder`,
  `filter_alt` for a smart collection, `sell` for a tag; `folder` for a kind this
  build does not know), the name on one line ending in an ellipsis, and "86 items"
  beneath (none when the count is not known); 160 dp at most, 8 dp between, 16 dp
  margins. `folderColumns(W)` = ⌈(W − 32 + 8) / (160 + 8)⌉ gives 2 at 360 dp, 3 at
  412, 5 at 812 and 6 at 920, in a JVM test. Screenshots of both at 411 dp, and of
  Collections at 2400x1080.
- [ ] A tap on a folder tile opens that place with Android's page move inside the
  place's area: the new place comes in from the end over the old, the bar or rail
  staying still; back (the top bar's arrow, Escape) runs it the other way, and the back
  gesture shows the place returned to as the frame's pages do (shrinking, scrim), in
  the place's area only. One tap opens one level, however fast it is repeated.
- [ ] Inside a collection or tag, a `TopAppBar` takes the search bar's place: back (says
  "Back"), the place's name with its parent's name beneath (nothing beneath at the first
  level); it slides away on scrolling down and back on scrolling up as the search bar
  does. Folder tiles come first, then the items directly there, starting on a new row,
  in one scroll; a smart collection has no folder tiles; a tag's children are its
  narrower tags. Screenshots of a collection holding child collections (one smart) and
  items, at 411 dp and 2400x1080, and of a tag with a narrower tag.
- [ ] Each of the four places keeps its own back stack and each level its scroll
  position: going three deep in Collections, to Tags and back to Collections returns to
  the third level where it was scrolled, and back from there returns up the levels with
  their positions. Tapping the place already shown goes to its top level from deep
  inside it, and at its top level scrolls to the top. Back from the top level of the
  Inbox, Collections or Tags shows All; from All it leaves the app. `TabStacksTest`
  covers every rule; the emulator shows the motion.
- [ ] Rotation and process death keep every tab's stack (saved state), and reopening the
  app opens the place last shown, nested ones included, at the position last shown,
  with back going up through its ancestors once the place's path is read. A kept place
  that answers `Gone` or `NotAllowed` at start opens All (owner, 2026-12-11, as on
  GNOME). `TabStacksTest`; on the emulator, `am kill` three levels down.
- [ ] Every state of these places shows as android-screens.md "A grid's states" says,
  under the top bar or search bar, decided by `gridPage` in a JVM test: Empty collection
  (`folder`, "Nothing has been put in Hands"), Empty smart collection (`filter_alt`,
  "Nothing matches this collection’s search"), a tag nothing carries (`sell`, "No
  items", "Nothing is tagged sketch yet"), No collections, No tags, and Couldn't load
  with the reason (`Gone`, `SavedQueryWrong` among them). Screenshots of each.
- [ ] The frame's banner and Can't reach are decided for Collections and Tags by whether
  the shown grid has shown anything, as for All and the Inbox; `answeredSinceShown` is
  gone if nothing else uses it (`FrameTest`).
- [ ] The New items pill, pull to reload, the ring and the 404 rules of `android-grid`
  hold in every place (one grid component).
- [ ] No test waits a fixed time (decision 0056).
- [ ] CI is green on the slice's last commit.

## Out of scope

- The view options button and sheet in the search bar and the top bar, and the scroll
  handle: `android-view-options`.
- The top bar's `search` button ("Search in Anatomy") and search itself:
  `android-search`.
- Opening an item: `android-viewer`. A tap on an item tile still does nothing.
- A chip in details going to its tag or collection: `android-details`.
- Making, renaming or deleting collections and tags: M4.

## Plan

Follow `android-grid`'s pattern: logic with no Android types in plain Kotlin files tested
on the host's JVM, holders in a `ViewModel`, composables that only draw. **No test waits a
fixed time** (decision 0056; tooling.md "Tests and time"). **Run nothing workspace-wide
here**: no `cargo xtask check`, no workspace-wide cargo command; run the app's named JVM
test classes (`./gradlew :app:testHttpTestingUnitTest --tests '…'`), `cargo xtask
strings`, and `./gradlew :app:assembleDebug -Pabis=arm64-v8a,x86_64` once at the end. Do
not start the emulator: the orchestrator runs the emulator checks.

1. **Back stacks** (`ui/library/TabStacks.kt`, no Android types; `TabStacksTest`).
   `data class TabStacks(val tab: PlaceTab, val stacks: Map<PlaceTab, List<Place>>)`,
   each stack starting at its tab's top place (`placeOf(tab)`), with pure operations:
   `open(place)` pushes on the shown tab (not when it is already on top); `back()`
   pops, or at a top level other than All shows All, or at All's top returns null (the
   app leaves); `tap(tab)`: another tab shows it with its stack as it was, the shown tab
   deeper than its top pops to its top, at its top asks for a scroll to the top (an
   outcome, not state); `shown: Place`. `restore(lastShown)`: a nested place opens its
   tab (`Collection` → Collections, `Tag` → Tags) as `[top, place]`;
   `withPath(place, path)` puts the ancestors read from the place's `GridState.path`
   between, once, without moving the shown place; `lost()` (the kept place answered
   `Gone` or `NotAllowed` at start) shows All with that tab's stack back to its top.
   A saver to and from a list of strings, so `rememberSaveable` keeps it, keyed by the
   library.
2. **Grids by place** (`ui/grid/GridsViewModel.kt`): holders keyed by `Place`, not
   `PlaceTab`; `retain(places: Set<Place>)` closes the holders of places on no tab's
   stack. A library switch closes all, as now. `GridLogic(core, place)` already takes a
   place.
3. **The places' area** (`ui/library/LibraryFrame.kt`, a new `ui/library/Places.kt`):
   the shown tab's stack is drawn by a `NavDisplay` in the area under the bar and beside
   the navigation, with the frame's own motion: `transitionSpec`/`popTransitionSpec`
   `pageTransition` (`ui/Motion.kt`), `predictivePopTransitionSpec`
   `heldForBackGesture()`, and `rememberBackGestureDecorator` with its own `BackMotion`
   following this display's back events, so the gesture draws in this area only; plus
   the saveable-state decorator. Its keys are `@Serializable` place keys carrying the
   library's id, as `Destinations.kt`'s are. Its `onBack` is `TabStacks.back()`; at a top
   level other than All a back handler shows All; at All's top nothing is handled, so
   back leaves the app. The outer `NavDisplay` and its pages are unchanged.
4. **Top bar** (`ui/library/PlaceBar.kt`): a `TopAppBar` in the search bar's place in a
   collection or tag: `arrow_back` (says "Back", catalog `back` if present), the name
   (`GridState.name`) and beneath it the parent's (`path.last()`, nothing at the first
   level), sliding with `BarScroll` as the search bar does. The status pages inside a
   place sit under it.
5. **Folder tiles and one scroll** (`ui/grid/Grid.kt`, `ui/grid/Tiles.kt`):
   `folderColumns(widthDp)` and `folderIcon(kind: ChildKind)` in `Tiles.kt` (tested); a
   `Tile.Child` is drawn as android-screens.md "Collections and Tags" says. Inside a
   place, folder tiles at their columns, margins and gaps come first and the items at
   the tile size's columns start on a new row, in one `LazyVerticalGrid`. A way that
   keeps one grid: `GridCells.Fixed(lcm(folderColumns, itemColumns))` with spans, a
   full-line spacer after the last child, and padding per cell for the gaps and
   margins; any equivalent is fine. Whatever maps a lazy index to the core's position
   (and back, for `show`, the kept position and the scroll to it) is a pure function
   with a JVM test. Record what was found in android-screens.md, "Left to the slices
   that build it" ("Folder tiles and items in one scroll") as settled.
6. **States** (`ui/grid/GridLogic.kt`): `gridPage` takes the place and its
   `collection_kind` and gives `EmptyCollection(name)`, `EmptySmartCollection`,
   `EmptyTag(name)`, `NoCollections`, `NoTags` beside the existing pages (a name not
   yet read shows the body without it only if the catalog has such a text; otherwise
   wait for the name, as the state carries it once read).
7. **The frame**: `somethingShown` uses the shown grid for every tab; remove
   `answeredSinceShown` and its tests if nothing else uses it. Keep the shown place
   (`TabStacks.shown`) and its grid's first visible position as `keepLastShown`, on
   the same serial IO queue. Start from `startPlace` extended to nested places; on the
   start place's first state, `withPath` its ancestors, or `lost()` on `Gone` or
   `NotAllowed`.
8. **Strings** (`strings/catalog.toml`, `cargo xtask strings`): `folder_items` (count)
   one "1 item" / other "{count} items"; `empty_collection` "Empty collection" (label);
   `empty_collection_body` (name) "Nothing has been put in {name}";
   `empty_smart_collection_body` "Nothing matches this collection’s search";
   `empty_tag` "No items" (label); `empty_tag_body` (name) "Nothing is tagged {name}
   yet"; `no_collections` "No collections" (label); `no_collections_body` "Collections
   made on a computer appear here"; `no_tags` "No tags" (label); `no_tags_body` "Tags
   appear here once items have them"; `back` "Back" if the catalog has none. Notes say
   Android; `gnome-places` may add keys of its own for GNOME's different bodies.
9. **Icons**: `filter_alt` (others present).
10. **Docs**: android.md "The app's structure" (the places, `TabStacks`, the nested
    display and its motion); android-screens.md only where something was found.

## Decisions made here

- Going into and out of a place uses Android's page move and back gesture, drawn in the
  place's area with the bar or rail still (owner, 2026-12-11):
  [android-screens.md](../design/android-screens.md#back).
- A kept place that answers `Gone` or `NotAllowed` at start opens All, as on GNOME
  (owner, 2026-12-11): [android-screens.md](../design/android-screens.md#opening-the-app).

## State

Approved by the owner, 2026-12-11.

Built (steps 1 to 10): `TabStacks` and its test, grids by place, `PlacesArea`/`PlacePage`/
`PlaceBar`, folder rows in the one lazy grid with the position mapping, the new pages in
`gridPage`, the frame on the shown grid (`answeredSinceShown` removed), strings, `filter_alt`,
docs. JVM tests for `ui.*` pass and `assembleDebug` builds. Not run: the emulator checks
(motion, back gesture, rotation, `am kill`, screenshots), which the orchestrator runs.

Checks by the orchestrator (2026-12-11):
- CI on 90d8c65: pending at the time of the review.
- Emulator, 411 dp: Collections' top level (six tiles, three columns) and Anatomy (three
  folder tiles, one of them smart with the filter icon, then six items on a new row) look as
  the design says. The other checks wait for the fixes below.
- Review (Opus, one pass) done. Its findings are under Next step; all are being fixed in this
  round, and none is reviewed again (for "Not verified").

Review fixes (implementer, 2026-12-11), all ten done: (1) `PlacePage` has the surface colour;
(2) a `GridHolder` is closed only when off every stack and no page draws it (`attach`/`release`
from `DisposableEffect`, `retain` for the rest); (3) the display is keyed on library and tab, and
the account list is drawn once by `LibraryFrame`, placed by the avatar's window bounds;
(4) `start` and `startSettled` are `rememberSaveable`; (5) `countKnown` (both counts) drives the
ring and the page, tested; (6) the gate is asked by `localWithoutPermission`, only when retrying
with nothing shown, tested for the banner case never asking; (7) `open` cuts the stack back to a
place already on it, tested with `back(from)` on the top; (8) the page is computed per
`PlacePage` from its own grid; (9) `pageForGrid` is tested with `GridView`s, and the logic test
uses it; (10) `peek` and `lazyCount` removed. Ran `*ui.*` unit tests (147 passed) and
`assembleDebug`. Not tested on the JVM: `GridsViewModel`'s attach/release (needs the main
dispatcher and no test dependency for it exists), and everything on screen.

## Next step

The implementer fixes these review findings, each with a JVM test where the logic allows
one, and runs only the aimed tests (`./gradlew :app:testHttpTestingUnitTest --tests
'<class>'`) and `:app:assembleDebug`. No workspace-wide build, no fixed waits in tests.

1. **Opaque place pages.** `Places.kt` `PlacePage`'s root Box has no background, so during
   the page move and the back gesture the page underneath shows through gaps, margins and
   status pages. Give it `MaterialTheme.colorScheme.surface` (the colour the outer screens
   paint).
2. **A closed holder drawn again.** Back closes the leaving place's `GridHolder` at once
   (`retain` from a `LaunchedEffect`), but its page is still composed for the 450 ms move; a
   tap on the same tile within that time re-targets the same composition, whose
   `remember(libraryId, place)` keeps the closed holder while `shownHolder` gets a new one.
   Close a holder only once no page of it is composed and its place is on no stack (for
   example from the entry's `DisposableEffect` `onDispose`, with `retain` left for places
   never drawn), so a page and the frame always read the same, open holder.
3. **Library switch without motion.** `key(stacks.tab)` around the inner `NavDisplay` makes
   a switch between libraries on the same tab play the page-open move, drawing the old
   library's closed holders, and composes a second account sheet. Key it on
   `(library, stacks.tab)` so a switch rebuilds the display at once, as before this slice,
   and hoist the `AccountList` sheet out of the per-page search bar into `LibraryFrame`, so
   the one sheet slides away over what it opens (android-screens.md, "The account list").
4. **Rotation must not lose a place.** `start` and `startSettled` in `LibraryFrame` are plain
   `remember`, so after a rotation a shown place that answers `Gone` or `NotAllowed` is
   treated as the lost start place and the user is thrown to All. Keep both across
   configuration changes and process death (`rememberSaveable` keyed by the library, or the
   ViewModel), so `lost()` applies only to the place kept at the app's start.
5. **Ring when the children count is slow.** `GridLogic.views()` treats the page as counted
   once `itemCount` is known; in a collection or tag `childrenCount` may come later, and the
   page then stays blank with no ring. Count as not yet known while either is null; add the
   case to `GridLogicTest`.
6. **The network gate on every state.** `LibraryViewModel` asks `gate.mustAsk(address)` on
   every state while `Retrying`, which may resolve a host name and hold back the banner.
   Ask it only when the page that needs it would be shown (the shown grid has shown
   nothing), and restore a test that the banner case never asks the gate.
7. **A place twice on a stack.** `TabStacks.open` refuses only the place on top. When the
   place is already deeper on the stack, cut the stack back to it instead of pushing a
   second copy; test it, and `back()` with `from` equal to the top.
8. **Each page its own connection page.** The `FramePage` is computed once from the shown
   holder and passed to every composed `PlacePage`, so the leaving page flips between the
   banner and Can't reach during a move. Compute it per page from that page's holder.
9. **Tests that test the claim.** `FrameTest.the_shown_grid_decides_the_banner_for_every_place`
   and `LibraryFrameLogicTest.the_banner_follows_a_connection_that_dropped_and_a_switch_starts_over`
   now pass the answer in by hand. Move the choice of page into a plain function that takes
   the shown holder's state (or `shownSomething`) and the connection, and test that.
10. **Unused code.** Remove `GridsViewModel.peek()`, and `lazyCount` unless code other than
    its test uses it.

Update the design files if any of these changes what they say, write what was done into
State, and commit with a message naming the slice.
