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

## Next step

The orchestrator runs the emulator checks and the screenshots, then finishes the slice.
