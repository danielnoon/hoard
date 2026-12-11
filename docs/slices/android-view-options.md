# Slice: android-view-options

- Track: android-library, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) ("View options",
  "The scroll handle", "Tiles", "The top level", "Collections and Tags"),
  [android.md](../design/android.md) ("The app's structure"),
  [interaction.md](../design/interaction.md) ("Grids", "A grid"),
  [data-model.md](../design/data-model.md) (the built-in fields and their keys)
- Issues taken: none (#216, status pages cannot be pulled to reload, offered to the owner)
- Model: medium. The hardest decision left to the implementer is the scroll handle's
  drag over a grid that loads by position; the plan fixes its geometry and label as pure
  functions, and the sheet or card follows the account list's.

## Goal

A grid's view options, as a sheet under 600 dp and a card from 600 dp, set its sort,
direction and the app's tile size, and a scroll handle with its label jumps through a
long grid.

## Acceptance checks

- [ ] The view options button (`sort`, says "View options") is in the search bar on All
  and the Inbox, before the avatar, and in a place's top bar inside a collection or tag;
  none at the top levels of Collections and Tags.
- [ ] It opens one composable: a `ModalBottomSheet` under 600 dp; from 600 dp a `Popup`
  card 360 dp wide with 28 dp corners, anchored to the button's end edge, no dimming. A
  tap outside, back or Escape closes either; a choice does not. Turning or resizing
  across 600 dp shows it as the other form. Screenshots of both.
- [ ] **Sort by** is a radio list of `GridState.sortable` as the core gives it (the
  built-in fields in the data model's order, then the custom fields by name, each custom
  one under its `name`), then Random; when `own_order` is true "Collection order" comes
  first. The list scrolls inside the sheet or card. Every built-in key has its name in
  the catalog, and a key this build does not know shows the key itself (`sortName` in a
  JVM test over every `SortField` the core gives for a library with no custom fields).
- [ ] **Direction** is a `ButtonGroup` of two `ToggleButton`s worded for the field's kind:
  "Newest first"/"Oldest first" for a date, "A to Z"/"Z to A" for text, "Highest
  first"/"Lowest first" for a number or rating, "Largest first"/"Smallest first" for a
  size, "Ascending"/"Descending" for any other kind; none for Collection order; Random
  has a tonal button `refresh` "Shuffle again" in their place, which sets a new seed.
  `directionsFor(kind)` in a JVM test.
- [ ] Choosing a sort or a direction calls `set_order`, reloads the grid behind the sheet
  and scrolls it to its top; the order is the core's to keep per place (reopening the
  place shows it). A new field starts in its kind's first direction (dates, numbers and
  sizes descending; text and the rest ascending). The order in force is read from
  `GridState.order`. JVM test over the core with canned HTTP: the request carries the
  sort.
- [ ] **Tile size** is a `ButtonGroup` of four `ToggleButton`s: Small, Medium, Large,
  Extra large. Choosing one changes every grid at once, folder tiles included
  (decision 0059), keeping the tile at the top of the view in view through
  `GridHolder.settle`/`columnChangeTarget`, and is kept in the app's `SharedPreferences` for every place and
  library across restarts; a new install starts at Medium. Screenshots at Small and
  Extra large.
- [ ] **The scroll handle**: 4 dp wide at the end edge, as long as the part of the grid
  in view, at least 48 dp, shown while the grid scrolls and fading 1.5 s after it stops,
  not shown when the grid fits; dragging it (48 dp touch target) moves through the whole
  grid at once. The grid it measures is every lazy item, folder tiles and the filler
  included; a dragged fraction maps to a core position through `positionToLazy`.
  `handleGeometry` and the fraction-to-position mapping are pure, in a JVM test; the fade is driven by a clock or virtual time in tests, never a real wait.
