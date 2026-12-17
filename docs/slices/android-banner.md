# Slice: android-banner

- Track: android-viewer-fixes, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) (a grid's states: the
  connection drops with a grid on screen), [android.md](../design/android.md) (the frame:
  `framePage`, `PlacePage`'s bar and banner, `PlacesArea`)
- Issues taken: none
- Model: medium. The hardest decision is keeping every page's view of the frame's state
  current through Navigation 3's cached entries, without breaking the page motion or the
  back gesture; the reviewer is large.

## Goal

The connection banner comes and goes with the connection on the page shown, without a
tab switch, and sits at the very top of the page, above the search bar or the place bar,
in the error container colour that reaches up under Android's status bar.

## Acceptance checks

- [ ] On the emulator, with a grid on screen: stopping the library's server shows the
  banner within its retry time, and starting it again takes the banner away once the
  core reports `Connected`, on the same tab, with no tab switch or scroll. Shown for a
  top-level place (All) and for a place inside one (a collection or a tag). A screen
  recording, or screenshots before, during and after, with what logcat or the server
  log shows at each step.
- [ ] The banner is drawn above the search bar (or the place bar), its background in
  `errorContainer` from the top of the screen, under the status bar, to its bottom; the
  bar below it no longer pads for the status bar while the banner is shown. Screenshots
  in light and dark themes; the status bar's icons stay legible on it (Material's error
  container follows the theme's lightness, so the app's icon colours need no change; say
  so if they do).
- [ ] When the grid scrolls, the banner does what Decisions, 1 says, shown on the
  emulator.
- [ ] The grid's first row still starts below the bar and banner (the measured top
  padding), and pulling to refresh, the pill and the back gesture behave as before.
- [ ] `docs/design/android-screens.md` (the state's text) and `docs/design/android.md`
  (the frame and `PlacesArea`) say what the code does; a decision record says why the
  banner moved.
- [ ] The library's unit tests pass (`./gradlew :app:testHttpTestingUnitTest --tests
  'dev.beaw.hoard.ui.library.*'`); CI passes on the pushed head.

## Out of scope

- The banner's wording, and a button on it.
- What the viewer shows while the connection is down.
- "The library did not answer" on a first request after a server restart: #256.
- Whether the shell's event stream stays open in the background: #187.

## Plan

1. **Reproduce first.** On the emulator with the scratch library and `hoard-dev`
   flow the earlier slices used: open All, stop the server, wait for the banner, start
   it, and see the banner stay until a tab switch. Note whether the core's
   `ShellConnection` reached `Connected` (log it, or read it from the shell's state) while
   the banner stayed, which places the fault in the UI.

2. **The stale page** (`ui/library/Places.kt`, `ui/library/LibraryFrame.kt`): the likely
   cause, to be confirmed by step 1. `PlacesArea` hands `NavDisplay` an `entryProvider`
   whose entries call `page(place)` and `results(search)`; Navigation 3 keeps a decorated
   entry for a key while it stays on the stack, so the entry calls the lambda it was made
   with, and `LibraryFrame`'s `pageFor = { grid -> state.pageFor(grid, local) }` inside it
   holds the `FrameState` and `local` of the composition that made it, until the stack
   changes (a tab switch is a new display: `key(library, stacks.tab)`). Fix it at the
   source: in `PlacesArea`, read `page` and `results` through `rememberUpdatedState` and
   call the current ones in the entries, so every entry draws with the frame's current
   state. If step 1 shows another cause, fix that one instead and say so in the State.

3. **The banner's place** (`ui/library/Places.kt`'s `PlacePage`, `ui/library/Banner.kt`):
   - In `PlacePage`'s top `Column`, draw the banner first, then the bar.
   - The banner takes the status bar's inset: `Banner` gets the top
     `WindowInsets.safeDrawing` padding inside its `errorContainer` background, so the
     colour runs under the status bar. While it is shown, the bar's own top inset padding
     is dropped (both the search bar's `Box` and the nested `PlaceBar`'s), so the bar sits
     right under the banner.
   - The `Column` is still measured (`onSizeChanged { topPx = it.height }`) for the
     grid's top padding, and still offset by `bar.hidden`, as Decisions, 1 says.
   - The banner's KDoc says where it is now.

4. **Docs and the decision**: `android-screens.md`, the "connection drops" bullet: the
   banner sits at the top above the bar, its colour under the status bar (owner,
   2026-12-16). `android.md`: the paragraph on `PlacePage`'s bar and banner, and a line on
   `PlacesArea` reading `page` and `results` through `rememberUpdatedState` and why. The
   orchestrator writes the decision record.

## Decisions made here

1. When the grid scrolls down, the banner slides away with the bar, as one, and the colour
   leaves the status bar until the bar returns (owner, 2026-12-16).
2. The banner sits above the search bar or the place bar, its error container colour
   extended under the status bar (owner, 2026-12-16: "show up above the search bar instead
   of below, tinting the android status bar red"; colour "Error container").

## State

Approved by the owner, 2026-12-16. Implemented 2026-12-16: `PlacesArea` reads `page` and
`results` through `rememberUpdatedState`; `Banner` draws first in `PlacePage`'s column and
pads for the status bar itself, the bar below drops its top inset while it shows;
`android.md` updated. Checked on the emulator (light, dark, All and a collection, scroll).
The decision record is the orchestrator's.

## Next step

Review, then the orchestrator's close.
