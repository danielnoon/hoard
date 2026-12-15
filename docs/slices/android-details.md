# Slice: android-details

- Track: android-viewer, milestone M2
- Design areas: [android-screens.md, "Details"](../design/android-screens.md#details) and
  "Touch" (swipe up, a swipe down with the sheet open), "The viewer with a mouse" (`I`),
  "What changes with width" (the sheet, the pane), "Back" (the first back closes the sheet);
  [interaction.md, "Viewer and details"](../design/interaction.md#viewer-and-details);
  [android.md, "The app's structure"](../design/android.md#the-apps-structure) ("The
  viewer"); [core.md](../design/core.md) (`ViewerState.details`, `Details`)
- Issues taken: none
- Model: medium. The work follows the viewer's established patterns and the core's ready
  `Details`; the hardest decision left is fitting the non-modal sheet's stops (half way,
  full, closed; none half way under 480 dp high) with the media fitted above it and the
  viewer's own gestures, which the design and this plan settle in rules a test can hold.

## Goal

The viewer shows an item's details as the design says: a sheet that is not modal under
840 dp wide, a 360 dp pane at the end from 840 dp, opened by the Details button, a swipe up
or `I`, remembered across items and visits, and each tag or collection chip opens that
place as a full-window page over the viewer, from which back returns to the item.

## Acceptance checks

- [ ] The title bar has Details (`info`, "Details") between the title and More; it opens and
      closes the details (emulator).
- [ ] Under 840 dp wide the details are a bottom sheet that does not dim or block the media:
      it opens half way up the window with the media fitted into what is left above it and
      the title bar still there; dragged up it stops under the status bar and its contents
      scroll; dragged down from half way, or back, the Details button or a swipe down on the
      media close it; swiping the media sideways changes item with it open; it is 640 dp
      wide at most, centred (emulator, phone upright and a 700 dp window).
- [ ] In a window under 480 dp high and under 840 dp wide the sheet has no half-way stop: it
      opens to its full height (emulator, phone on its side at under 840 dp, or a resized
      window).
- [ ] From 840 dp wide the details are a pane at the end, 360 dp wide, on the surface
      container colour with rounded start corners, the media fitted beside it, with no bar
      of its own; the title bar (and the previous and next buttons) cover only the media's
      side (emulator, landscape over 840 dp or a resized window; screenshot).
- [ ] A swipe up on the media (a drag that starts upwards, the first 8 dp deciding) opens
      the details; while zoomed in it only pans; a drag on the sheet moves the sheet
      (emulator; JVM test of the gesture rule's use).
- [ ] With the sheet open, the first back closes the sheet and the second leaves the viewer;
      `I` toggles the details with a keyboard (emulator).
- [ ] The contents, scrolling as one: the title in the title style and the description, a
      part the item lacks left out; Tags as `AssistChip`s with `sell` and the name;
      Collections with `folder` (or `filter_alt` for a smart one) and the path as
      "Reference › Anatomy"; Fields as a `ListItem` each, the name at the start and the
      value at the end: Rating as five stars filled up to the rating, Source, Created,
      Added as "2 Dec 2026, Daniel", the custom fields by their names and types; File:
      Kind ("Image, PNG"), Size ("2480 × 3508, 2.4 MB"), Length for a video or a sound,
      and Pages, Versions, Attachments with how many when the item has more than one; a
      section with nothing in it left out, heading and all; the File section always there
      (JVM test of the rows built from the core's `Details`; emulator screenshot).
- [ ] A long press on a chip, or a pointer resting on it, shows the tag's or collection's
      whole path; a long press on a field's value copies it; a web address opens in the
      browser (emulator).
- [ ] The title shows at once from the grid; the rest is loaded with the item; a wait of more
      than a second shows a ring in its place; a failure shows "Couldn’t load the details"
      with a text button "Try again" that reads it again (JVM test of the section state on
      virtual time; emulator for the failure with the server stopped).
- [ ] Whether the details are open is remembered from item to item and from one visit to
      the next, in Android's own preferences (JVM test of the store; emulator across a
      close and reopen).
- [ ] A tag or collection chip opens that place as a full-window page over the viewer: its
      bar (back, the name, the parent's name beneath), view options, its grid and folder
      tiles; no navigation bar or rail. A tile there opens another viewer over it; a folder
      tile opens the next place over it. Back steps back through them to the item the chip
      was followed from (emulator).
- [ ] Turning the phone or resizing keeps the details open or closed, and crossing 840 dp
      turns the sheet into the pane and back (emulator).
- [ ] The JVM tests named in the plan pass in CI on states, gates and held reads, with no
      fixed waits; the `android` job passes on the slice's last code commit.
- [ ] `android.md`'s "The viewer" describes the details and the place over the viewer as
      built; `android-screens.md`'s "Left to the slices that build it" records what was
      found for the sheet that is not modal.

## Out of scope

- Editing anything in the details (M4).
- Searching from a place opened over the viewer: its bar has no search button in M2
  (an issue is filed at close if wanted).
- Playback's own items in the details beyond Length (`android-playback`).
- Pausing what plays when a chip is followed (`android-background-playback`, with
  playback).

## Plan

Follow the viewer's patterns (`ui/viewer/`): rules with no Android types in their own file
with a JVM test, Compose apart, strings from `strings/catalog.toml` (reuse `details_*` keys
already on `main` from `gnome-viewer` when they are there, else add them with the same
names and text; take `main` in first), icons copied as vector drawables.

1. **`ui/viewer/Details.kt`** (no Android types; `DetailsTest`): `detailsSections(details,
   format)` → a list of sections (`Heading(title, description)`, `Tags(chips)`,
   `Collections(chips)`, `Fields(rows)`, `File(rows)`), each left out when empty, the File
   section always; a chip with its id, name, icon kind (`Tag`, `Collection`, `Smart`) and
   path text ("Reference › Anatomy"); a field row's name (a built-in key named from the
   catalog, a custom one by its `name`, else its key) and value (`Stars(n)`, `Text`,
   `Url`, a date in the locale's medium date, a `Moment` as "2 Dec 2026, Daniel"); the
   file's kind and type ("Image, PNG"), size with dimensions ("2480 × 3508, 2.4 MB", the
   size in the locale's units), length, and Pages, Versions, Attachments when more than
   one. `detailsState(state, now)` → `Shown` / `Waiting` (ring after a second) /
   `Failed(canRetry)`, from the viewer's state and the time the read began, given as
   numbers so the test needs no clock.
2. **`DetailsOpenStore`** (`ui/viewer/`, `SharedPreferences` file `view`, key
   `details-open`, false until set), like `TileSizeStore`, held by `HoardApplication`;
   `DetailsOpenStoreTest` as `TileSizeStoreTest`.
3. **The sheet** under 840 dp: try `BottomSheetScaffold`'s standard sheet (opt-in if still
   experimental) for a sheet that can be hidden, stop half way and leave the media usable;
   if it cannot do all three, a custom sheet over `AnchoredDraggable` with anchors
   `Closed`, `Half` (absent under 480 dp high) and `Full` (under the status bar). The media
   area is the window above the sheet's top (half way) so the picture is fitted there.
   640 dp at most, centred. Record which in android-screens.md.
4. **The pane** from 840 dp: a `Row` of the viewer's media area and a 360 dp pane
   (`surfaceContainer`, rounded start corners, the system bars' insets), no bar of its own;
   the title bar and the previous and next buttons laid out over the media side only.
5. **Gestures**: the swipe down's `DragIntent.Up` opens the details (not while zoomed);
   with the sheet open, a swipe down on the media closes the sheet, not the viewer; the
   Details button and `I` toggle; the viewer's back handler closes the sheet first
   (`android-screens.md`, "Back"). The open state is the store's, mirrored in the
   viewer's `SavedStateHandle` so a turn keeps it.
6. **Chips and fields**: `AssistChip`s in a `FlowRow`; the whole path in a `TooltipBox`
   (long press, or hover with a pointer); a field's value copied on long press
   (`ClipboardManager`, saying "Copied" only below Android 13 as About does); a `Url`
   opened with the `UriHandler`.
7. **A place over the viewer** (the owner's choice, 2026-12-15): a new key
   `PlaceOver(library: String, place: String)` (`place` as `token(Place)`) on the top-level
   back stack, pushed by a chip (only while its viewer is on top). Its entry draws
   `PlacePage` (nested, with `PlaceBar`: back, the name, the parent's name; view options;
   no search button) full-window in the app's normal theme, its grid from `GridsViewModel`
   (`attach` while drawn, `release` when it leaves; a place not on any tab's stack is
   closed when nothing draws it, as now). A folder tile pushes another `PlaceOver`; an item
   tile pushes a `Viewer` with `GridRef.OfPlace` over it (guarded by the top of the stack,
   as the library's pushes are). Its page move is `pageTransition` and the back gesture
   `rememberBackGestureDecorator`'s, as for Settings.
8. **Strings** (sentence case; reuse first): `details` ("Details", the button), the section
   headings (Tags, Collections, Fields, File), the built-in field names (Rating, Source,
   Artist, Created, Added, Changed), `details_kind_and_type` ("{kind}, {type}"),
   `details_dimensions_and_size`, Kind, Size, Length, Pages, Versions, Attachments,
   `details_could_not_load` "Couldn’t load the details", `details_moment` ("{date},
   {name}"), Yes and No for a yes/no field. Icons: `info`, `sell`, `folder`,
   `filter_alt`, `star` (filled and outlined).
9. **Tests** (JVM, `android/app/src/test/kotlin/dev/beaw/hoard/ui/viewer/`): `DetailsTest`
   (every section's rules above, a section left out when empty, File always, each value
   kind, the path text, the ring after a second and the failure), `DetailsOpenStoreTest`,
   and in `ViewerViewModelTest` that the open state survives a restore. States, gates
   and held reads; no fixed waits. Locally run only these classes and the app's build when
   it must be seen; stop Gradle and the emulator after.
10. **Docs**: android.md's "The viewer" gains the details and `PlaceOver`;
    android-screens.md's "Left to the slices" records the sheet found; the Destinations
    paragraph lists `PlaceOver`.

## Decisions made here

- A tag or collection chip opens that place as a full-window page over the viewer, its own
  bar and grid with no navigation bar or rail; a tile there opens another viewer over it,
  and back steps back to the item (owner, 2026-12-15; written into android-screens.md,
  "Details").

## State

Approved by the owner, 2026-12-15.

Planned 2026-12-15. Built by the implementer (Sonnet), 2026-12-15, and seen on the emulator
(sheet at half and full, back, swipes, `I`, remembered across a restart, pane at 1371 dp,
sheet at 700 dp and at 400 dp high, failure and Try again, chips, tooltip, a place over the
viewer and back). JVM tests of the viewer package pass. Docs brought up to date
(android.md "The viewer" and Destinations; android-screens.md "Left to the slices").
Departures from the plan, for the orchestrator's report: `PlaceOver` is a normal page entry
(not an overlay); chips are Tag or Collection only (the core's `DetailsCollection` has no
smart flag); `ViewerExits.onStack` added.

- 2026-12-15, orchestrator (finish-slice): main merged (7a5614a, agent instructions only). Step 2,
  CI green on 7a5614a (run 49660102535). Step 3, scope: every changed file is accounted for by the plan.
  Step 1: the implementer's emulator checks taken as evidence for what they saw; for "Not verified": copy
  on long press, a web address opening, "Copied" below Android 13, the ring after a second on screen,
  phone rotation, pinch with the sheet open, mouse hover on a chip and mouse drags on the sheet, a folder
  tile in a place over the viewer, the Details button's highlight, any physical phone. Step 5, the
  review (Opus), is running.

- 2026-12-15: review (Opus) done; findings D1-D15 below, with the implementer. Filed as issues at close:
  the page move over the viewer showing the library rather than the viewer (review 7; needs a scene that
  keeps the viewer drawn under a page), and smart collections' `filter_alt` needing a smart flag on the
  core's `DetailsCollection` (review 16; the design's "Left to the slices" notes it, D15). Dropped:
  `labelOfKey` naming a custom field by a built-in label: a custom field's name can never be a built-in
  key (data-model.md, Fields). Accepted: `ViewerExits.onStack`, the Details button's tint, the pane's
  expand and shrink, the `details_kind_*` strings.

## Next step

The implementer fixes D1-D15 (review round), each with a test where the rule is logic, checks the
visual ones on the emulator, then reports. States, gates and held reads only; no fixed waits. Run only
the viewer and grid test classes locally; stop Gradle, the emulator and any server before returning.

- D1. Duplicate keys: a `Viewer` or `PlaceOver` equal to one already on the stack shares its ViewModel
  store, saveable state and overlay content key (the new viewer opens on the old one's item; the exit is
  skipped on pop). Make each pushed `Viewer` and `PlaceOver` key unique (a nonce or the stack depth in
  the key, serializable), and test that two pushes of the same place or item give distinct keys and
  that a viewer over an equal viewer opens at its own item and shrinks on pop.
- D2. Shortening the window with the sheet half way closes the details and stores false
  (`updateAnchors`' default target is the closest anchor). Pass the target: the current stop, Half
  becoming Full when there is no half-way stop, never Closed. A pure `stopAfterResize(stop, hasHalf)`
  with a test.
- D3. From 840 dp a swipe down on the media closes the pane; it closes the viewer (the design limits
  "closes the details first" to the sheet). `dragAction` takes whether the details are a sheet; test
  that a swipe down with the pane open closes the viewer; bring android.md back to the design.
- D4. Crossing 840 dp recreates the media subtree, losing the zoom (and on rotation across it). Keep
  the media under one stable parent (or `movableContentOf`) in both layouts.
- D5. A place over the viewer loses its scroll when a folder tile covers it, on rotation and on
  process death: its holder is closed when its page leaves composition. Keep a `PlaceOver`'s grid
  while its key is on the back stack (retain it as the tab stacks' places are), and restore its
  position after process death (its `firstPosition`, as the frame keeps a place's).
- D6. A place over shares its `GridHolder` (scroll, columns, order, pending position) with the
  library's page of the same place, so both grids drive one `LazyGridState` during the page move and
  the library's page comes back scrolled elsewhere. Give each `PlaceOver` key its own holder (keyed by
  the key, not by `Place`), opening at its top.
- D7. Escape with the sheet open leaves the viewer; it does what back does (closes the sheet first).
- D8. Two viewers on the stack disagree on open: a viewer returned to does not re-read the store.
  Read the store's value when a viewer comes back on top (or observe the store's flow).
- D9. The heading shows the grid's title (file name) for an item with a description and no title,
  and while waiting shows a name that then disappears. The heading is the details' own title only;
  left out when the item has none.
- D10. After Try again the ring shows at once: `started` is per item, not per read. Restart the
  one-second rule at each read (key it on the viewer's retry count). Test.
- D11. A pane closed by the button reappears as a sheet sliding down after crossing back under
  840 dp: the sheet's stop follows the open state when the layout changes. Check on the emulator.
- D12. In the pane layout the title bar still pads the window's end inset; it pads only the media
  side's insets.
- D13. The pane collapses while the media shrinks on leaving, so the shrink misses its tile; and the
  sheet stays over the grid during the shrink, then vanishes. Leaving keeps the pane's width fixed
  until the media has shrunk, and the sheet goes away with it (fade or slide down) rather than
  abruptly. Check on the emulator.
- D14. Opening with the details remembered open, the grow starts from the full window, then the
  media box halves: compute the grow's target from the media area with the sheet at its opening stop.
  Check on the emulator.
- D15. Hardening: a JVM test of `ViewerExits.leave` (no exit while `onStack(key)`, the exit after a
  pop); `ViewerViewModelTest`'s two models are made in `ViewModelStore()`s never cleared: clear them;
  android-screens.md's "Left to the slices" notes that smart collections show `folder` until the core's
  `DetailsCollection` says which are smart.
