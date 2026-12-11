# Slice: android-grid

- Track: android-library, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) ("The top level",
  "Tiles", "Reloading and new items", "A grid's states", "Opening the app"),
  [android.md](../design/android.md) ("The app's structure", "The HTTP trait in Kotlin"),
  [interaction.md](../design/interaction.md) ("Grids", "A library that changes",
  "Waiting, nothing, and trouble", "A grid"), [core.md](../design/core.md) (the grid
  view-model), [dependencies.md](../design/dependencies.md) (Coil),
  [decision 0057](../decisions/0057-an-item-appears-once-its-thumbnails-are-made.md)
- Issues taken: #38
- Model: medium. The hardest decision left is how the frame's layout carries a grid
  that draws under the status bar while the search bar slides away, which the plan
  fixes; the rest follows the frame's patterns and the core's grid as it stands.

## Goal

All and the Inbox are grids of the core's `GridModel`: tiles with thumbnails and badges
at the four sizes' columns, pull to reload, the New items pill, every state of the two
places, and the place and position last shown restored.

## Acceptance checks

- [ ] `gridColumns` gives the table of android-screens.md "Tiles" for all sixteen
  cells (widths 360, 412, 812, 920 dp × the four sizes), in a JVM test.
- [ ] On the emulator, against a library holding pictures, videos, a sound and a
  several-page item, All shows a grid of square tiles at the medium size (four columns
  at 411 dp), each with its thumbnail fitted whole in a tinted well, badges bottom start
  (`play_arrow` and length, `music_note` and length, `content_copy` and count, `gif`).
  Screenshot.
- [ ] An item whose thumbnail answers 404 shows its kind's icon in the well, and the
  app does not ask for that thumbnail again for the life of the process, reloads
  included (a JVM test of the record of 404s; the emulator's log of requests shows one
  request). Any other failure shows `broken_image` and is asked for again at the next
  reload.
- [ ] Thumbnails load through Coil 3.7.0 over the app's one `OkHttpClient`, with the
  headers the core gives, the 256 px request for a tile up to 256 px and the 512 px one
  above (a JVM test of the choice).
- [ ] The Inbox is the same grid of the Inbox, and switching between All and the Inbox
  keeps each one's scroll position; tapping the place already shown scrolls it to the
  top.
- [ ] Scrolling the grid down slides the search bar up out of view; scrolling up brings
  it back wherever the grid is. The navigation bar or rail stays. The grid draws under
  the status bar and, in a wide window, the gesture bar, with its first and last rows
  inset so nothing is hidden. Screenshots at 411 dp and with `wm size 2400x1080`.
