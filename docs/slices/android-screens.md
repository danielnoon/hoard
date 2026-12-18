# Slice: android-screens

- Track: backlog-android, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) ("Scanning", "Opening
  the app", "Icons"), [android.md](../design/android.md) ("The app's structure", "The
  scanner"), [strings.md](../design/strings.md) (editing copy)
- Issues taken: #152, #174, #175, #176, #177. #157 (the first screen opening at its
  buttons), which the roadmap line also names, was closed by pull request #183:
  `FirstPairingScreen` opens scrolled to its end. Nothing is built for it.
- Model: medium. The work follows the existing page and scanner patterns; the hardest
  decision left is how a 180° turn reaches CameraX's target rotation, which the plan
  names.

## Goal

The Android app shows a page, with Try again, where it crashed or went blank before (a
core that cannot be made, a camera that cannot be opened), and the scanner stays legible
over a bright picture, acts once on a code still in view, and carries the fixes the
review of `android-scanner` asked for, ready for the owner to check on a phone.

## Acceptance checks

- [ ] **Core page (#152).** A core that cannot be made shows "Hoard couldn't start" in
  place of everything, and Try again makes the core again: `CoreStartup` gains
  `restart()` (or `HoardApplication` a way to make a new one) and a host test in
  `CoreStartupTest` shows a failed start followed by `restart()` and a maker that
  succeeds gives the core. `MainActivity` no longer rethrows; the core's detail is
  logged under the tag `Hoard`. The splash screen lets go when the page is drawn.
- [ ] **Camera page (#177).** `CameraPicture`'s failure (no camera matches,
  `ProcessCameraProvider` fails, `bindToLifecycle` throws) shows the page "The camera
  can't be opened" in the picture's place, with Try again (binds again) and Paste a link
  instead; the camera-refused page is unchanged. The state behind it (refused, failed,
  showing) is decided by a plain function or class with a host test in `ScannerTest`.
- [ ] **Legible over a bright picture (#174).** A black vertical gradient (about 60% to
  clear) sits under the top bar, the height of the status bar plus the bar, and a soft
  dark band sits behind the hint and the note; both drawn only while the picture shows.
  Seen on the emulator over a white virtual-scene picture, recorded in the State with
  the date; screenshot for the pull request.
- [ ] **Acts once on a code still in view (#175).** `ScanState` ignores the text last
  acted on until a frame without it has been read (an empty frame, or other texts), and
  keeps that across `resume()`. Host tests in `ScannerTest`: back from a page with the
  same code in view does not act; a frame without it, then it again, acts; a different
  pairing link acts at once.
- [ ] **#176 fixes**, each with its test where a host test can reach it:
  - one vibration per code across a rotation: the "acted on" state survives
    recreation (`ScanState` held where rotation does not make a new one, e.g. the
    scanner entry's ViewModel); host test of the state;
  - image analysis asks for about 1280×720 with a `ResolutionSelector`
    (`ResolutionStrategy` with fallback to the closest);
  - after a 180° turn, preview and analysis get the display's rotation (a
    `DisplayManager.DisplayListener` or `OrientationEventListener` that sets
    `targetRotation`, removed when the camera is unbound);
  - in a window under about 330 dp high the frame shrinks to fit (the smaller of 250 dp
    and the height left over after the top bar and the hint) and the hint stays inside
    the window: seen on the emulator in split screen or a short window;
  - the analyzer skips decoding while a code is acted on (reads `ScanState` first);
  - no vibration when the system's touch feedback is off is left as it is (follows the
    system; written into android-screens.md).
- [ ] **Docs.** android-screens.md "Scanning" has the camera page, the scrims, the
  one-action rule and the small-window rule; "Opening the app" has the core page;
  "Icons" lists `error` and `no_photography`. android.md describes `CoreStartup`'s
  restart, the scanner's state holder, resolution and rotation. The copy is in
  `strings/catalog.toml` and the generated files are regenerated
  (`cargo xtask strings`).
- [ ] Locally: `./gradlew :app:testHttpTestingUnitTest --tests 'dev.beaw.hoard.ui.pairing.*'
  --tests 'dev.beaw.hoard.CoreStartupTest'` passes; the debug APK builds for the
  emulator for the two observations above. CI's `android` and `check` jobs pass.

## Out of scope

- Everything on #176 the owner checks on the phone: listed under "Not verified" in the
  pull request for the owner, with each point to look at.
- A copy of the core's error on the core page (owner, 2026-12-18: logged only).
- Mockups for the two pages: they follow the existing pages' layout (icon, title, body,
  buttons), written into the design file.

