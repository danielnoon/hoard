# Slice: android-grid-fixes

- Track: android-library, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) ("Collections and
  Tags", "Tiles", "A grid's states"), [android.md](../design/android.md) ("The app's
  structure", the build), [decision 0059](../decisions/0059-android-folder-tiles-are-the-item-tiles-square.md)
- Issues taken: none
- Model: medium. The hardest decision left to the implementer is the lazy grid's index
  mapping with a filler after the folder tiles; the plan fixes the mapping as pure
  functions, and the rest follows `android-places`' code.

## Goal

The three things the owner found on the phone on 2026-12-11 are fixed: folder tiles are
the item tiles' square, a place's grid that failed is made again once the library is
paired again, and the build the owner runs scrolls at the phone's frame rate.

## Acceptance checks

- [ ] Folder tiles are lazy items of the one `LazyVerticalGrid`, in the item tiles'
  columns (`MostSizeCells(TILE_SIZE)`), with the 3 dp gaps and no side margins, at the
  top levels of Collections and Tags and inside a place. When the folder tiles do not
  fill their last row, one filler item spanning the rest of that row follows them, so the
  items begin on a new row; it draws nothing and takes no touch. `folderColumns`,
  `folderRows`, `FOLDER_MAX_DP`, `FOLDER_GAP_DP`, `FOLDER_MARGIN_DP` and `FolderRow` are
  gone.
- [ ] A folder tile has the item tiles' 4 dp corners on the tinted well, and holds the
  icon, the name on one line with an ellipsis, and "86 items" beneath. On a tile 100 dp or
  wider: icon 32 dp, name `bodyLarge`, count `bodySmall`, 8 dp padding. Under 100 dp:
  icon 24 dp, name `labelLarge`, count `labelSmall`, 4 dp padding. Nothing is clipped at
  Small (five columns on a 411 dp phone), as a screenshot shows. `folderStyle(tileDp)` is
  pure and tested at 99 and 100.
- [ ] `lazyToPosition`, `positionToLazy` and `positionsShown` take the columns of the
  item grid and account for the filler. `FolderTilesTest` covers: no children; children
  that fill their last row (no filler); children that do not (a filler); the filler
  itself as the first or last index in view; and a column change keeping the tile in
  view (`GridHolder.settle`).
- [ ] Screenshots: Anatomy at 411 dp and at 2400x1080, Collections' top level at 411 dp,
  and Anatomy at Small. Columns change from tile size, not from a folder rule. Until
  `android-view-options` there is no tile size option, so the Small screenshot comes
  from a build with `TILE_SIZE` changed by hand, which is not committed.
- [ ] A place's grid that failed because the device was refused is made again when the
  library is paired again. When the shown library's connection leaves `Ended` (for any
  reason) for `Connecting` or `Connected`, `GridsViewModel` closes all its grids, as a
  switch to another library does, and the pages make new ones. `connectionStartsOver(previous,
  now)` is pure and tested with every pair of connection kinds, and `GridsViewModel`
  gets a `startOver()` that does what `closeAll` does but keeps the library. On the
  emulator: revoke the device on the server while All is shown, pair again, and All
  loads without restarting the app.
- [ ] A build type `profile` in `app/build.gradle.kts`: from `release`, not debuggable,
  not minified, signed with the debug key, the same application id. It installs over a
  debug build and keeps its data. android.md says it is the build for running on a
  phone and judging speed, and that a debug build is never used for judging speed.
  `assembleProfile` builds.
- [ ] Scrolling All in the `profile` build on the owner's phone: under 1% janky frames in
  `dumpsys gfxinfo` over about 15 seconds of flings and drags. Measured by the
  orchestrator with the owner, as on 2026-12-11 (0.49% at 120 Hz with the
  `android-places` code; 7.9% in the debug build).
- [ ] No test waits a fixed time (decision 0056).
- [ ] CI is green on the slice's last commit.

## Out of scope

- The tile size option: `android-view-options`.
- Status pages that can't be pulled to reload: #216.
- Recomposing fewer tiles when the window of tiles in view moves, and moving the core's
  `tiles()` call off the main thread. The `profile` build meets the check without them;
  file an issue if the review or the measurement finds a need.