- [ ] Pulling down at the top reloads (the `PullToRefreshBox` indicator shows while the
  core's `GridState.refreshing` is true). A reload that fails keeps the grid and shows
  the snackbar "Couldn’t refresh. <reason>." (emulator, the server stopped after the
  grid loaded: the banner shows too).
- [ ] `GridState.refreshing` is true from `reload()` until the reads it started have
  answered or one has failed, in the core's grid tests (`cargo test -p hoard-core
  grid`), and in no other case.
- [ ] When `may_have_changed` is set and the grid is at its top, the grid reloads
  quietly; scrolled down, the "New items" pill (`arrow_upward`, filled, fully rounded,
  40 dp) shows over the top of the grid, centred; a tap reloads and goes to the top; it
  leaves when the flag clears or the place is left. Scrolling back to the top while it
  shows reloads and the pill goes. A JVM test of the rule; on the emulator, an upload
  from `hoard-dev` while scrolled down shows the pill. Screenshot.
- [ ] Every state of All and the Inbox shows as android-screens.md "A grid's states"
  says, decided by `gridPage` in a JVM test: no page during the first second of a
  count, then a progress ring; empty wells at the grid's full size once the count is
  known; Empty library ("Nothing here yet", "Add files to this library from a computer
  that runs Hoard", `image`); Empty Inbox; Couldn't load with the reason and Try again
  only where trying again can help; and the frame's pages (Can't reach, the local
  network, No longer paired, Couldn't open) in its place, as before. Screenshots of
  Loading, Empty library, Empty Inbox and Couldn't load.
- [ ] The frame's banner/Can't reach choice is decided by whether the shown grid has
  shown anything (Ready or Empty at least once since it was made), not by
  `answeredSinceShown`, for All and the Inbox (`FrameTest`). Collections and Tags keep
  `answeredSinceShown` until `android-places`.
- [ ] Reopening the app (process killed: `adb shell am kill` after `HOME`) shows the
  place last shown at the position last shown; switching library opens it where it was
  left. JVM test of the place mapping; emulator check.
- [ ] TalkBack's text for a tile is its title (else file name, else "Untitled"), then
  kind and length for what is not a still image (JVM test of the parts; strings from
  the catalog).
- [ ] #38: `OkHttpHttpClient` runs its blocking work on its own budget,
  `Dispatchers.IO.limitedParallelism(64)`, so a `send` completes while every thread of
  `Dispatchers.IO` itself is held (a JVM test with a local `ServerSocket`, waiting on
  latches, no fixed wait). The contract suite still passes (`testHttpTestingUnitTest`).
- [ ] No test waits a fixed time (decision 0056).
- [ ] CI is green on the slice's last commit.

## Out of scope

- The view options button, the sort sheet or card, the tile size setting and the
  scroll handle: `android-view-options`. This slice draws every tile at medium and has
  the four sizes only in `TileSize` and `gridColumns`.
- Collections and Tags, folder tiles, a place's top bar, each place's own back stack,
  and back from the top of the Inbox to All: `android-places`.
- Search: `android-search`. The search bar stays inert, as the frame left it.
- Opening an item (a tap does nothing yet) and the tile growing into the viewer:
  `android-viewer`.
- Closing the event stream in the background: issue #187, `backlog-android`.
- Clearing a forgotten library's cached thumbnails from Coil's disk cache: filed as an
  issue in this slice if the implementer confirms they stay.

## Plan

Follow the frame's pattern (android.md "The app's structure"): logic with no Android
types in plain Kotlin files tested on the host's JVM, a `ViewModel` holding it, and
composables that only draw. Tests that need the core run over the real core with
`CannedHttp` (`test/.../testing/Doubles.kt`), as `PairingTest` and `FrameTest` do.
**No test waits a fixed time** (decision 0056; tooling.md "Tests and time"): wait for
the Flow's next state, a latch or a `CompletableDeferred`; a time appears only as a
generous bound (`withTimeout`) that turns a hang into a failure. The one-second delay
before the ring is code that waits: give it a clock or test it with
`kotlinx-coroutines-test`'s virtual time (`runTest`, `advanceTimeBy`).

**Run nothing workspace-wide here**: no `cargo xtask check`, no `cargo test
--workspace`, no `cargo clippy --workspace`. Run `cargo test -p hoard-core grid`,
`cargo clippy -p hoard-core --all-targets`, `cargo fmt`, the app's JVM tests
(`./gradlew :app:testDebugUnitTest --tests 'dev.beaw.hoard.ui.grid.*'` and the ones you
touch), `cargo xtask strings`, and `./gradlew assembleDebug -Pabis=arm64-v8a,x86_64` for
the emulator. The full check runs in CI on push.

1. **Core: `GridState.refreshing`** (`crates/hoard-core/src/grid/records.rs`,
   `data.rs`, `mod.rs`). A `pub refreshing: bool` on `GridState`: "A reload asked for
   by `reload()` is under way: true from that call until the reads it started have all
   answered, or one has failed." Set in `Data::reload` (the path `GridModel::reload` and
   `Inner::reload` take), cleared in `derive` once `settled()` or `failure` is set, and
   cleared by `begin_generation` from any other cause (an order, a search). Tests in
   `grid/data/tests.rs` beside the reload tests: set by reload, cleared on the answers,
   cleared on a failed read with `Failed` status, never set by `set_order`. Note it
   where core.md or interaction.md lists the grid's state.
2. **Dependencies.** `io.coil-kt.coil3:coil-compose:3.7.0` and
   `io.coil-kt.coil3:coil-network-okhttp:3.7.0` in `android/app/build.gradle.kts`.
   `HoardApplication` implements `coil3.SingletonImageLoader.Factory`:
   `ImageLoader.Builder(context).components { add(OkHttpNetworkFetcherFactory(callFactory
   = { okHttp })) }.build()`, Coil's default memory and disk caches. AboutLibraries
   picks the new libraries up by itself; check `OpenSourceLicences` lists Coil.
3. **#38** (`http/OkHttpHttpClient.kt`). `Exchange.blocking` runs on a dispatcher the
   client is given, `blocking: CoroutineDispatcher = Dispatchers.IO.limitedParallelism(64)`
   (a view of `Dispatchers.IO` whose threads do not count against its own 64), through
   `asExecutor()`. Test `test/.../http/ReadBudgetTest.kt`: hold all 64 of
   `Dispatchers.IO`'s threads on a latch, then `send` a GET to a `ServerSocket` on
   127.0.0.1 that answers a canned 200; it completes. Release the latch in `finally`.
   Update android.md "The HTTP trait in Kotlin" (its "Blocking work" bullet).
4. **Tiles' rules** (`ui/grid/Tiles.kt`, no Android types; `TilesTest`):
   - `enum class TileSize(val dp: Int) { Small(90), Medium(120), Large(180), ExtraLarge(240) }`.
   - `fun gridColumns(widthDp: Float, size: TileSize): Int` = ⌈(W + 3) / (S + 3)⌉, at
     least 1; and `class MostSizeCells(size: TileSize) : GridCells` (`ui/grid/`, a
     Compose type, so not in `Tiles.kt`) that shares the width evenly with 3 dp gaps.
   - `fun thumbnailRequest(thumbnails: Thumbnails, tilePx: Int): HttpRequest` = `small`
     up to 256 px, `large` above.
   - `sealed interface TileBadge { Video(lengthMs); Sound(lengthMs); Pages(count);
     Animation }` and `fun badgeOf(item: GridItem): TileBadge?`: `Video` and `Audio`
     with a duration, `Animation`, several pages (`page_count > 1`), else none.
   - `fun lengthText(ms: ULong): String`: `0:05`, `12:34`, `1:02:03`.
   - `fun kindIcon(kind: ItemKind)`: an enum the composable maps to `image`, `videocam`,
     `music_note`, `draft`.
   - `class MissingThumbnails`: a thread-safe set of thumbnail URLs that answered 404,
     one per process (held by `HoardApplication`), never cleared; and the failures
     other than 404, cleared at each reload of the grid that saw them.
5. **The grid's state** (`ui/grid/GridLogic.kt`, no Android types; `GridLogicTest`):
   - `GridModel.states(): Flow<GridState>` in `flows/Flows.kt`, as the others.
   - `class GridLogic(core: HoardCore, place: Place)`: makes the model with
     `core.grid(place, utcOffsetMinutes, TextUnits.UTF16)` (offset from
     `java.time.ZoneId.systemDefault()`), exposes `states()`, `tiles(first, count)`,
     `show(first, count)`, `reload()`, `refresh()` (a reload the user asked for, whose
     failure is reported once as `RefreshFailed(reason)` on a `Flow` of one-off
     reports), and `close()`, which unwatches and calls the model's `close()`.
     `shownSomething`: true once the state was `Ready` or `Empty` since the model was
     made.
   - `fun newItemsAction(mayHaveChanged: Boolean, atTop: Boolean, viewerOpen = false):
     NewItems` = `ReloadQuietly` at the top, `ShowPill` scrolled down, `None` without
     the flag. Reload quietly once per flag: the next quiet reload waits for a state
     without the flag (the states queued before the reload still carry it).
   - `sealed interface GridPage { Blank; Ring; Grid; EmptyLibrary; EmptyInbox;
     CouldntLoad(reason: GridFailure, canRetry: Boolean) }` and `fun gridPage(state,
     place, countSlow: Boolean, shownSomething: Boolean): GridPage`: `Loading` with no
     count is `Blank` until `countSlow` (a second), then `Ring`; a known count is
     `Grid`; `Empty` is by place; `Failed` with nothing shown is `CouldntLoad`, and
     with something shown stays `Grid` (or the empty page shown). The frame's
     connection pages win over all of these, as now.
   - `fun reasonOf(failure: GridFailure)`: the catalog key for each reason.
6. **Holding the grids** (`ui/grid/GridsViewModel.kt`). One `ViewModel` on the
   `Library` entry holding a `GridLogic` per place shown (All, Inbox), for the library
   shown: on a switch it closes them all and makes new ones; `onCleared` closes them.
7. **The frame** (`ui/library/LibraryFrame.kt`, `Frame.kt`):
   - The tab starts at the place last shown (`shell.lastShown()`: `All`→All, `Inbox`→Inbox,
     `Collections` and `Collection`→Collections, `Tags` and `Tag`→Tags, `Trash`→All;
     a pure function in `Frame.kt`), keyed by the library, so a switch opens the
     library where it was left. The grid scrolls to `position` once its count is known,
     once.
   - `keepLastShown(place, firstVisibleItemIndex)` when the tab changes and at
     `ON_STOP`.
   - Each tab's content sits in a `SaveableStateProvider(tab)` of a
     `rememberSaveableStateHolder()`, so each keeps its `LazyGridState`. Tapping the
     chosen tab animates its grid to the top.
   - `framePage` takes `shownSomething` of the shown grid in place of
     `connectedSinceShown` for All and the Inbox; Collections and Tags keep
     `answeredSinceShown`. Update `FrameTest`.
   - **Layout.** The grid fills the frame's area under the status bar (only the
     horizontal insets, and in the rail layout the bottom one, padded around it); its
     `contentPadding` puts the first row under the status bar, the search bar and the
     banner while they show, and the last row above the gesture bar. The search bar,
     unchanged in drawing, sits over it at the top with the status bar's inset, and a
     `NestedScrollConnection` on the grid moves it: up by what the grid scrolls down,
     down at once by what it scrolls up, between 0 and its full height (the bar, its
     16 dp margins and the status bar). The banner and the pill move with it. The
     status pages stay where the frame draws them now, under the bar.
8. **The grid** (`ui/grid/Grid.kt`): `PullToRefreshBox(isRefreshing =
   state.refreshing)` around a `LazyVerticalGrid(MostSizeCells(Medium))` of
   `item_count + children_count` positions (children are 0 for All and the Inbox),
   3 dp gaps, no side margins. It calls `show(first, count)` for the visible range as it
   changes (`snapshotFlow` over `layoutInfo`), and reads `tiles(first, count)` again
   when `tiles_version` rises. A tile: `Waiting` is the empty well; an item is the well
   (`surfaceContainerHigh`, 4 dp corners) with Coil's `AsyncImage` fitted whole
   (`ContentScale.Fit`), the request built from the core's `HttpRequest` (URL, and each
   header through `httpHeaders(NetworkHeaders)`), or the kind's icon when it has no
   thumbnail or its URL is in `MissingThumbnails`, `broken_image` on another failure;
   the badge bottom start (a dark translucent pill, white 16 dp icon and
   `labelSmall`); `Modifier.semantics { contentDescription = … }` from the catalog. A
   tap does nothing. The New items pill and the snackbar for `RefreshFailed` (the
   frame's `SnackbarHost`) are drawn here or in the frame.
9. **Strings** (`strings/catalog.toml`, then `cargo xtask strings`). Track
   `gnome-library` has added keys of the same meaning on its branch; use the same keys
   and the same text so the later merge keeps one entry with both notes:
   `grid_could_not_load` "Couldn't load this place" (label), `grid_no_answer` "The
   library did not answer", `grid_gone` "This place is no longer in the library",
   `grid_not_allowed` "This library does not let you see this place",
   `grid_device_revoked` "This device is no longer allowed in this library",
   `grid_saved_query_wrong` "This collection's search can no longer be read",
   `grid_failed` "The library could not show this place", `grid_nothing_here_yet`
   "Nothing here yet" (label), `grid_empty_inbox` "Nothing in the Inbox" (label),
   `grid_empty_inbox_body` "New items arrive here", `new_items` "New items" (label).
   Android's own: `grid_add_from_computer` "Add files to this library from a computer
   that runs Hoard"; `couldnt_refresh` (arg `reason`) "Couldn’t refresh. {reason}.";
   `tile_untitled` "Untitled"; `tile_video` (`title`, `length`) "{title}, video,
   {length}"; `tile_sound` "{title}, sound, {length}"; `tile_animation` "{title},
   animation"; `tile_pages` (`title`, `count`) one "{title}, one page" / other "{title},
   {count} pages". Follow the catalog's apostrophe and note conventions where they
   differ from these.
10. **Icons**: `image`, `broken_image`, `videocam`, `music_note`, `draft`,
    `play_arrow`, `gif`, `arrow_upward` (and `content_copy`, `warning`, present), copied
    as dependencies.md "Icons" says.
11. **Docs**: android.md "The app's structure" gains the grid (`ui/grid/`, the
    layout, `MissingThumbnails`, the image loader), and its frame paragraph drops
    "until `android-grid`"; android-screens.md only where something was found that it
    does not say.

## Decisions made here

- Coil 3.7.0 (`coil-compose`, `coil-network-okhttp`) over 3.6.3 and over no library
  (owner, 2026-12-11): [dependencies.md](../design/dependencies.md#android).
- Issue #38 is taken: the HTTP client's blocking work gets its own budget of threads
  (owner, 2026-12-11): [android.md](../design/android.md#the-http-trait-in-kotlin).
  #187 is not taken.
- `GridState.refreshing` is added to the core so a pull to reload knows when it has
  ended (in this plan, for the owner's approval).

## State

Approved by the owner, 2026-12-11.

Built, and the thirteen review findings fixed (2026-12-11): the place kept before a
switch or Pair with another library, on a serial IO queue; a refresh running from the
call; one `okHttp` client without a proxy shared by the core and Coil; the new-items rule
run on every state in `GridHolder`; the bar reset on scrolls to the top and on the page's
kind; the pull indicator only for the user's refresh; unwatch guarded against a closed
model; the ring's second restarted per count; thumbnail failures kept in the holder;
`speechOf` for the description. The JVM tests pass and `assembleDebug` builds. Nothing is
checked on the emulator.

Checks by the orchestrator (2026-12-11), on the emulator (`hoard-api37`) against a
scratch library of 66 items (60 pictures, two videos, a sound, a GIF, a text file, a
three-page item) and an empty second library, through a logging proxy:

- Before the fixes, at adc5e41: each 404 thumbnail (the sound, the text file) asked
  for once from a cold start and not again after a pull to reload and scrolling;
  reopening after `am kill` on the Inbox at the item it was left at; CI passed (run
  48865102393).
- After the fixes, at the build of the head: the grid at four columns at 411 dp and
  seven beside the rail at 2400x1080, badges, kind icons; the bar sliding away and
  back; the last row above the gesture bar; tapping the shown place goes to the top
  with the bar back; the pill on an item added from elsewhere while scrolled down, its
  tap reloading and going to the top; Empty library and Empty Inbox in the second
  library; switching libraries both ways reopens each where it was left; Couldn't load
  with "The library did not answer" and Try again (grid reads dropped by the proxy);
  the ring while the count is slow; empty wells while thumbnails are slow; with the
  server stopped, the banner and "Couldn’t refresh. The library did not answer.".
- Found there and fixed by the orchestrator: with the bar slid away the pill rode up
  under the status bar, which took its taps; it now stays below the status bar.
- The review (Opus) ran once; its thirteen findings were fixed by the implementer
  (583e65b) and are not reviewed again. Its fourteenth is issue #213.
- Not seen on the emulator: the pull indicator staying away from a quiet reload (its
  logic is tested), the request log after the fixes, TalkBack itself.

## Next step

Close out: CI on the head, the roadmap tick, the close commit.
