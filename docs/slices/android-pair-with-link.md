# Slice: android-pair-with-link

- Track: android-pairing, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) (Pair with a link,
  The confirmation, When pairing does not work, Reasons in words, Back),
  [android.md](../design/android.md) (The app's structure, Platform pieces),
  [decision 0036](../decisions/0036-pairing-links-use-the-apps-own-scheme.md),
  [strings.md](../design/strings.md), [core.md](../design/core.md) (Bindings)
- Model: medium (Sonnet). The plan below fixes the screens, their keys, which page each
  failure leads to and where back goes; the hardest thing left is wiring that flow
  across Navigation 3 entries, ViewModels and a link from another app, on established
  patterns. Reviewer: large (Opus).

## Goal

A person can pair the app with a library from a pasted pairing link or a `hoard://pair`
link opened from another app, through the confirmation, and every way pairing can fail
shows its page; a successful pairing shows the library.

## Acceptance checks

- [ ] `cargo xtask check` passes.
- [ ] Rust: `pairing_link_address` has tests: a link gives its normalized address;
  surrounding whitespace is ignored; anything that is not a pairing link gives `None`.
- [ ] Host JVM (`testHttpTestingUnitTest`), `PairingTest`:
  - each `PairingError` leads to the page the design's table gives, for a failure while
    looking and while pairing, and `NotAHoardCode` from another app's link to its own
    page; `InvalidDeviceName` stays on the confirmation with the field's error;
  - a code of kind `Other` leads to "Update Hoard to pair";
  - "already paired" is said exactly when a listed library has the code's address, with
    that library's name and user;
  - an address in words: `http://100.101.12.7:4673` → host `100.101.12.7`, port `4673`;
    a URL without a port takes its scheme's;
  - looking and then pairing through canned HTTP (as `LibrariesTest`) gives the
    confirmation's facts and then a listed, active library.
- [ ] On the emulator (`ANDROID_SERIAL=emulator-5554`), against a `hoard-server` running
  in the container, reached through `adb reverse tcp:4673 tcp:4673` with links whose
  `at` is `http://127.0.0.1:4673` (loopback needs no local-network permission):
  - Paste a link instead → Pair with a link: the field focused with the keyboard up;
    Paste fills it from the clipboard; text that is not a link shows the error after
    Paste and after Done, cleared by the next edit; Continue shows its ring, then the
    confirmation;
  - the confirmation for a device code (made with `hoard-dev device-code`) and for an
    invite (made with `hoard-server invite`), with the device's name filled in from the
    model; Pair shows its ring, then the library (the stand-in with the library's name);
    reopening the app opens on the library;
  - "already paired" shown for a second code to the same library;
  - `adb shell am start -a android.intent.action.VIEW -d '<link>'` with the app not
    running and with it running shows "Checking the code…" over the current screen,
    then the confirmation, and back returns to where it was opened over;
  - pages reached for real: the code used, no answer (a link to a closed port), an
    invite whose name was taken since, a link from another app that is not Hoard's,
    and a device name the library refuses (under the field);
  - Try again on "No answer" succeeds once the server answers; "Try another link"
    returns to Pair with a link with the field as it was;
  - a screenshot of every screen and page reached, light, and one in dark.
- [ ] The merged manifest's activity has the `hoard://pair` VIEW filter (DEFAULT,
  BROWSABLE) and `launchMode="singleTask"` (`aapt2 dump xmltree`).

## Out of scope

- The scanner, and so "Scan another code" opening it: until `android-scanner`, "Scan
  another code" returns to where pairing was started (the first screen).
- The local-network permission and its pages (`android-local-network`).
- Pair with another library from the account list, and switching to the new library
  from there (`android-library-frame`).
- Typed reasons for a pairing that fails: one sentence for now (issue #159).
- The library's frame and All: the stand-in shows the library (`android-library-frame`).
- "The code has expired" and the two "update" pages are shown only by host tests: a
  real server cannot easily be made to produce them here.

## Plan

### Core

1. `crates/hoard-core/src/pairing.rs`: export
   `#[uniffi::export] pub fn pairing_link_address(text: String) -> Option<String>`:
   `parse(&text)` and the link's normalized `at`, or `None`. Rust tests beside
   `parse`'s. This is how the app tells a pairing link (Continue available) and learns
   its address before any request (the "No answer" page's body, and
   `android-local-network` next).

### Build

2. `androidx.lifecycle:lifecycle-viewmodel-compose:2.11.1` and
   `androidx.lifecycle:lifecycle-viewmodel-navigation3:2.11.1`. `NavDisplay`'s
   decorators gain `rememberViewModelStoreNavEntryDecorator()` after the saveable-state
   one. Nothing else new; anything more is a question back.

### Keys and flow (`ui/Destinations.kt`, `ui/HoardNavigation.kt`)

3. Keys, each `@Serializable`:
   - `PairWithLink`;
   - `ConfirmPairing(link: String, look: LookedCode, origin: PairingOrigin)`, where
     `LookedCode` is a `@Serializable` copy of the core's `CodeLook` (library name,
     address, user name, role and kind as strings or enums of the app's own) so the
     confirmation needs no second look;
   - `PairingProblem(problem: Problem, link: String, origin: PairingOrigin, deviceName: String?)`,
     where `Problem` is a `@Serializable` enum or sealed class of the design table's
     rows (Used, Expired, NotHoards, NoAnswer(address), UpdateApp, UpdateServer,
     NameTaken(userName), Failed) and `deviceName` is set when the failure came while
     pairing, so Try again repeats the pairing rather than the look;
   - `PairingOrigin`: `Link` (Pair with a link), `FirstScreen` (the scanner, later),
     `External` (a link from another app).
4. Flow:
   - First screen → `PairWithLink` (the link button). `onScan` stays unwired.
   - Pair with a link, Continue: looks at the code in its ViewModel; success pushes
     `ConfirmPairing`; failure pushes `PairingProblem`. Kind `Other` is UpdateApp.
   - Confirmation, Pair: pairs in its ViewModel. Success replaces the whole back stack
     with `Library`. `InvalidDeviceName` stays, with "{library} can’t use that name. Try
     another." under the field. Any other failure replaces `ConfirmPairing` with
     `PairingProblem`.
   - A page's back arrow and Android's back return to where pairing was started: pop
     to the `PairWithLink` entry for `Link`; for `External`, pop to what the link was
     opened over; for `FirstScreen`, to the first screen.
   - "Scan another code" (`FirstScreen`, `External`) goes where back goes, until the
     scanner exists; "Try another link" (`Link`) pops to `PairWithLink`, whose field
     kept its text (`rememberSaveable`).
   - Try again (No answer, Couldn't pair) repeats the look, or the pairing when
     `deviceName` is set, in the page's ViewModel, showing a ring in its button, and
     then goes on as the first attempt would have.

### Screens (`ui/pairing/`), each to its design section, in `PairingColumn`

5. `PairWithLinkScreen` + `PairWithLinkViewModel`: the top bar (`arrow_back`, "Pair
   with a link"), the `OutlinedTextField` with label, supporting text, error, the
   trailing Paste (`content_paste`, reads the clipboard only when tapped), the filled
   Continue at the end, enabled when `pairingLinkAddress(text) != null`, a ring in its
   place and the field read-only while looking. Focus and keyboard on open; Done shows
   the error for a non-link.
6. `ConfirmPairingScreen` + `ConfirmPairingViewModel`: top bar "Pair with this
   library?"; the tonal card of two `ListItem`s (`dns`: name and "{host}, port
   {port}"; `person`: user name and the kind's line, the role's words for an invite,
   "You’ll join as a new user" for `Other` role); the already-paired line (`info`)
   from `core.state()`; the name field filled with `Build.MODEL`; the full-width Pair
   at the bottom, unavailable while the name is empty, ring and read-only while
   pairing.
7. `PairingProblemScreen` + `PairingProblemViewModel` (for Try again): icon, title,
   body and buttons per the design's table; first button filled, second a text button;
   a back arrow. Failed's body is the one sentence of
   [When pairing does not work](../design/android-screens.md#when-pairing-does-not-work)
   (issue #159); its detail is logged.
8. The logic shared by the ViewModels, in a plain class or functions with no Android
   types (`ui/pairing/Pairing.kt`): the error-to-page mapping, the already-paired
   test, the address in words (`java.net.URI`), and the look and pair calls. This is
   what `PairingTest` tests.

### A link from another app

9. Manifest: `MainActivity` gets `android:launchMode="singleTask"` (one instance, so a
   link opened from another app reaches the running app through `onNewIntent`) and an
   intent filter: action VIEW, categories DEFAULT and BROWSABLE, data scheme `hoard`,
   host `pair`.
10. `MainActivity` hands the intent's data (in `onCreate` when not restored, and in
    `onNewIntent`) to an activity-scoped `LinkViewModel`, which looks at the code;
    while it does, `HoardNavigation` draws a scrim with a progress ring and "Checking
    the code…" over the current screen. Success pushes `ConfirmPairing` (origin
    `External`); failure pushes `PairingProblem`, a text that is not a pairing link
    giving the not-Hoard's page. Say in android.md, The app's structure.

### Strings and icons

11. Every text of these screens in the catalog, sentence case, `label = true` on
    headings and buttons, placeholders for names, addresses and ports; reuse
    `try_again`. Plural-free.
12. Icons, copied as in `android-foundation`: `arrow_back`, `content_paste`, `dns`,
    `person`, `info`, `warning`, `cloud_off`, `update`.

### Tests and documents

13. `PairingTest` in `src/test/kotlin/dev/beaw/hoard/ui/pairing/`, with the shared
    doubles in `dev.beaw.hoard.testing` (extend the canned HTTP with error answers).
14. android.md: the keys, the flow, the activity's launch mode and link handling, the
    ViewModel decorator. tooling.md: how to run a server for the emulator
    (`hoard-server serve`, `hoard-server invite`, `hoard-dev device-code`, `adb reverse`),
    briefly, under The emulator.

## Decisions made here

- **Screen state** (owner, 2026-12-10): AndroidX ViewModel per Navigation 3 entry,
  lifecycle 2.11.1, over holders kept by the application. Written into android.md
  (Platform pieces) and dependencies.md (Screen state).
- **"Couldn't pair"'s reason** (owner, 2026-12-10): one sentence for every `Failed`,
  the detail logged, until the core gives typed reasons (issue #159). Written into
  android-screens.md (When pairing does not work).
- The orchestrator's: `pairing_link_address` exported from the core, rather than the
  link's rules repeated in Kotlin; `launchMode="singleTask"` so a link reaches the
  running app; the look's facts carried in the confirmation's key.

## State

Approved by the owner, 2026-12-10.

The emulator is `emulator-5554` (tooling.md, The emulator), already running. The
owner's phone is attached to adb too: set `ANDROID_SERIAL=emulator-5554` for every adb
and Gradle `connected…` command, and never install on the phone. Screenshots go to
`/tmp/claude-1000/s/843517606481/scratchpad/shots/pair-with-link/`.

Finish-slice (orchestrator, 2026-12-10):
- 1. Acceptance checks: shown by the implementer's run and screenshots, which match
  `pairing.png` and `pairing-errors.png`. Not verified: the expired and update pages
  on a device (host tests only), the ring on Continue, the keyboard in a screenshot.
- 2. `cargo xtask check` passed on 16005d5, every step. The one failure the
  implementer met was the known flaky events test (issue #138).
- 3. Scope: every changed file is named by the plan; strings.rs changed only by
  additions and two notes.
- 4. Documents: android.md, core.md, tooling.md, android-screens.md match the code,
  except android.md's back rule for a link from another app, which follows R3 below.
- 5. Review on Opus done. Defects R1–R7 below are fixed now. Filed as issues at
  close: a link lost to process death during the check; the pairing code kept in
  saved state and in keys' `toString()`.

## Next step

The implementer fixes R1–R7, test-first where there is logic (extend `PairingTest`,
and test the back-stack rules as plain functions over a list of keys if they are not
already), reruns `cargo xtask check`, rechecks on `emulator-5554` (a server on a free
port, as before) the sequences named below, updates android.md, keeps State current
and reports.

- **R1. Try again after a failure while pairing loses the code's facts**
  (`PairingViewModels.kt` retry, `Pairing.kt` `problemFor`): the `PairingProblem` key
  does not carry the `LookedCode`, so a retried pairing names the host for the library
  and "" for the user, and a refused name becomes "Couldn't pair". Carry
  `look: LookedCode?` in `PairingProblem` (set when the look had succeeded) and use it
  on a retry; a name refused on a retry returns to the confirmation with the field's
  error. Test a retried pairing.
- **R2. The same link opened twice pushes an equal key** (`HoardNavigation.kt`
  `showLook`): two equal entries share a content key and saved state, and back seems
  to do nothing. A link from another app replaces whatever entries the previous link
  from another app pushed (newest wins), and never pushes a key equal to the top one.
- **R3. Back from a link-from-another-app page pops too far** (`HoardNavigation.kt`
  `leavePairing`): it pops every pairing entry, not only the link's. Back from an
  `External` page pops only the entries with origin `External`, returning to what the
  link was opened over. Correct android.md's sentence.
- **R4. A second link during a check is dropped** (`PairingViewModels.kt`, `if
  (working) return`): the newest link wins: cancel the check in flight and start the
  new one.
- **R5. Reopening from Recents checks the old link again** (`MainActivity.kt`): ignore
  the intent's data when `intent.flags` has `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY`, as
  well as when restored.
- **R6. An address `java.net.URI` cannot read** (`Pairing.kt` `addressInWords`): a host
  with an underscore gives `getHost() == null`, shown as "http://my_host:4673, port 0".
  Fall back to taking the host and port from the URL's authority by hand. Tests: an
  underscore host, IPv6 with brackets, https without a port.
- **R7. Back while pairing loses the code** (`ConfirmPairingScreen`): leaving cancels
  the pairing, and if the server had already used the code the token is lost. While
  pairing, back and the arrow do nothing (a `BackHandler` that consumes it, the arrow
  disabled). While "Checking the code…" shows over a screen, back cancels the check
  and leaves the screen beneath as it was.

Recheck on the emulator: the same link from another app twice (one back leaves); a
failing link over a Link-origin confirmation (back returns to that confirmation);
back during a pairing (nothing happens); a second link during a check (the second
wins).
