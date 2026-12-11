# Slice: android-library-frame

- Track: android-frame, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) ("The window",
  "The top level", "A grid's states", "The account list", "The local network"),
  [android.md](../design/android.md) ("The app's structure"),
  [core.md](../design/core.md) (`ShellModel`), [dependencies.md](../design/dependencies.md)
- Issues taken: #157 (the first pairing screen opens scrolled to its buttons in a short
  window)
- Model: medium. The hardest decision left is how `retry_now` wakes the event stream's
  backoff without leaving a stray wake-up behind; the plan names the primitive and the
  rule, and everything else follows the pairing slices' patterns.

## Goal

A paired library opens on its frame (the four places in a bar or a rail by width, an
inert search bar with the avatar, the Inbox's badge), with the account list for
switching libraries and pairing another, and the pages and banner for a library that
does not answer, refuses this device, or refuses otherwise; the places stay empty until
`android-grid`.

## Acceptance checks

Commands are aimed: no `cargo xtask check` and no workspace-wide build, lint or test on
this machine (decision 0054). The full check runs in CI on the track's pull request.

- [ ] `cargo test -p hoard-core events` and `cargo test -p hoard-core shell` pass in the
  container, including a new test that `retry_now` starts the next attempt at once while
  the stream is waiting out a long backoff, and one that a `retry_now` made while
  connected does not cut short a later backoff.
- [ ] `./gradlew :app:testDebugUnitTest` (the app's host tests only) passes, with
  `FrameTest` covering every row of the page rule below, the badge text, the role line,
  the avatar's letter, the library's address in the list and the library shown after a
  forget; and `PairingStackTest` covering `PairAnother` (Close pops it; leaving a page
  whose pairing started from it returns to it; pairing from it replaces the stack with
  `Library`).
- [ ] `cargo xtask strings` leaves the tree unchanged after the catalog edits (the
  generated `strings.xml` and GNOME's `strings.rs` are committed with them).
- [ ] On the emulator (`hoard-api37`, a debug build of this branch, a server per
  tooling.md's "A server for the emulator"), observed and screenshotted by the
  orchestrator:
  - a phone-width window shows the navigation bar at the bottom with All, Inbox,
    Collections and Tags, labels shown, the chosen one's icon filled; the search bar
    at the top with "Search", its icon and the avatar's letter; tapping the field does
    nothing;
  - the Inbox shows a badge with its count while the library's Inbox holds items;
  - a window 600 dp or wider (the emulator turned on its side) shows the 80 dp rail at
    the start and the search bar at most 720 dp wide, centred;
  - the avatar opens the account list as a sheet under 600 dp and as a card under the
    avatar from 600 dp, with who you are ("Admin, on <device>"), "Libraries", each
    paired library with its address and a check on the one shown, and "Pair with
    another library"; turning the emulator with the list open keeps it open, as the
    other form;
  - with two libraries paired, tapping the other closes the list and shows it (its
    name in the list's check and the avatar's letter follow);
  - Pair with another library opens the first pairing screen with a Close button in a
    top bar; Close and back return to the frame with the list closed;
  - stopping the server before opening the app shows "Can’t reach <library>" with the
    address and Try again; restarting the server and pressing Try again reaches the
    library within a couple of seconds;
  - stopping the server while the frame is shown, connected, shows the banner "Can’t
    reach <library>. Trying again…" under the search bar; it goes when the server is
    back;
  - removing this device from the library (from the developer client) shows "This
    device is no longer paired" with Pair again and Forget this library; Forget asks
    "Forget <library>?" and, confirmed, shows the next library, or the first pairing
    screen when it was the last.
- [ ] #157: in a window too short for the first pairing screen (the emulator at font
  scale 1.3 turned on its side), the screen opens scrolled to the bottom, its buttons
  in view.

## Out of scope

- Restoring the place and scroll position last shown, on opening the app and on
  switching libraries: `android-grid` ("the place and position last shown restored").
  Switching shows All until then.
- The search bar sliding away as the grid scrolls, and tapping the shown place to go to
  its top and scroll up: `android-grid`, which has something to scroll.
- Each place keeping its own back stack: `android-places`.
- The view options button (`sort`) in the search bar: `android-view-options`.
- Search itself: `android-search`.
- Settings and About Hoard in the account list: `android-settings-and-about`, the next
  slice, which adds both rows.
- The grid's own states (loading wells, empty places, "Couldn’t load this place"):
  `android-grid`.
- Refactoring `PairingProblemScreen` onto the new status page.

## Plan

Kotlin is under `android/app/src/main/kotlin/dev/beaw/hoard/`, tests under
`android/app/src/test/kotlin/dev/beaw/hoard/`. Follow the pairing slices' pattern: the
logic in plain classes and functions with no Android types (host-tested), a `ViewModel`
scoped to the Navigation 3 entry wrapping a plain class, composables that only draw.

1. **Core: `ShellModel::retry_now()`** (`crates/hoard-core/src/events/mod.rs`,
   `crates/hoard-core/src/shell/mod.rs`).
   - `EventStream` gains `pub(crate) fn retry_now(&self)`. Its `Shared` holds a
     `tokio::sync::Notify`; `run`'s backoff becomes `tokio::select!` over
     `sleep(next_attempt_in)` and `notified()`. `retry_now` calls `notify_waiters()`,
     which wakes only a task already waiting and stores no permit, so a press while
     connected, connecting or ended does nothing and cannot cut short a later backoff.
     A woken wait does not double `wait` differently from a slept one.
   - `ShellModel` gains `#[uniffi::export] pub fn retry_now(&self)`: wakes the active
     library's stream if a session holds one; nothing otherwise. The session task owns
     the stream, so `Inner` keeps a handle the session sets when it starts and clears
     when it ends (an `Arc` of the stream's shared part, or the `Notify`, behind the
     shell's mutex); a handle from an older library's session is never woken.
   - Tests in each module's existing test style (`EventSettings` with a long
     `first_wait`, a scripted server that refuses then answers): the two in the
     acceptance checks.
   - core.md: `retry_now()` in the `ShellModel` paragraph.
   - Run `cargo test -p hoard-core events` and `cargo test -p hoard-core shell` in the
     container; nothing wider.

2. **Dependency.** `implementation("androidx.compose.material3:material3-adaptive-navigation-suite")`
   from the BOM (1.5.0) in `android/app/build.gradle.kts`. The row is in
   dependencies.md already.

3. **Icons.** Copy from google/material-design-icons, as dependencies.md says
   (`symbols/android/<name>/materialsymbolsoutlined/<name>_24px.xml`, and
   `<name>_fill1_24px.xml` for the filled forms) into `res/drawable/`: `photo_library`,
   `inbox`, `folder`, `sell`, their filled forms as `<name>_fill.xml`, `search`, `check`,
   `devices`. `dns`, `cloud_off`, `warning`, `qr_code_scanner` and `close` are there.

4. **Strings** in `strings/catalog.toml`, sentence case, `label = true` on buttons,
   headings and tooltips, each with a `note`; then `cargo xtask strings`. Reuse
   `place_all`, `place_inbox`, `place_tags`, `try_again`, `allow`, `open_settings`,
   `close`, `local_network_title`, `local_network_body`, `couldnt_pair_body` (extend
   their notes to say Android's frame uses them). New:
   - `place_collections` "Collections" (label)
   - `search` "Search" (the bar's placeholder)
   - `account_and_libraries` "Account and libraries" (label; the avatar's description)
   - `inbox_badge_many` "999+"
   - `libraries_heading` "Libraries" (label)
   - `pair_with_another_library` "Pair with another library" (label)
   - `role_admin_on` "Admin, on {device}", `role_editor_on` "Editor, on {device}",
     `role_viewer_on` "Viewer, on {device}", `role_unknown_on` "On {device}"
   - `cant_reach_title` "Can’t reach {library}"; `cant_reach_body` "Nothing answered at
     {host}, port {port}"; `cant_reach_banner` "Can’t reach {library}. Trying again…"
   - `no_longer_paired_title` "This device is no longer paired";
     `no_longer_paired_body` "{library} stopped accepting it. It may have been removed
     from the library’s devices."; `pair_again` "Pair again" (label);
     `forget_this_library` "Forget this library" (label)
   - `couldnt_open_title` "Couldn’t open {library}" (body: `couldnt_pair_body`)
   - `forget_title` "Forget {library}?"; `forget_body` "This device will no longer be
     paired with it. Nothing in the library is deleted. To come back you need a new
     code."; `cancel` "Cancel" (label) unless one exists; `forget` "Forget" (label)
   - `forget_not_told` "{library} couldn’t be told. This device stays in its list until
     an admin removes it."; `forget_failed` "Couldn’t forget {library}"

5. **The frame's logic** (`ui/library/Frame.kt`, no Android types), tested by `FrameTest`:
   - `enum class PlaceTab { All, Inbox, Collections, Tags }`.
   - `sealed interface FramePage { None; Banner; CantReach(host, port); LocalNetwork(address);
     NoLongerPaired; CouldntOpen }` and
     `fun framePage(connection: ShellConnection, connectedSinceShown: Boolean, localWithoutPermission: Boolean): FramePage`:

     | Connection | Page |
     |---|---|
     | `NoLibrary`, `Connecting`, `Connected` | `None` |
     | `Retrying`, connected since this library was shown | `Banner` |
     | `Retrying`, not connected since, address local and permission not held | `LocalNetwork` |
     | `Retrying`, not connected since, otherwise | `CantReach` |
     | `Ended(DeviceRevoked)` | `NoLongerPaired` |
     | `Ended(Refused)` | `CouldntOpen` |

     "Connected since shown" stands for "a grid on screen" until `android-grid`, which
     replaces it with whether the grid has anything shown; it resets when the active
     library changes.
   - `fun inboxBadge(count: ULong?): String?`: null for null or 0, the number up to 999,
     `"999+"` above (the caller passes the string resource for 999+; the function
     returns a marker or takes it as a parameter, whichever keeps it free of Android).
   - `fun roleLine(role: LibraryRole?)`: which of the four role strings applies (`Other`
     and null are the unknown one); the role is the shell's when read, else the entry's.
   - `fun avatarLetter(name: String): String`: the first grapheme, upper-cased in the
     default locale; `"?"` for an empty name.
   - `fun addressShown(address: String): String`: through `addressInWords`, the host
     alone when the port is 4673, else `host:port`.
   - `fun shownAfterForget(before: List<LibraryEntry>, forgotten: String): String?`: the
     entry after the forgotten one in the list as it was, else the one before, else null.

6. **The frame's ViewModel** (`ui/library/LibraryViewModel.kt`): a plain
   `LibraryFrameLogic(core, gate)` the `ViewModel` wraps, in the pairing slices' shape.
   It collects `core.shell().states()` and `core.libraries()` into one
   `FrameState` (shell state, libraries state, `connectedSinceShown`, the page), keeps
   `connectedSinceShown` per active library id, and on each change to `Retrying` with
   nothing shown asks `LocalNetworkGate`-style whether the address is local and the
   permission held (`isLocal`, `holdsLocalNetwork`, on IO). Commands: `switch(id)`,
   `retryNow()`, `forget(id): ForgetOutcome` (`Done`, `NotTold`, `Failed`, plus whether
   any library is left), calling `core.switch(shownAfterForget(...))` when the shown
   library was forgotten and another remains. A refused end is logged once under the
   tag `Library` with its status and detail.

7. **The frame's composables** (`ui/library/`):
   - `LibraryFrame.kt`: a `NavigationSuiteScaffold` whose `layoutType` the app sets,
     `NavigationBar` under 600 dp and `NavigationRail` from 600 dp
     (`windowWidthDp()`), four items with labels always shown, the filled icon on the
     chosen one, `Badge` on Inbox from `inboxBadge`. The chosen `PlaceTab` is
     `rememberSaveable` and resets to All on a switch. Inside: the search bar at the
     top under the status bar's inset (fills the width in 16 dp margins under 600 dp,
     720 dp at most and centred from 600 dp): a Material `SearchBar` with
     `SearchBarDefaults.InputField`, placeholder `search`, leading `search` icon,
     trailing the avatar, read-only, its expansion a no-op. Under it the banner when
     the page is `Banner`, then the place (an empty `Box` for now), or the page in the
     place's area with the bar and navigation kept.
   - `Avatar.kt`: a 32 dp circle in `primaryContainer` with `avatarLetter`, an
     `IconButton` described `account_and_libraries` (with a tooltip from it where a
     pointer hovers, behind the experimental opt-in if `TooltipBox` still needs one);
     a 40 dp form for the list.
   - `AccountList.kt`: one composable for the content (who you are, the heading, each
     library with `dns`, name, `addressShown`, `check` on the shown one, Pair with
     another library with `qr_code_scanner`), shown in a `ModalBottomSheet` under 600 dp
     and, from 600 dp, a `Popup` card (360 dp wide, `surfaceContainer`, the card's
     elevation) under the avatar, aligned to its end. Whether it is open is
     `rememberSaveable`, so turning or resizing keeps it open as the other form. Back
     and a tap outside close it. A library's tap closes it and switches (the shown one
     only closes).
   - `StatusPage.kt` (in `ui/`, for the grid's states later): centred, a 48 dp icon, a
     title in the headline style, a body, a filled first button and a text second,
     each optional. The frame's pages: `CantReach` (`cloud_off`; Try again →
     `retryNow`), `LocalNetwork` (`cloud_off`, the local-network page's title and body
     with the library's name; Allow → the app's `LocalNetworkAsker.ask()`, and
     `retryNow` when granted; Open settings once the asker says so, opening the app's
     page in settings, and `retryNow` on resume with the permission held, as the
     pairing page does; second button Try again → `retryNow`), `NoLongerPaired`
     (`devices`; Pair again → the scanner, or Pair with a link on a device with no
     camera; Forget this library → the forget dialog), `CouldntOpen` (`warning`, no
     button).
   - `Banner.kt`: a row in `errorContainer` with `cloud_off` and `cant_reach_banner`,
     no button.
   - `ForgetDialog.kt`: the `AlertDialog` ("Forget <library>?", its body, Cancel and
     Forget in the error colour), reused by Settings in the next slice. After it, a
     `Snackbar` for `NotTold` (`forget_not_told`) or `Failed` (`forget_failed`); when no
     library is left the back stack becomes `FirstPairing` alone.

8. **Navigation** (`ui/Destinations.kt`, `ui/HoardNavigation.kt`,
   `ui/pairing/PairingStack.kt`): a new `@Serializable data object PairAnother : NavKey`,
   drawn by `FirstPairingScreen` with `onClose` (which now shows a top bar with the
   `close` button, described `close`), pushed over `Library` from the account list.
   Close and back pop it. `entry<Library>` draws `LibraryFrame` in place of
   `LibraryStandIn`, which goes. Check every `is FirstPairing` in `PairingStack.kt` and
   treat `PairAnother` the same where it is the bottom of a pairing; extend
   `PairingStackTest`.

9. **#157** (`ui/pairing/FirstPairingScreen.kt`): the scroll state starts at its end
   once the content is measured taller than the window (a `LaunchedEffect` on
   `maxValue` that scrolls to it the first time it is above zero), so the buttons are
   in view.

10. **Documents**: android.md "The app's structure" (`Library` is the frame; its files,
    the page rule and "connected since shown"; `PairAnother`), core.md (`retry_now`).

11. **Verify** with the aimed commands in the acceptance checks, then a debug build for
    the emulator (`./gradlew :app:assembleDebug`, one ABI: x86_64, as tooling.md
    says). Do not run the emulator checks; the orchestrator does.

## Decisions made here

- The frame uses `NavigationSuiteScaffold` from `material3-adaptive-navigation-suite`
  1.5.0, through the BOM (owner, 2026-12-10): written into dependencies.md.
- `ShellModel.retry_now()` makes the Can't reach page's Try again try at once (owner,
  2026-12-10): core.md gets it with the code.
- A library that ends the stream with a refusal other than 401 shows "Couldn’t open
  <library>" with the pairing failure's sentence and no button (owner, 2026-12-10):
  written into android-screens.md, "A grid's states".
- The search bar is drawn, inert, until `android-search` (owner, 2026-12-10). Not a
  design change: the design describes the finished bar.

## State

Approved by the owner, 2026-12-10. Built by the implementer, steps 1 to 10.

finish-slice, 2026-12-10:

- Step 1, emulator (APK built at c4a634b's tree): the bar with four places and labels,
  the filled chosen icon, the inert bar with the avatar, the Inbox badge (3), the
  account list as a sheet and, at 2400x1080, as a card, kept open across the resize;
  the rail and the bar 720 dp wide centred; Pair with another library with Close;
  pairing a second library; switching between the two; the banner on a server stopped
  while connected; Can't reach on a cold start, and Try again reaching the restarted
  server within 2 s; No longer paired after `user-revoke-device`; Forget's dialog and
  forgetting, which showed the other library. Not yet seen: forgetting the last library,
  #157, the local-network page (loopback is not local).
- Step 2, CI: pushed 20c8d82; to be read after the fixes.
- Step 3, scope: every changed file is in the plan.
- Step 5, review (Opus): run once. Findings to fix are below; finding 9 (a
  `retry_now` in the moment between a switch and the old session's drop wakes the old
  stream) is dropped: the stream is dropped moments later and a retry of it changes
  nothing; finding 10 (the shell's stream stays open while the app is in the
  background) is a choice for the owner and becomes an issue.

## Next step

The implementer fixes the review's findings and the emulator's, each with a test where
it can have one, then reports. Tests follow decision 0056 (no fixed waits; the full rule
is in the message the implementer had). Aimed runs only.

1. **Lost Try again** (`events/mod.rs` around `run`/`wait_or_retry`): `run` publishes
   `Retrying` before the `Notified` is enabled, so a `retry_now` between the two does
   nothing. Create and `enable()` the `Notified` before `set_connection(Retrying)`. Add a
   test that presses right after `Retrying` is seen, repeated enough to catch the race.
2. **Fixed waits** (decision 0056):
   - `events/tests.rs` (`retry_now_while_connected_does_not_cut_a_later_backoff_short`):
     the 200 `yield_now()` calls only yield the test's runtime, not the core's, so the
     check after them races. Test the property where it can be shown without waiting:
     for example `wait_or_retry` (or the code that holds the `Notified`) on a
     current-thread runtime with tokio's paused clock, showing that a `notify_waiters`
     made before the wait does not end it before the backoff. Adding tokio's
     `test-util` feature to hoard-core's dev-dependencies for this is allowed (a
     feature of an existing dependency, tests only); record it in dependencies.md if
     that file lists tokio's features.
   - `tests/shell.rs` (`retry_now_reaches_a_server_that_came_back…`) runs the default
     1/2/4 s backoff on the real clock. Make the shell's `EventSettings` injectable
     inside the crate (no change to the exported API) and move the test where it can
     use a backoff of an hour, so the bound it waits within is only a bound on a hang.
     Remove or give an assertion to the final `retry_now()` that asserts nothing.
3. **Turning the phone during a forget** (`LibraryFrame.kt` around 177-188,
   `LibraryViewModel.kt` around 159-160): the `done` callback captures the old
   composition's back stack, scope, snackbar host and Activity. Hold the outcome as
   state in the ViewModel and act on it from the composition with a `LaunchedEffect`
   and a `consume()`, as the pairing screens do (`model.outcome`), so a new
   composition after a turn shows the snackbar or goes to the first pairing screen.
4. **Forget twice, forget against a switch, and the third library's flash**
   (`LibraryViewModel.kt` around 134-138): `core.forget` makes the first entry active,
   then the app switches to the next, so the first library flashes; a second Forget
   while one is in flight forgets an id that is gone and shows "Couldn’t forget"; a
   switch made meanwhile is overridden. Do: while a forget is in flight, Forget (the
   page's button and the dialog's) is unavailable; when the shown library is forgotten
   and another remains, switch to `shownAfterForget(...)` first, then forget the old
   one; if the forget fails, switch back to it and show `forget_failed`.
5. **Can't reach where the banner belongs** (`LibraryViewModel.kt` around 93): the
   Flow is conflated and the core may skip states, so a short `Connected` can be
   missed. Treat this library as connected since shown when a `Connected` state was
   seen or the shell holds anything only a connection reads (`serverVersion`,
   `inboxCount`, `role` from the shell); both start over when the active library
   changes. Update `framePage`'s callers, android.md's sentence, and the tests.
6. **The search field is `enabled = false`**, which TalkBack reads as disabled. Make it
   read-only with its expansion a no-op, as the plan says; if the field still expands
   on a tap, say so in the report with what you tried.
7. **`EventStream::retry_now` is `pub`**: make it `pub(crate)` unless an integration
   test needs it.
8. **The avatar's letter** (`Frame.kt` around 84): upper-case it in the default
   locale (`uppercase(Locale.getDefault())`), with a test.
9. **The account list's rows** (seen on the emulator): each `ListItem` draws its own
   container colour, so the rows sit in bands of a different colour from the sheet and
   the card. Give them a transparent container so the list is one surface, as the
   mockup shows.
10. **The card covers the avatar** (seen at 2400x1080): from 600 dp the card's top
    overlaps the avatar. Place it under the avatar, its top at the avatar's bottom (a
    small gap is fine), aligned to its end.
11. **Hardening and tests in the slice's own code:**
    - a host test of `LibraryFrameLogic` over a real core with canned HTTP (the
      httpTesting variant, as `PairingTest` does): connected-since starting over on a
      switch, the banner after Connected, the refusal logged once, the local-network
      ask made only while Retrying with nothing shown, the library chosen after a
      forget, `librariesLeft`, and the second-forget and failure paths of item 4;
    - shell tests: the handle cleared on a switch and on the last `unwatch`, and not
      cleared by an older session's drop; `retry_now` with no library and while
      nothing watches;
    - the banner announced by TalkBack (a polite live region); the shown library's row
      carries selected semantics;
    - `addressShown` with an IPv6 host and a port other than 4673: a test, and a fix
      if it gives a wrong form (brackets, as in a URL).