## Plan

1. **Copy** — add to `strings/catalog.toml`, beside the camera-refused keys and the
   pairing pages' keys, then `cargo xtask strings`:
   `core_failed_title` "Hoard couldn’t start", `core_failed_body` "It couldn’t open its
   files on this phone. Try again, or restart the phone if this keeps happening.",
   `camera_failed_title` "The camera can’t be opened", `camera_failed_body` "Another app
   may be using it. Try again, or pair with a link." Reuse the existing `try_again` and
   `paste_a_link_instead` keys if they exist (both exist).
2. **Icons** — `error.xml` and `no_photography.xml` in `res/drawable`, Material Symbols
   outlined, made the way the existing ones were (see the commit that added
   `videocam_off.xml`, `git log --diff-filter=A -- android/app/src/main/res/drawable/videocam_off.xml`).
3. **Core page** — `CoreStartup<T>`: make the deferred replaceable: `fun restart()`
   starts a new `make()` when the last one failed (no-op otherwise); `ready` and
   `await` read the current one. `MainActivity`'s block catches the failure (not
   `CancellationException`), logs it, and `setContent { HoardTheme { CoreFailedPage(onTryAgain) } }`;
   Try again calls `restart()` and runs the block again (a small `start()` function the
   block lives in). `CoreFailedPage` in `ui/CoreFailedPage.kt` follows
   `PairingProblemScreen`'s page layout (icon 48 dp, title `headlineSmall`, body,
   filled button), in the pairing column, no top bar. `drawn = true` after either
   `setContent`.
4. **Scanner state** — `Scanner.kt`: `ScanState` gains `lastActed: String?` and the
   "seen without it" rule: `readAll(texts)` with `lastActed` not among `texts` clears
   `lastActed`; a read of `lastActed` while it is set returns `null`. `resume()` keeps
   `lastActed`. Add `val acting: Boolean` for the analyzer's skip. Move the `ScanState`
   to a `ScannerViewModel`-held field (the scanner entry already has `ScannerViewModel`
   in `HoardNavigation`; pass its state into `ScannerScreen`), so rotation keeps it.
   A `CameraState` (`Showing`, `Failed`) for the camera page, set by `CameraPicture`'s
   catch through a callback; Try again sets it back and re-keys the `LaunchedEffect`.
5. **Scanner screen** — `ScannerScreen.kt`: the gradients (`Brush.verticalGradient`)
   behind the top bar and behind the hint column; the `CameraFailedPage` beside
   `RefusedPage`, sharing its layout (extract a private `ScannerPage(icon, title, body,
   button, onButton, onPasteLink)` used by both); `ResolutionSelector` on
   `ImageAnalysis.Builder`; the rotation listener in `CameraPicture`; the frame's size
   from `BoxWithConstraints` (`min(250.dp, maxHeight - topBar - hint)`, floor 160 dp)
   and the hint placed under it inside the window.
6. **Docs** — the design files as the acceptance check says.
7. **Emulator observations** — build the debug APK for x86_64 only
   (`./gradlew :app:assembleDebug -Pabis=x86_64`, under `timeout`), install on the
   emulator, and observe the scrims over a bright picture (the emulator's virtual scene
   or a webcam image) and the short-window layout. Record each in the State with the
   date. Stop the emulator and Gradle afterwards.

## Decisions made here

- Core page: "Hoard couldn’t start", body as above, Try again makes the core again,
  detail logged only (owner, 2026-12-18; android-screens.md "Opening the app").