- A minified release build and its keep rules: `android-release-build` (#12).

## Plan

Follow `android-places`' code. **No test waits a fixed time.** **Run nothing
workspace-wide**: named JVM test classes (`./gradlew :app:testHttpTestingUnitTest --tests
'<class>'`), and at the end one `./gradlew :app:assembleDebug -Pabis=arm64-v8a,x86_64` and
one `./gradlew :app:assembleProfile`. No emulator, no device.

1. **Mapping** (`ui/grid/Tiles.kt`, `FolderTilesTest`): `fillerAfter(children, columns)`
   (0 or 1), and `lazyToPosition(index, children, columns)`,
   `positionToLazy(position, children, columns)` and `positionsShown(first, last,
   children, columns)`, rewritten for one lazy item for each folder tile, then the filler,
   then the items. The filler's index maps to the first item's position. Remove
   `folderColumns` and `folderRows`.
2. **Grid** (`ui/grid/Grid.kt`): `items(children)` for the folder tiles, one
   `item(span = { GridItemSpan(maxLineSpan - children % maxLineSpan) })` filler when
   `fillerAfter` is 1, then the items. `columns` (already `gridColumns(maxWidth,
   TILE_SIZE)`) drives the mapping and `settle`. `FolderTile` per step 3.
3. **Folder tile**: `folderStyle(tileDp: Int): FolderStyle` (icon dp, name and count
   styles as an enum or the text style tokens, padding) in `Tiles.kt`, tested. The
   composable reads it from the tile's width in dp.
4. **Holder** (`GridsViewModel.kt`): `settle(children, columns)` and `firstPosition` on
   the item columns. Add `startOver()`.
5. **Starting over** (`ui/library/Frame.kt` or `LibraryFrameLogic`): the pure
   `connectionStartsOver(previous: ShellConnection, now: ShellConnection): Boolean`, true
   from `Ended` to `Connecting` or `Connected`. `LibraryFrame` watches the shown library's
   connection and calls `grids.startOver()` when it is true. Tests in
   `LibraryFrameLogicTest` or `FrameTest`.
6. **Build type** (`app/build.gradle.kts`): `create("profile") { initWith(getByName("release"));
   signingConfig = signingConfigs.getByName("debug"); isDebuggable = false;
   isMinifyEnabled = false }`. The variant code already gives each variant its core and
   bindings. Check that `testBuildType` and the `httpTesting` variant are untouched.
7. **Docs**: android.md (the folder tiles in the grid, the filler, starting over after
   pairing again, the `profile` build); android-screens.md "Collections and Tags" (the
   folder tile's two styles by width).

## Decisions made here

- Folder tiles are the item tiles' square, as on GNOME (owner, 2026-12-11): decision
  0059, android-screens.md "Collections and Tags", landed in #217.
- The three fixes are one slice before `android-view-options`, and `android-search`
  becomes a track of its own (owner, 2026-12-11): ROADMAP.md, in #217.
- Speed is judged in a non-debug build on the owner's phone (owner's measurement with the
  orchestrator, 2026-12-11).

## State

Steps 1 to 7 built: mapping, grid, folder tile style, holder, starting over, `profile`
build type, docs. Tests of `FolderTilesTest`, `FrameTest`, `LibraryFrameLogicTest`,
`GridLogicTest` and `TilesTest` pass; `assembleDebug` and `assembleProfile` build. The
screenshots and the device and measurement checks are the orchestrator's.

Checks by the orchestrator (2026-12-11, emulator, debug build of ffa3e2f):
- Anatomy at 411 dp (four columns: three folder tiles, the filler, items on a new row), at
  2400x1080 (six columns), and at Small from a build with `TILE_SIZE` changed by hand, not
  committed (five columns, compact style, nothing clipped). Collections' top level at
  411 dp. Screenshots taken.
- Re-pairing: device 2 revoked on the server while All was shown, then "This device is no
  longer paired". A pairing link opened with `am start` and paired again, and All loaded
  without a restart. That passed once, but see finding 1 below.
- Owner's phone, `profile` build of ffa3e2f: 0.18% janky frames over 2,249 frames (p95
  8 ms, p99 11 ms at 120 Hz). The owner says it is smooth.
- CI green on ffa3e2f.
- Review (Opus, one pass) done. All its findings are being fixed in this round, and the
  fixes are not reviewed again.

## Next step

The implementer fixes these review findings, each with a JVM test where the logic allows
one, and runs only aimed tests and `:app:assembleDebug -Pabis=arm64-v8a,x86_64` and
`:app:assembleProfile`. No workspace-wide build, no fixed waits, no emulator or device.

1. **Starting over must survive the frame leaving composition.** "Pair again" pushes the
   scanner or Pair with a link over `Library`, so `LibraryFrame` leaves composition and
   its plain-`remember` `previousConnection` and `generation` are lost. `GridsViewModel`
   survives, because `afterPairing` keeps the `Library` key. During `core.pair` the shell
   starts over to `Connecting`, usually before the frame comes back, so on re-entry the
   frame never sees `Ended` change, and the old failed holders are handed back. Move the
   last connection seen and the generation into `GridsViewModel`, for example
   `grids.follow(libraryId, connection)`, which compares against the stored value and
   calls `startOver()`, with `generation` as observable VM state that the frame keys its
   `remember`s on. Test it on the JVM, including a `follow` that only ever sees
   `Connecting` after `Ended` was seen earlier.
2. **`startOver()` must keep `kept`.** `closeAll` empties `kept`, and the `retain` effect
   (keyed on library and stack places) does not run again, so a later `release` closes a
   grid that is still on a stack. `startOver` closes the holders and leaves `kept` as it
   is (or `retain` is keyed on the generation as well). Test it.
3. **Reopen at the position the user was at.** After a start over, `holderOf(start.place)`
   passes the app-launch `start.position` again. Pass each old holder's `firstPosition()`
   through `startOver` to the new holder of the same place.
4. **Holders closed while drawn.** `startOver()` closes holders that pages still draw
   (`attached > 0`) until the recomposition on the generation. `GridLogic` guards `closed`,
   so the window blanks for a frame at most. Accept that and say so in the KDoc of
   `startOver` and of `GridHolder.attached`.
5. **Docs and comments.** android.md "The app's structure" to match fix 1.
   `build.gradle.kts` cites `android.md, "The build"`, which doesn't exist: name the
   real heading, or add a short "The build" part there. Fix the `FOLDER_LARGE_DP` KDoc:
   it is the narrowest width that gets the large style.
6. **Tests.** `connectionStartsOver`: list the true pairs explicitly (`Ended` to
   `Connecting` or `Connected`) instead of recomputing them. Column changes where the
   filler appears or moves: 6 children going from 3 to 4 columns, and a first visible
   index past the filler at both counts.

Update State, and commit with a message naming the slice.
