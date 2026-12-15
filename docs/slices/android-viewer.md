# Slice: android-viewer

- Track: android-viewer, milestone M2
- Design areas: [android-screens.md, "The viewer"](../design/android-screens.md#the-viewer)
  (The title bar, Touch, Open in another app, The viewer with a mouse, The viewer's
  states), [android.md, "The app's structure"](../design/android.md#the-apps-structure),
  [core.md, the `ItemViewer`](../design/core.md) (`GridModel::open`),
  [dependencies.md](../design/dependencies.md#android) (Telephoto, `coil-gif`)
- Issues taken: none (no open issue names the viewer's code)
- Model: large. The hardest decisions left to the implementer are the gesture
  arbitration (pager, zoom, swipe down and the back gesture, where the first 8 dp decide
  and a zoomed picture only pans), the shared element from a tile in a nested
  `NavDisplay` into a top-level entry, and the lifetime of the core's `GridModel` and
  `ItemViewer` across entries, rotation and process death.

## Goal

Tapping an item's tile in any grid (a place or search results) opens the Android viewer
of [android-screens.md](../design/android-screens.md#the-viewer) for pictures: a pager
over the grid's items with zoom and pan, the title bar, hidden bars, swiping down or back
to close into the tile, mouse and keys, every state page, and Open in another app.

## Acceptance checks

- [ ] A tap on an item tile in All, the Inbox, a collection, a tag and search results
      opens the viewer at that item; back returns to the same grid, scrolled so the item
      last shown is in view (emulator).
- [ ] The viewer covers the whole window with no navigation bar or rail, in the dark
      scheme with black behind the media, in a light-themed system too (emulator
      screenshot).
- [ ] The title bar shows the item's title, or its file name when it has none, and under
      it "12 of 1,204" with the number grouped by the locale; Back and More (with "Open in
      another app") are there, with their content descriptions (emulator; JVM test of the
      title and position line).
- [ ] Swiping left and right moves to the next and previous item; a neighbour shows its
      grid thumbnail enlarged while it is dragged in, then its file; the viewer's position
      follows (emulator; JVM test over the core that `go` follows the pager's page).
- [ ] The thumbnail shows at once, enlarged, and the file replaces it when loaded; a wait
      of more than a second shows a ring over it (emulator; JVM test of the one-second
      rule on virtual time).
- [ ] Pinch zooms from fit to four times full size; double tap goes to full size at that
      point (or twice the fit when full size is smaller) and a second double tap fits it
      again; drag pans; a very large picture stays sharp at full size (Telephoto tiles)
      (emulator, with a picture over 8000 px wide; JVM test of the double-tap target).
- [ ] While zoomed in, a drag only pans, at the picture's edge too: it never changes item
      or closes the viewer; pinching back to fit gives those gestures back (emulator).
- [ ] A drag that starts sideways pages, one that starts downwards closes, and the first
      8 dp decide; swiping down follows the finger and shrinks, closes past a third of the
      window's height or with a flick, and returns if let go sooner (emulator; JVM test of
      the direction rule and the close rule).
- [ ] Android's back gesture on the viewer shrinks the media with its progress, shrinks it
      into its tile on commit, and restores it when cancelled (emulator).
- [ ] Opening grows the tile's thumbnail into the page, and leaving shrinks the picture
      into the tile of the item last shown (shared element); if that cannot be made clean,
      the viewer fades in and out instead, as the design allows, and the slice file says
      why (emulator).
- [ ] A tap hides the title bar with Android's status and gesture bars; another tap, or a
      swipe in from an edge, shows them all; hidden carries from item to item
      (emulator).
- [ ] With a mouse: Left and Right page; Escape closes; the previous and next buttons show
      while the pointer moves and hide with the bars three seconds after it stops, absent
      where there is nowhere to go; Ctrl with the wheel zooms at the pointer; a double
      click toggles fit and full size; a sideways mouse drag does not page (emulator with
      host mouse and keyboard).
- [ ] An animated GIF loops, with no controls (emulator).
- [ ] The state pages, in the viewer's dark colours with the title bar and swiping still
      there: a picture Android cannot decode is "Can’t show this image" with "It uses
      <type>, which this device has no decoder for" (or "This device has no decoder for
      it") and Open in another app; an item of kind Other is `draft`, its file name, its
      kind and size, and Open in another app; a failed read is "Couldn’t load this item",
      the reason and Try again (which retries); an item deleted while open is "This item is
      gone", "It was deleted from the library", and Next item, or Back to the grid when
      there is none; the buttons are tonal (JVM test of the page rule; emulator for the
      failed and gone pages at least).
- [ ] Open in another app fetches the original into the app's cache under a dialog with a
      progress bar, the file name and Cancel, then offers it with Android's chooser; a
      file already fetched is offered at once; Cancel stops the fetch and leaves no partial
      file; no app able to open it is the snackbar "No app on this device can open this
      file"; a failed fetch is "Couldn’t fetch the file" and the reason (JVM test over a
      held HTTP double for fetch, cancel, cache hit and failures; emulator for the chooser).
- [ ] Turning the phone or resizing keeps the item and its zoom; process death with the
      viewer open restores it at the same item over the same grid (emulator, "Don't keep
      activities" or `am kill`).
- [ ] A video or a sound item opens to its enlarged thumbnail (a sound with no thumbnail,
      the `music_note` square) with no controls, until `android-playback` (emulator).
- [ ] Every JVM test named in the plan passes in CI, written on virtual time with the HTTP
      double's reads held from the start (no fixed waits); the `android` CI job passes on
      the slice's last code commit.
- [ ] `docs/design/android.md` describes the viewer's structure as built, and
      `android-screens.md`'s "Left to the slices that build it" records what was found for
      the tile growing into the viewer, `FlickToDismiss`, Telephoto at a zoomed edge, and
      hiding Android's bars.

## Out of scope

- The details (sheet and pane, the Details button, swipe up, the `I` key): `android-details`.
  The title bar has no Details button until then.
- Video and sound playback, their controls, the menu's playback items, Turn, Space and a
  click to play, keeping the screen on: `android-playback`. Playing out of sight:
  `android-background-playback`.
- "Can’t play this video" and "Can’t play this sound", and a video that plays as a sound:
  `android-playback`, which adds their strings.
- The paged viewer for an item of several pages (M4); the first page shows.
- A viewer opened by an item's id (`HoardCore.viewer(item_id)`): nothing on Android opens
  one in M2.
- Saving to shared storage (M2 keeps the file in the app's cache only).
- Clearing the Open-in-another-app cache when a library is forgotten: with issue #213's
  thumbnails, add to that issue.

## Plan

Follow the existing patterns: logic with no Android types in its own file with a JVM test
(`GridLogic.kt`/`GridLogicTest`, `Tiles.kt`/`TilesTest`), Compose in a separate file, the
core's listener wrapped once as a conflated Flow (`flows/Flows.kt`), keys in
`ui/Destinations.kt`, strings from `strings/catalog.toml` through the generator
([strings.md](../design/strings.md)), icons copied as vector drawables
([dependencies.md](../design/dependencies.md#android), "Icons").

1. **Dependencies** (`android/app/build.gradle.kts`): `me.saket.telephoto:zoomable-image-coil3:0.19.0`,
   `me.saket.telephoto:flick:0.19.0`, `io.coil-kt.coil3:coil-gif:3.7.0`. Check that
   Gradle resolves Coil to 3.7.0 (not Telephoto's declared 3.2.0) and that AboutLibraries
   lists them. Register Coil's animated decoder in `HoardApplication.newImageLoader`.

2. **The key and the grids' owner.**
   - `ui/Destinations.kt`: `@Serializable data class Viewer(val library: String, val grid: GridRef, val position: Long) : NavKey`,
     with `@Serializable sealed interface GridRef` of `OfPlace(place: String)` (the
     `token(Place)` of `TabStacks.kt`) and `OfSearch(id: Long, place: String, text: String, everywhere: Boolean)`,
     enough to remake the grid after process death through `GridsViewModel.holder` or
     `searchHolderFor`. `position` is the item's position among the grid's items when
     opened, updated in the key's saved state as the viewer moves (replace the key on the
     stack, or keep the moving position in the entry's `ViewModel` `SavedStateHandle`; either
     way a restore opens at the item last shown).
   - The viewer is an entry on the top-level back stack in `HoardNavigation`, over
     `Library`, so it covers the navigation bar and rail and a later slice can push a place
     over it. `GridsViewModel` moves from the `Library` entry's store to the activity's
     (as `LinkViewModel` and `NoticeViewModel` are), so the viewer reaches the same
     `GridHolder`; `HoardNavigation` closes its grids (`closeAll`, made internal) when
     `Library` leaves the back stack, which the entry's `onCleared` did before. The viewer
     `attach`es its holder while it is on the stack and `release`s it when it leaves, so the
     grid is never closed under it (the `GridModel` must outlive the `ItemViewer`,
     [core.md](../design/core.md)).
   - Opening: `GridArea` gets `onOpenItem(tile: Long)`; the item tile is clickable (folder
     tiles keep `onOpen`). `PlacePage` and the results screen push `Viewer` for their grid.
     A second tap while a viewer is being pushed does nothing (check the top of the stack,
     as the other pushes do).

3. **`ui/viewer/ViewerLogic.kt`** (no Android types; `ViewerLogicTest` over the real core
   with `CannedHttp`, like `GridLogicTest`): made from a `GridHolder`'s logic and a tile
   (`GridModel.open(tile)`) or, on restore, `open(0)` then `go(position)`; offers
   `ItemViewer.states()` (a new conflated Flow in `flows/Flows.kt`, unwatching safely
   after close as `GridModel.states()` does) mapped to a `ViewerView`: the state, the
   `ViewerPage` to draw, the title line and the position line. Holds `next`, `previous`,
   `go(position)` (from the pager settling), `retry`, and `close()` (drops the viewer;
   nothing reaches the HTTP double after it). Pure functions beside it, each tested:
   - `viewerTitle(item)`: the title, else the file's name, else empty.
   - `positionLine(state, format)`: "12 of 1,204" from `position + 1` and `count`
     (catalog plural with the number formatted by the locale); null for one item or while
     the count is unknown.
   - `viewerPage(state, imageFailed: ImageFailure?)` →
     `Waiting` (thumbnail, ring after a second) / `Picture` / `Placeholder` (video or sound
     until `android-playback`) / `CannotDecode(typeName)` / `OtherKind(fileName, typeName, size)` /
     `Failed(reason, canRetry)` / `Gone(hasNext)`; `ImageFailure` is what Coil reported
     for the file (a decode failure versus a fetch failure, which is `Failed` with the
     no-answer reason and Try again).
   - The one-second rule for the ring as a function given the time (as `COUNT_SLOW_MS`
     is), so the test needs no clock.
   - `neighbourTile(state, page)`: the grid tile to show enlarged for a page that is not
     the current one (`tile - position + page`), read from the grid's `tiles`.
   - `pageCount(state)`: `count`, else `position + 1` plus one when `has_next`.

4. **`ui/viewer/Gestures.kt`** (no Android types; `GesturesTest`):
   `dragIntent(dx, dy, slopPx)` → `None` / `Page` / `Close` / `Up` (the first 8 dp decide;
   `Up` does nothing in this slice and becomes the details' in `android-details`);
   `closes(offsetY, windowHeight, velocityY, flickVelocity)`;
   `doubleTapScale(fitScale, fullScale)` (full size, or twice the fit when full size is
   smaller; from zoomed, back to fit); the zoom limit (four times full size);
   `prevNextShown(hasPrevious, hasNext, barsShown)`.

5. **`ui/viewer/ViewerScreen.kt`** (Compose): `HoardTheme(dark = true)`, black behind the
   media, light status-bar icons while shown.
   - `HorizontalPager` of `pageCount` pages, `beyondViewportPageCount = 1`; the current page
     draws the viewer's item, the others `neighbourTile`'s thumbnail enlarged; the settled
     page calls `go`. Moving to another item starts it fitted. A mouse drag does not page.
   - A picture is Telephoto's `ZoomableAsyncImage` over a Coil request built from
     `ViewerFile.request` (URL and each header, as `Grid.kt`'s `imageRequest`), with the
     tile's thumbnail request as the placeholder (Coil's memory-cache key), max zoom per
     step 4, double tap per `doubleTapScale`. An animated image is the same with no
     controls. While zoomed, disable the pager's and the close gesture's scrolling, and
     check at the edge that Telephoto does not hand the drag to the pager (enforce it if it
     does: [android-screens.md](../design/android-screens.md#left-to-the-slices-that-build-it)).
   - Swiping down: Telephoto's `FlickToDismiss` around the page, or the gesture written by
     hand with `Gestures.kt`'s rules if it cannot give the first-8-dp arbitration; record
     which in `android-screens.md`.
   - The back gesture: the viewer's entry is excluded from `rememberBackGestureDecorator`'s
     page motion (entry metadata) and handles the back events itself
     (`NavigationBackHandler` or the dispatcher's `transitionState`, as `BackMotion` reads
     it), shrinking the media with the progress as swiping down does; commit pops and runs
     the return into the tile; cancel restores.
   - The shared element: one `SharedTransitionLayout` around the top-level `NavDisplay`
     (its `sharedTransitionScope`, or Compose's `SharedTransitionLayout` with
     `LocalNavAnimatedContentScope`); the tile's thumbnail and the viewer's media share the
     key of the item's id. The tile sits inside the places' nested `NavDisplay`, so it must
     take the **outer** entry's `AnimatedVisibilityScope` (captured in the `Library` entry
     and handed down by a composition local), not the inner one's. Before the return, the
     grid is scrolled so the last item's tile is in view (`GridHolder.reveal(tile)`, applied
     by `settle` before the frame, only when the tile is out of view). If it cannot be made
     clean, including during the back gesture (Navigation 3's notes list shared-element
     faults during a back gesture), fall back to a fade and write down why.
   - Bars: tap toggles the title bar and Android's bars together through
     `WindowInsetsControllerCompat` (behaviour default, so a swipe from the edge brings
     Android's bars back and the viewer, seeing them visible in its insets, shows its own);
     hidden is kept in the entry's `ViewModel` and carries from item to item; leaving the
     viewer shows Android's bars again.
   - The title bar: `TopAppBar` on a gradient under the status bar: Back (`arrow_back`,
     "Back"), the title and position line, More (`more_vert`, "More") with a
     `DropdownMenu` holding "Open in another app".
   - Mouse and keys: `onPreviewKeyEvent` for Left, Right, Escape; pointer movement shows the
     bars and the 48 dp previous and next buttons (`chevron_left` "Previous",
     `chevron_right` "Next"), hidden three seconds after it stops, on a picture too; Ctrl
     with the wheel zooms at the pointer (Telephoto's own if it has it, else by its state);
     a double click is the double tap.
   - State pages: `StatusPage` in the dark scheme with tonal buttons where the media
     would be, per `viewerPage`; the title bar and swiping stay.
   - Turning, resizing and process death keep the item (`position` in saved state) and the
     zoom (Telephoto's saveable zoom state per page).

6. **`ui/viewer/OpenElsewhere.kt`** (no Android types apart from a `File` cache directory;
   `OpenElsewhereTest` over a held HTTP double): fetches `ViewerFile.request` with the
   app's one `OkHttpClient` (or the core's `HttpClient` trait if that reads more simply,
   as long as it streams to disk) into `cacheDir/open/<item id>/<safe file name>`, writing
   a temporary file and renaming it when complete; progress as bytes of `size`; cancel
   deletes the partial file; a complete file of the right size is a hit, offered at once.
   Failure reasons: no room (`ENOSPC`) is "The device has no room left", a failed request
   the existing "The library did not answer"-style reason. The Compose side: an
   `AlertDialog` with a `LinearProgressIndicator`, the file name and Cancel; then
   `ACTION_VIEW` with the file's media type through a `FileProvider`
   (`${applicationId}.files`, `res/xml/file_paths.xml` naming `cache-path open/`) with
   `FLAG_GRANT_READ_URI_PERMISSION`, wrapped in `Intent.createChooser`;
   `ActivityNotFoundException` is the snackbar.

7. **Strings** (`strings/catalog.toml`, then the generator): sentence case, GNOME's
   capitals derived. Reuse a key that exists (`try_again`, the grid's reasons). New, each
   with a note saying where it shows: `viewer_position` (plural over `count`, args
   `position` and `count`), `viewer_back`, `viewer_more`, `open_in_another_app` ("Open in
   another app"; GNOME "Open in Another App…" by override), `open_fetching_cancel` if
   `cancel` does not exist, `open_no_app`, `open_fetch_failed`, `reason_no_room`,
   `viewer_cant_show_image`, `viewer_no_decoder_named` (arg `format`),
   `viewer_no_decoder`, `viewer_load_failed`, `viewer_gone`, `viewer_gone_body`,
   `viewer_next_item`, `viewer_back_to_grid`, `viewer_previous`, `viewer_next`. Before
   adding one, `grep` the catalog on `main` for a key `gnome-viewer` may already have
   merged for the same text and use it.

8. **Icons**: copy `arrow_back` (if not there), `more_vert`, `chevron_left`,
   `chevron_right`, `draft`, `warning`, `delete`, `music_note`, `image`, `videocam` as
   needed, per dependencies.md's "Icons" row.

9. **Tests** (JVM, in `android/app/src/test/kotlin/dev/beaw/hoard/ui/viewer/`):
   `ViewerLogicTest` (open at a tile gives that item and its position; the position line;
   `next`/`previous`/`go`; a failed read gives `Failed` and `retry` reads again; a 404 gives
   `Gone(hasNext)`; restore by `open(0)` + `go(n)`; after `close()` the double sees no
   request), `GesturesTest`, `OpenElsewhereTest`, and `viewerPage`/`viewerTitle`/
   `pageCount`/`neighbourTile` cases. **Every test runs on virtual time
   (`runTest`, a test dispatcher or an injected clock), and the HTTP double holds each read
   it is asked to hold from the start (`CannedHttp.holdPath`), so a late read from a closed
   grid or viewer cannot reach it after the test has moved on.** No `delay` stands in for a
   state; wait for the state or event checked ([tooling.md](../design/tooling.md#tests-and-time)).
   Run locally only these test classes (`./gradlew :app:testDebugUnitTest --tests '…'`)
   and the app's build when you need to see it; the full check runs in CI.

10. **Docs**: `android.md`'s "The app's structure" gains a "The viewer" bullet as built
    (the key, `GridsViewModel` on the activity, the logic, the pager, the shared element
    or fade, the back gesture, the bars, Open in another app and its `FileProvider`);
    `android-screens.md`'s "Left to the slices that build it" records what was found for
    the four points in the last acceptance check.

## Decisions made here

- Telephoto 0.19.0 (`zoomable-image-coil3`, `flick`) for zoom, tiled loading and the swipe
  down, over engawapg Zoomable 2.17.0 and writing it by hand (owner, 2026-12-13;
  [dependencies.md](../design/dependencies.md#android)).
- `coil-gif` 3.7.0 so an animated image loops (owner, 2026-12-13;
  [dependencies.md](../design/dependencies.md#android), the Images row).
- Android's back gesture on the viewer is drawn as swiping down is, shrinking into the
  tile on commit, not the app's page gesture (owner, 2026-12-13;
  [android-screens.md](../design/android-screens.md#touch)).

## State

Approved by the owner, 2026-12-13.

Planned 2026-12-13. Implementer (Opus) dispatched.

- 2026-12-13: steps 1 (dependencies; Coil resolves to 3.7.0), 3 (`ViewerLogic.kt`,
  `ItemViewer.states()`, `GridLogic.open`), 4 (`Gestures.kt`), 6's logic
  (`OpenElsewhere.kt`, over the core's `HttpClient` trait, which streams), 7 (strings) and
  8 (icons) built; `ViewerLogicTest`, `GesturesTest`, `OpenElsewhereTest` pass locally.
- Found: `FlickToDismiss` takes upward drags too and neither shrinks nor leaves `Up` to the
  details, so the swipe down is written by hand over `Gestures.kt`'s rules.
- Chosen: the viewer is an entry drawn as an `OverlayScene` over `Library` (a scene
  strategy of its own), so the grid stays composed under it: the tile's live bounds give
  the grow and shrink by hand (no `SharedTransitionLayout`), the grid shows behind a swipe
  down, and `onRemove` runs the shrink into the tile after the pop. The viewer handles back
  itself (`NavigationBackHandler`), since Navigation 3 enables back only for the scene
  under an overlay.
- `viewer_position` is a plain string of two text arguments, not a plural: a catalog
  plural's count is `%d`, which Android does not group ("1204"), and English needs no
  plural for "12 of 1,204".
- 2026-12-13: steps 2 (the `Viewer` key, `GridsViewModel` on the activity, opening from an
  item tile), 5 (`ViewerScreen.kt`, `ViewerViewModel.kt`, `ViewerScene.kt`) and 6's Compose
  side (the dialog, the chooser, the `FileProvider`) written; the app compiles and the
  viewer, grid and flow tests pass. Not yet run on the emulator.

- 2026-12-13: checked on the emulator (API 37) with a local server: opening from All and
  from search results, the grow and the shrink (into a tile scrolled into view), paging
  with neighbour thumbnails and Left/Right, double tap to full size and back, a zoomed drag
  only pans, the swipe down (returns short of a third, closes past it), the back gesture's
  shrink and its cancel, Escape, tap to hide the bars and the edge swipe bringing them back,
  a GIF looping, the can't-show, other-kind, failed (server stopped, then Try again) and
  gone (trashed while open, Next item) pages, a sound's `music_note` square, a video's
  thumbnail, Open in another app (dialog, chooser, the other app reading the file, a cached
  file offered at once), rotation and process death keeping the item and its zoom. Fixed
  from it: text on the black had no content colour; a sound's 404 thumbnail left a blank
  page; a quiet reload under the viewer made Next item skip an item (the grid now does not
  reload quietly while a viewer is open). `flick` dropped from the dependencies.

- 2026-12-15, orchestrator (finish-slice): step 2, CI green on 7e9930a (run 49170215770). Step 3, scope:
  every changed file is accounted for by the plan (`crates/hoard-gnome/src/strings.rs` is the strings
  generator's output; the `<queries>` manifest entry and `GridHolder.viewers` are fixes the emulator showed
  were needed). Step 4, docs compared: android.md, android-screens.md and dependencies.md describe the code
  as built (the hand-made grow and shrink, `flick` dropped, the `OverlayScene`). Step 1: the implementer's
  emulator checks are taken as evidence for what they saw; for "Not verified": pinch to 4x, mouse hover and
  Ctrl+wheel, Cancel during a fetch and the "No app" snackbar on screen, the one-second ring on screen,
  widths from 600 dp, any physical phone, the grow/shrink smoothness on a real device. Step 5, the
  independent review (Fable), is running.

- 2026-12-15: review (Fable) done: no high-severity defect; the findings below are R1-R15, with the
  implementer. Accepted departures: tests on `runBlocking` waiting for states and held reads under a
  hang bound (tooling.md's rule; no kotlinx-coroutines-test); the `<queries>` VIEW `*/*` entry; the
  hand-made grow and shrink. Dropped: the cropped thumbnail of a very wide picture is the server's
  2:1 crop by design (server.md, the pipeline), already noted in android-screens.md.

- 2026-12-15, implementer, review round: R1, R3-R6, R8-R15 fixed in code with tests where the
  rule is logic (`GesturesTest` `zoomLimit`/`idleHidesBars`/`EdgeSwipe`, `ViewerLogicTest`
  `imageFailure`/`pageCount`, `OpenElsewhereTest` name cap, short body, stale `.part`,
  `OpenInAnotherApp`, `TileSpotsTest`, `GridsViewModelTest` `closeAll`, `ViewerViewModelTest`
  close-before-release and following a new generation); R2's limit built (`zoomLimit` from the
  file's size in the window). The viewer, grid and flow tests pass locally. Emulator checks for R2
  and R7 still to run.

## Next step

The implementer fixes R1-R15 (review round), each with a test where the rule is logic, then reports.
Every test on states and held reads, no fixed waits; run only the viewer, grid and flow test classes
locally; stop Gradle and any emulator before returning.

- R1. With a mouse, the idle timer hides the bars (and with them the More menu) while the menu is open.
  The bars stay while a menu is open (`ViewerScreen.kt` ~288-294, 453-462, 514-516).
- R2. A small picture cannot reach the double tap's twice-the-fit: `ZoomSpec(maxZoomFactor = 4f)` is
  relative to full size and clamps it. The limit is the larger of four times full size and twice the
  fit (orchestrator's reading of the design's two rules; written into android-screens.md, Touch, Zoom).
  Check on the emulator with a picture narrower than a quarter of the window.
- R3. `GridsViewModel.startOver()` closes the viewer's holder under it; the viewer keeps a dead grid
  and `reveal` scrolls a holder nobody draws. The viewer follows `generation`: on a new one it takes the
  new holder (attach/release) and opens a new `ItemViewer` at its current position.
- R4. `Gone` on an empty grid: `pageCount` is 0 and the screen is black. A `Gone` (or any state with no
  count yet) has at least one page, which draws the gone page with Back to the grid. Test `pageCount`
  with `count = 0`.
- R5. `safeFileName` caps at 120 UTF-16 chars: a long non-ASCII name exceeds 255 bytes with `.part`
  and fails as `NoAnswer`; a long name loses its extension. Cap by UTF-8 bytes (room for `.part`),
  keeping the extension. Test.
- R6. A body that ends early is renamed and offered as whole. Give `fetch` the expected size; a short
  body is a failure (partial deleted) and is not renamed. Test, with a wrong-size target refetched and
  `ENOSPC` through `fetch`.
- R7. Check on the emulator that hidden bars stay hidden across a rotation (`seenVisible` may read
  the new window's first insets as an edge swipe); fix if not.
- R8. `closeAll()` resets neither `library` nor `seen`, so after the activity-scoped model outlives a
  revoked-then-repaired library, its first `follow` calls `startOver()` on grids just made. Reset both
  in `closeAll()`, fix its comment; test in `GridsViewModelTest`.
- R9. The sound's square is 280 dp wide (at most the window's width less margins) with 16 dp corners,
  per android-screens.md "Sound" (`KindSquare`).
- R10. `build.gradle.kts`'s Telephoto comment still names the swipe down; `flick` is gone.
- R11. `ViewerViewModel` passes `key.position` (an item position) as `holder(...)`'s tile-space
  `startPosition`; pass what the holder expects (or 0 and let the viewer's reveal do it).
- R12. `cancelFetch` race: the cancelled job's `finally { fetching = null }` can clear a newer fetch's
  dialog; guard by the job's identity. Add a `ViewerViewModel` test (or move the rule into testable
  logic) for the cache hit, the one-fetch-at-a-time guard, cancel and the outcome, and that `onCleared`
  closes the viewer before `release`.
- R13. `TileSpots.thumbnails` is never pruned: drop a tile's entry when it leaves composition (or keep
  a small bounded map).
- R14. A `.part` left by a killed process stays: a fetch deletes stale `.part` files in its item's
  directory before starting.
- R15. `failureOf` maps every `ImageDecoder.DecodeException` to "no decoder": a source that is
  incomplete (`SOURCE_INCOMPLETE`) is a fetch failure (Couldn't load, Try again); unknown throwables are
  fetch failures too; only a decoder that cannot read the format is the can't-show page.