- [ ] While dragged, a label beside the handle says where it is: "March 2026" for an
  order by a date, the first letter (uppercased, one grapheme) for an order by title,
  nothing for the other orders, and nothing while folder tiles are at the top of the
  view; made from the `sort_value` of the item at the top of the view, keeping its last text until that position loads. `handleLabel` in a JVM test
  (a date in the device's zone, a title starting with an accent or an emoji, no value).
  Screenshot while dragging.
- [ ] No test waits a fixed time (decision 0056).
- [ ] CI is green on the slice's last commit.

## Out of scope

- Search's order chip on the results screen: `android-search`.
- A pinch to change the tile size: the design has none.
- How the handle feels on a grid of 100,000 items, and how far its label lags: measured
  on the owner's phone (android-screens.md, "Left to the slices that build it"), listed
  as not verified.

## Plan

Follow `android-grid`'s and `android-places`' patterns. **No test waits a fixed time.**
**Run nothing workspace-wide**; named JVM test classes, `cargo xtask strings`, one
`assembleDebug -Pabis=arm64-v8a,x86_64` at the end; no emulator.

1. **Rules** (`ui/grid/ViewOptions.kt`, no Android types; `ViewOptionsTest`):
   `sortName(field: SortField)` (a built-in key's catalog key, a custom field's name),
   `directionsFor(kind: SortKind)` (the two labels in the order shown and which is
   descending), `firstDirection(kind)`, `orderFor(field, descending)`,
   `shuffled(seed source)`; `handleGeometry(viewport, content, offset, minPx)`,
   `positionAt(fraction, count)`, `handleLabel(order kind, value, zone, locale)`.
2. **Tile size** (`ui/grid/TileSizeStore.kt`): an interface with a
   `SharedPreferences` implementation (file `view`, key `tile-size`) and an in-memory
   one for tests; a `StateFlow<TileSize>` the grids read in place of `TILE_SIZE`, which
   drives the item and folder columns, `fillerAfter` and the mapping alike.
3. **The sheet or card** (`ui/grid/ViewOptionsSheet.kt`): the content once, in a
   `ModalBottomSheet` (opened fully) under 600 dp or a `Popup` card from 600 dp, as
   `AccountList` does (`cardPlace`); whether it is open is `rememberSaveable`.
4. **The button** in `FrameSearchBar` (All and the Inbox) and `PlaceBar`.
5. **The scroll handle** (`ui/grid/ScrollHandle.kt`), drawn over the grid in every
   place, after Now in Android's fast scroller.
6. **Strings**: the sort names (`sort_title` "Title", `sort_description`
   "Description", `sort_artist` "Artist", `sort_source` "Source", `sort_rating`
   "Rating", `sort_date` "Date created", `sort_added` "Date added", `sort_added_by`
   "Added by", `sort_changed` "Date changed", `sort_changed_by` "Changed by",
   `sort_kind` "Kind", `sort_type` "File type", `sort_size` "Size", `sort_width`
   "Width", `sort_height` "Height", `sort_duration` "Length", `sort_pages` "Pages",
   `sort_random` "Random", `sort_collection` "Collection order"), the headings ("Sort
   by", "Tile size"), the directions, "Shuffle again", the four sizes, "View options".
7. **Icons**: `sort`, `refresh`.
8. **Docs**: android-screens.md "View options" (the list in the data model's order,
   owner 2026-12-11), android.md.

## Decisions made here

- The sort list is the core's, in the data model's order, Title first; the design's
  "Date added, Date created, Title…" was illustrative (owner, 2026-12-11):
  [android-screens.md](../design/android-screens.md#view-options).

## State

Built by the implementer, 2026-12-11: steps 1 to 8 are in; the JVM tests of `ui.grid` pass,
`assembleDebug` and `assembleProfile` build. Not seen on a screen: the sheet, the card, the
handle and its label are for the orchestrator's device checks.

Checks by the orchestrator (2026-12-11, emulator, debug build of 76c9326):
- The button is in the search bar on All, in Anatomy's top bar, and not at Collections'
  top level.
- The sheet at 411 dp: the sort list in the data model's order, scrolling, Date added
  chosen; Title gives A to Z; Small gives five columns.
- Anatomy: Collection order first and chosen, no direction. Random shows "Shuffle again".
- The card at 1800x2400: anchored under the button, list, direction and tile size. A tap
  outside and Escape close it. Resizing below 600 dp while it is open shows it as the
  sheet.
- Extra large gives two columns, folder tiles included. The tile size and Anatomy's
  Random order survive `am force-stop`.
- Scroll handle: shown at the end edge while scrolling, and a drag to the bottom moves
  the grid to its end. While dragging in a Date added order the label says "December
  2026". In a Title order it says nothing, because the test library's items have no
  titles (`sort_value` is null).
- Found on screen: in a 2400x1080 window the card's sort list has no height ("Sort by",
  then the direction at once), and "Extra large" wraps to two lines in the card.
- Review (Opus, one pass) done. Its findings and the two above are under Next step, all
  fixed in this round and not reviewed again.

Review fixes by the implementer (2026-12-11), all eight findings: the card moves up in a
short window and the sort list keeps three rows (`CardUnder`, `SORT_LIST_MIN`); the touch
target is on the handle only, the finger read on the track; a drag goes through
`scrollTarget` (offset `f * (content - viewport)`, the grid's real rows) and a test shows
the handle reads `f` back with folder tiles and a filler; connected button groups as a
`Row` (recorded in android-screens.md); the date label takes the locale's `yLLLL` pattern;
the card waits for the button's bounds; the sort list is a `selectableGroup`; tests added
(any items path carries the sort, `PreferencesTileSizeStore` round trip, own order and the
kept order in a regular collection over canned HTTP, an order by an unlisted key).
`ui.grid` tests pass, `assembleDebug` and `assembleProfile` build. Not seen on a screen:
the short-window card, the one-line labels, and the drag for the orchestrator.

## Next step

The implementer fixes these findings, each with a JVM test where the logic allows one.
Run only aimed tests, then `:app:assembleDebug -Pabis=arm64-v8a,x86_64` and
`:app:assembleProfile`. No workspace-wide build, no fixed waits, no emulator or device.

1. **The card in a short window.** In a 2400x1080 window (about 411 dp tall) the card's
   sort list gets no height. The card is at most the window's height less its margins;
   the list takes the space left over (weight) with a minimum of about three rows, and
   scrolls.
2. **The touch strip swallows the grid's touches** (`ScrollHandle.kt`). The
   `pointerInput` on the 48 dp full-height track takes every touch in it while the handle
   is visible: a tap on the end-column tile, a fling or a pull that starts there is lost.
   Put the touch target on the moving handle only (48 dp wide, the handle's length, at
   its top).
3. **The drag must land where the handle says.** The geometry's fraction is
   `offset / (content − viewport)`, but the drag maps the fraction to a position
   `fraction·(count−1)` at the top of the view, so the handle jumps on release and the
   last part of a drag does nothing. Map a fraction `f` to the target offset
   `f·(content − viewport)`, then to a row (offset ÷ pitch), then to that row's first
   lazy index (the inverse of `lazyRow`, folder tiles and the filler included), and
   `requestScrollToItem(index, offset − row·pitch)`. Test as a pure function that a drag
   to `f` gives the geometry fraction `f` back, with folder tiles and a filler. Use the
   grid's real pitch: the gap with `roundToPx`, and the widest cell (`ceil`) for the row
   height.
4. **Direction and tile size are connected button groups.** Keep a `Row` (M3 1.5.0's
   `ButtonGroup` puts items that don't fit into an overflow menu), spaced by
   `ButtonGroupDefaults.ConnectedSpaceBetween`, with `connectedLeadingButtonShapes()`,
   `connectedMiddleButtonShapes()` and `connectedTrailingButtonShapes()`, and
   `semantics { role = Role.RadioButton }` on each. Every label fits on one line in the
   card (312 dp inside) and the sheet: give the buttons a smaller horizontal content
   padding if that is what it takes. Record in android-screens.md "View options" that the
   groups are connected button groups built as a `Row`, and why.
5. **The date label's order follows the locale.** `"LLLL y"` puts the month first in every
   language. Use the locale's best pattern for the skeleton "yLLLL"
   (`DateFormat.getBestDateTimePattern`), passed into `handleLabel`, so the rule stays
   JVM-testable. Test it with a year-first pattern.
6. **No card at x = 0.** `optionsAnchor` starts at `IntRect.Zero`, so after turning to
   600 dp while open the card shows against the left edge for a frame. Don't show the
   `Popup` until the anchor is known.
7. **The sort list is one radio group.** Add `Modifier.selectableGroup()` to it.
8. **Tests.**
   - `ViewOptionsTest`'s order test asserts on `http.paths.last()`, which a later request
     can follow. Assert that some items path carries `sort=title`.
   - A `PreferencesTileSizeStore` round trip through a fake `SharedPreferences`: file
     `view`, key `tile-size`, read back by a new instance.
   - Over the core with canned HTTP: `own_order` true in a regular collection,
     `set_order(Collection)` accepted there, and the order kept for the place (a second
     grid of it reads the kept order).
   - The chosen sort and the direction group when the order's key is not in `sortable`.

Update android.md where these change it, write what was done into State below my notes,
and commit with a message naming the slice.