- Camera page: "The camera can’t be opened", Try again and Paste a link instead (owner,
  2026-12-18; android-screens.md "Scanning").
- Gradient scrims under the top bar and behind the hint (owner, 2026-12-18;
  android-screens.md "Scanning").
- The text last acted on is ignored until a frame without it is seen; the #176 fixes are
  made and the owner checks them on the phone (owner, 2026-12-18; android-screens.md
  "Scanning").
- Implementer medium (owner, 2026-12-18).

## State

Approved by the owner, 2026-12-18. All six steps built, 2026-12-18; host tests
(`ui.pairing.*`, `CoreStartupTest`) pass; the x86_64 debug APK builds.

Emulator (hoard-api37), 2026-12-18: the gradient under the status bar and top bar is
legible over the virtual scene's white wall, the hint's band over its green floor; in a
297 dp high window (`wm size 1080x780`) the frame shrinks to fit and the hint ends above
the navigation bar. Not seen: the core page and the camera page (neither can be caused
on the emulator without a code change).

Departures: the short-window floor is 120 dp, not 160 (160 dp cannot keep the hint inside
a 297 dp window); the navigation bar's inset is subtracted too.

## Next step

Review fixes (orchestrator's look at the screenshots and the large-model review), all in
this slice's files; then the orchestrator pushes and reruns CI:

1. **Defect, scrim too weak (#174).** In `scanner-scene.png` the top gradient has nearly
   faded at the height of Close and Torch, so they are hard to see over white. Keep the
   black at about 60% through the status bar and the whole top bar, and fade to clear
   only below the bar (about 32 dp past it). Take the screenshot again.
2. **Defect, short window.** `ScannerScreen.kt` frame layout: the size rule leaves out
   the 16 dp gap to the hint, and centring the frame at `H/2` pushes the hint into the
   navigation bar whenever `bar < nav + hint room` (always with 3-button navigation: a
   297 dp window puts the hint about 15 dp inside the bar). Lay it out so the frame is
   centred in the space between the top bar and `H - nav - gap - hint room` (room for the
   hint and, when showing, the note), and the hint sits right under the frame. Check it
   with 3-button navigation on the emulator
   (`adb shell cmd overlay enable com.android.internal.systemui.navbar.threebutton`) as
   well as gestures, at the short size; screenshot.
3. **Defect, camera in use.** `bindToLifecycle` does not throw when another app holds the
   camera, the camera is disabled, or too many are open; CameraX reports it later in
   `camera.cameraInfo.cameraState` (`CameraState.Type.CLOSED` with an `error`, or an
   error of `ERROR_CAMERA_IN_USE`, `ERROR_MAX_CAMERAS_IN_USE`, `ERROR_CAMERA_DISABLED`,
   `ERROR_CAMERA_FATAL_ERROR`, `ERROR_OTHER_RECOVERABLE_ERROR` that does not recover).
   Observe it (removed in `finally`) and call the failure callback on an error that
   leaves the camera closed. A recoverable error that CameraX retries is not a failure.
4. **Defect, native library.** `MainActivity.start()` catches `Exception`; an
   `UnsatisfiedLinkError` from loading the core's library is an `Error` and still
   crashes. Catch `Throwable`, rethrowing `CancellationException`.
5. **Hardening, displays.** The rotation listener takes any display's rotation, and its
   first read uses `Display.DEFAULT_DISPLAY`. Use the activity's display
   (`context.display`) and ignore other display ids.
6. **Hardening, mixed frames.** `ScanState.readAll`: a frame that holds the code last
   acted on is ignored whole (no "not Hoard's" note for another code beside it). Host
   test in `ScannerTest`.
7. **Hardening, Try again twice.** The core page's Try again starts one wait at a time
   (ignore taps while one is in flight).
8. **Hardening, rotation between read and action.** If the job that would call `onLink`
   for a `Pairing` event is cancelled before it does (rotation), the code must not stay
   ignored: clear `lastActed` for it (`ScanState.forget(text)` or similar, called when the
   job completes cancelled), with a host test of that method.

The frame's white border over a white picture is filed as an issue, not done here.
