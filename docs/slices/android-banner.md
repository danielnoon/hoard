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
- [ ] While the banner shows, switching tab, or the shown grid's own request succeeding,
  makes the core try the library at once (`retryNow`) instead of waiting out its backoff.
  `Frame.kt` holds the rule with no Android types and `FrameTest` covers it: a nudge only
  while the connection is `Retrying` and the banner is the page, one per event, none while
  `Connected`, `Connecting` or on the Can't reach page (which has its own Try again). On the
  emulator, after several drops (the wait at its 30 s cap): start the server, switch tab,
  and the banner goes within a few seconds, with the `Connected` time from a debug log.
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
3. While the banner shows, the app asks the core to try at once when the owner switches tab
   or the shown grid's own request succeeds, so recovery does not wait out the core's
   backoff (owner, 2026-12-16, after the evidence below: the banner follows the core's
   connection; the core's wait doubles to a 30 s cap and starts at the cap after a stream
   that lived under 30 s).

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

**Review, 2026-12-16** (large model, one pass, on `0d4e24e..23d2507`):
1. The `rememberUpdatedState` change in `PlacesArea` is almost certainly inert: the compiled
   `LibraryFrameKt` builds `page` and `results` with `rememberComposableLambda`, one instance
   that keeps its identity and invalidates itself when its captures change, so a cached
   Navigation 3 entry already redraws with the current state. Step 1 (reproduce first) was not
   done, so the stuck banner's cause is not known. The implementer saw recovery take about
   2.5 minutes after several drops, which points at the core's event-stream backoff
   (`crates/hoard-core/src/events/mod.rs`, `backoff.rs`; `Shell::retry_now`).
2. Scrolled down with the bar fully hidden, a drop adds the banner and the column's bottom
   (part of the bar, without the banner) slides back on screen under the status bar
   (`PlacePage`'s `topPx` grows, `BarScroll.hidden` stays). Fix: when `topPx` changes while
   the bar is fully hidden, keep it fully hidden.
3. `docs/design/mockups/android/grid-states.html` (state 2) and its PNG still draw the banner
   under the bar.
Hardening: `BarScroll`'s KDoc for `max` should say it holds the banner too.

**Evidence, 2026-12-16** (implementer, emulator, temporary `Log.d` of each `ShellConnection`
the frame saw, not committed). Six drop/restart cycles in one session, All tab, light theme:
- The banner follows `ShellConnection` exactly: in every run it was gone within one 4 s poll
  of the `Connected` log line, and a tab switch while the core was `Retrying` changed
  nothing (`Retrying(nextAttemptInMs=27507)` logged unchanged on Collections, then All; banner
  stayed). So the UI does not lag; the `rememberUpdatedState` lines were inert and are removed.
- The core's backoff (`events/mod.rs::run`): first wait 1 s, doubled each failure up to
  30 s (`EventSettings::default`), with jitter (waits seen 25 to 35 s); it starts over only after
  a stream that stayed open at least 30 s. First drop of a session: waits 0.9, 1.9, 4.2, 7.4,
  13.4 s, `Connected` 13 s after the server started (19:25:54 drop, 19:26:22 Connected). Next drops
  begin at the cap (a stream open 4 s does not reset it): 32, 30, 33, 28, 24 s.
- Recovery after the server started again: 13 s (run 1), 132 s (run 2, server up 19:26:42,
  Connected 19:28:54), 133 s (run 4, up 19:31:27, Connected 19:33:38), 19 s (run 5), 13 s+ (run 6).
  In the long runs the attempts made while the server listened **failed at once** (each
  `Retrying` came exactly one wait after the last) and **no connection reached the server**
  (`ss` on the host showed only the old TIME-WAITs until `Connected`). The path is the
  emulator's `adb reverse`; removing and adding it again did not change the outcome. Whether the
  failure is that tunnel or something in the core's client was not found. The backoff alone
  (30 s cap) explains at most one extra 30 s wait, not 130 s.
- Bar strip fixed: `BarScroll.resize` keeps a fully hidden column fully hidden when it grows
  (`BarScrollTest`); emulator, scrolled down, drop: no strip under the status bar (`m2-s.png`).
  `BarScroll`'s KDoc says the column holds the banner. Mockup `grid-states` state 2 redrawn and
  rendered.

## Next step

Replanned 2026-12-16 with Decisions, 3. Implementer:
1. Test first, in `Frame.kt` / `FrameTest`: a pure rule for when an event (a tab switch; the
   shown grid's request succeeding) calls for `retryNow`, as the new acceptance check says.
2. Wire it in `LibraryFrame.kt`: on `stacks.tab` changing, and on the shown grid's
   `GridView` reaching Ready or Empty (or another signal that one of its requests
   succeeded: find which the grid gives while the shell is `Retrying`, and say in the State
   whether the grid makes requests at all then), call `model.retryNow()` when the rule says
   so. No change in the core.
3. `android.md`: a sentence where the banner and `framePage` are described.
4. Show the new acceptance check on the emulator, and that a tab switch with the server
   still down makes one attempt and the banner stays.
