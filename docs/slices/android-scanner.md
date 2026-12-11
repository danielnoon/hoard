# Slice: android-scanner

- Track: android-pairing, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md#scanning) (Scanning,
  The first screen, When pairing does not work, Colours),
  [android.md](../design/android.md) (Destinations, The pairing flow),
  [dependencies.md](../design/dependencies.md) (Android)
- Model: medium (Sonnet). The screen and its rules are designed; what is left is binding
  CameraX to the screen's lifecycle and feeding its frames to zxing-cpp, which follow
  CameraX's and zxing-cpp's documented samples, and the camera permission, which follows
  the local-network page's pattern. Reviewer: large (Opus).

## Goal

Scan a code opens a scanner that reads a pairing code with the camera and goes on to
the confirmation, with the torch, a note for a code that is not Hoard's, and a page
when the camera is refused.

## Acceptance checks

- [ ] `cargo xtask check` passes.
- [ ] Host JVM, `ScannerTest`: a decoded text that is a pairing link is acted on; any
  other text gives the note, which goes after three seconds (a test clock); while a
  code is acted on, further frames are ignored; the same not-Hoard's text read again
  while its note shows does not restart the three seconds.
- [ ] Host JVM, `PairingStackTest`: a look from the scanner pushes the confirmation or
  page over the scanner, and back from either returns to the scanner; Scan another
  code from a page of a link from another app leaves that link's entries and opens the
  scanner (on a device with no camera, Pair with a link); Scan a code twice does not
  push two scanners.
- [ ] Device test on the emulator (`ANDROID_SERIAL=emulator-5554`): zxing-cpp decodes a
  QR image of a pairing link to the same text.
- [ ] The merged manifest declares `android.permission.CAMERA` and
  `android.hardware.camera.any` as not required.
- [ ] On the emulator, with screenshots: Scan a code asks for the camera; allowed, the
  scanner shows the camera's picture full screen, dark, with the 250 dp frame and
  "Point the camera at the pairing code", Close at the start of the top bar, no torch
  (the emulated camera has none); Close returns to the first screen. Refused, the
  page ("Hoard can’t use the camera", Allow camera, Paste a link instead); Allow camera
  asks again; after the second refusal it reads Open settings and opens Hoard's page in
  Android's settings; returning with the camera allowed starts the scanner. At 840 dp
  wide the picture fills the window. If the emulator's virtual scene can be given a
  QR code as its poster and brought into view, a Hoard code and a code that is not
  Hoard's are scanned there too; if not, the implementer says so.
- [ ] On the owner's phone, with the owner, after the rest passes: the orchestrator
  installs the debug build and shows QR codes on the desktop's screen; a Hoard invite's
  code vibrates, dims under "Checking the code…" and reaches the confirmation (a LAN
  address prompts for the local network over the scanner); a code that is not Hoard's
  shows the note for three seconds while scanning goes on; the torch turns on and off;
  the camera refused shows the page.

## Out of scope

- The scanner opened from the account list's Pair with another library: the account
  list is a later slice's.
- Codes in other formats than QR: zxing-cpp is asked for QR only.
- A picture from the gallery: not in the design.

## Plan

1. Dependencies (owner's choices, 2026-12-10), in `android/app/build.gradle.kts`:
   `androidx.camera:camera-core`, `camera-camera2`, `camera-lifecycle`,
   `camera-compose`, all 1.7.0; `io.github.zxing-cpp:android:3.2.2` (it declares
   camera-core 1.6.2, which Gradle raises to 1.7.0). dependencies.md's Android table
   already has their rows (written with the plan).
2. Manifest: `<uses-permission android:name="android.permission.CAMERA" />` and
   `<uses-feature android:name="android.hardware.camera.any" android:required="false" />`.
3. Navigation (`ui/Destinations.kt`, `ui/pairing/PairingStack.kt`,
   `ui/HoardNavigation.kt`):
   - A new key `@Serializable data object Scanner : NavKey`.
   - Rename `PairingOrigin.FirstScreen` to `PairingOrigin.Scanner`, and the docs that
     name it.
   - The first screen's Scan a code pushes `Scanner` unless it is on top.
   - A look from the scanner is shown with `showLook(link, looked,
     PairingOrigin.Scanner, replace = false)`, over the `Scanner` entry, so
     `leavePairing(Scanner)` returns to it as it returns to `PairWithLink` today.
   - A page's second button ("Scan another code") for origin `External`: a new plain
     function `MutableList<NavKey>.scanAnother(hasCamera: Boolean)` in
     `PairingStack.kt`, which leaves the External entries as `leavePairing` does and
     then pushes `Scanner`, or `PairWithLink` with no camera; the page reads "Try
     another link" for External on a device with no camera. Back and the arrow keep
     `leavePairing`.
4. `ui/pairing/Scanner.kt`, no Android types, tested on the host:
   - `class ScanState(private val now: () -> Long)`: `fun read(text: String): ScanEvent?`
     returns `ScanEvent.Pairing(text)` once for a text that is a pairing link
     (`pairingLinkAddress(text) != null`), and nothing after it until `resume()`;
     a text that is not one sets `notHoards = true` until three seconds after the first
     time it was read; the screen asks `notHoardsShowing()` each frame or ticks a
     `LaunchedEffect` timer. Exact shape is the implementer's; the rules are the
     acceptance check's.
5. `ui/pairing/ScannerScreen.kt`, the scanner, always in the dark scheme
   (`HoardTheme(dark = true)` or the dark dynamic scheme the theme gives), filling the
   window (not `PairingColumn`):
   - The camera: `ProcessCameraProvider.awaitInstance(context)`, `bindToLifecycle` with
     the composition's `LocalLifecycleOwner`, `CameraSelector.DEFAULT_BACK_CAMERA`, a
     `Preview` whose `SurfaceRequest` goes to `CameraXViewfinder` (camera-compose; tap
     to focus and pinch to zoom are its own), and an `ImageAnalysis` with
     `STRATEGY_KEEP_ONLY_LATEST` whose analyzer is zxing-cpp's `BarcodeReader` set to
     QR only, on a single background executor, closing each `ImageProxy`. Unbound when
     the screen leaves composition. Follow CameraX's Compose guide and zxing-cpp's
     Android sample.
   - Over it: a square frame 250 dp wide in the middle, "Point the camera at the
     pairing code" beneath it, and the not-Hoard's note ("This isn’t a Hoard pairing
     code", the existing string) under the frame while it shows.
   - Top bar over the picture, transparent: `close` (says "Close") at the start, which
     pops the scanner; `flashlight_on` / `flashlight_off` (says "Torch") at the end
     only when `CameraInfo.hasFlashUnit()`, toggling `CameraControl.enableTorch`.
   - A pairing link: a short vibration (`HapticFeedbackType` or `Vibrator` one-shot,
     whichever needs no permission), then `ScannerViewModel` (an `Attempt`, as
     `PairWithLinkViewModel`) looks at it with the local-network `ask`, while the
     picture dims under a ring and "Checking the code…" (the existing string); its
     outcome is shown with `showLook(…, Scanner, …)`. Back during the check cancels it
     and scanning goes on, as for a link from another app.
   - The camera permission at the moment of use: on entering, when `CAMERA` is not
     held, the screen asks with `rememberLauncherForActivityResult(RequestPermission())`.
     Refused: in place of the picture, a page like the pairing pages: `photo_camera`,
     "Hoard can’t use the camera", "Allow the camera to scan a code, or pair with a
     link", a filled "Allow camera" and a text "Paste a link instead" (the existing
     string), which pushes `PairWithLink` over the scanner. Allow camera asks again;
     it reads "Open settings" (the existing string) by `showOpenSettings` with its
     own `rationale-seen` key for the camera in the same `SharedPreferences`, and opens
     `Settings.ACTION_APPLICATION_DETAILS_SETTINGS`; `ON_RESUME` with the camera held
     starts the scanner.
6. Strings in `strings/catalog.toml`, sentence case, `label = true` on titles and
   buttons: `scanner_hint` "Point the camera at the pairing code", `close` "Close",
   `torch` "Torch", `camera_refused_title` "Hoard can’t use the camera",
   `camera_refused_body` "Allow the camera to scan a code, or pair with a link",
   `allow_camera` "Allow camera". Regenerate with `cargo xtask strings`.
7. Icons, copied as vector drawables from google/material-design-icons as the
   dependencies row says: `close`, `flashlight_on`, `flashlight_off`, `photo_camera`.
8. Tests: `ScannerTest` and the new `PairingStackTest` cases on the host; an
   instrumented `QrDecodeTest` in `androidTest` decoding a QR image of a pairing link
   with zxing-cpp (the image made with zxing-cpp's writer if its Android API has one,
   else a PNG in `androidTest` assets with the command that made it in the test's
   comment).
9. Documents: android.md (Destinations: `Scanner`, the renamed origin; the pairing
   flow: the scanner and Scan another code; a "The scanner" bullet: CameraX binding,
   zxing-cpp, the camera permission), android-screens.md where what was built differs,
   dependencies.md, tooling.md if the emulator's virtual scene can show a code.

## Decisions made here

- **CameraX 1.7.0** for the camera (owner, 2026-12-10), over Camera2 by hand.
- **zxing-cpp 3.2.2** for reading codes (owner, 2026-12-10), over 3.2.1, whose author
  flagged a regression it brought, and over ZXing's Java core 3.5.4.
- **The phone check** (owner, 2026-12-10): with the owner, scanning codes shown on the
  desktop's screen, after the emulator checks.
- **Scan another code on a page of a link from another app** (owner, with the plan,
  2026-12-10): opens the scanner over what was under that link's entries; on a device
  with no camera it reads "Try another link" and opens Pair with a link. Written into
  android-screens.md (When pairing does not work).

## State

Built and tested; documents updated. Host tests `ScannerTest` (4) and `PairingStackTest` (9)
pass; `QrDecodeTest` passes on the emulator. Emulator screenshots in
`/tmp/claude-1000/s/843517606481/scratchpad/shots/scanner/`. Not done: scanning a code
from the emulator's virtual scene (the posters cannot be brought into view headless).

Finish-slice (orchestrator, 2026-12-11): host tests rerun (ScannerTest 4, PairingStackTest
9, all pass); the merged manifest declares CAMERA and camera.any not required; the
screenshots match the design, except that the status bar's icons are dark over the
always-dark scanner (invisible on the refused page). Scope matches the plan
(`PairingProblemScreen`'s `hasCamera` and `HoardTheme`'s `dark` are the plan's steps 3
and 5). android.md and tooling.md match. Process change (owner, 2026-12-11): no local
`cargo xtask check`; CI reports it. Review on Opus: defects R1–R8 below, fixed now. To be filed at close: no scrim
under Close, Torch and the hint over a bright picture; a code still in view read again
on returning to the scanner (a design question); rotation during a check vibrates twice;
analysis resolution for a small code; a 180° turn may leave the preview upside down; the
scanner's layout under 330 dp high; no vibration with the system's touch feedback off; a
page for a camera that cannot be opened. Dropped: the refused page not kept to the
column at 840 dp (the scanner fills the window by design).

## Next step

The implementer fixes R1–R8, test-first where there is logic (`ScanState`,
`PairingStack`), runs the host tests and `QrDecodeTest` on `emulator-5554` (no
`cargo xtask check`: CI reports it), rechecks on the emulator what can be seen there
(R1 by revoking the camera with `pm revoke` after allowing it, then relaunching; R2;
R6 with a screenshot of the refused page in light mode), keeps State current and
reports. The phone stays the orchestrator's.

- **R1. A revoked camera gives a black scanner** (`ScannerScreen.kt` ~108–166): after
  the camera was allowed, revoked in settings (the process dies) and the app reopened,
  `asked` is restored true, so nothing asks and no page shows. Rule: whenever the camera
  is not held and no request is in flight, the screen either asks (first time in this
  composition) or shows the refused page; a restored `asked` must not leave it blank.
- **R2. A double tap on Close crashes** (`HoardNavigation.kt` ~121): the second tap,
  during the 700 ms fade, pops `FirstPairing` and Navigation 3 throws on an empty stack.
  Close pops only when the top is `Scanner`. The same guard for the other arrows in that
  file that call `removeLastOrNull` (Pair with a link's and the confirmation's): pop
  only when the top is that screen's key.
- **R3. Scanning resumes while the scanner fades out** (`ScannerScreen.kt` ~141,
  `LaunchedEffect(idle) { if (idle) scan.resume() }`): after a look's outcome is
  consumed the scanner is still composed and STARTED for the crossfade, so the code in
  view is read and looked at again, possibly in a loop, or its outcome is pushed again on
  returning. Resume only when a check is cancelled (back during the check) and when the
  scanner entry is shown again after being covered, not on every idle.
- **R4. No back camera crashes** (`ScannerScreen.kt` ~313): `hasCamera` is
  `FEATURE_CAMERA_ANY`, but binding uses `DEFAULT_BACK_CAMERA` and an exception from
  `bindToLifecycle` or `awaitInstance` is uncaught. Use the back camera when there is
  one, else the first available; catch a failure to open the camera, log it under the
  `Pairing` tag, and leave the scanner (Close still works) rather than crash.
- **R5. The torch icon goes out of step** (`ScannerScreen.kt` ~113, ~189–197): the
  icon is local state; CameraX turns the torch off when the camera closes (Home, screen
  off). Drive the icon from `cameraInfo.torchState`, and the tap from it.
- **R6. Dark status-bar icons over the always-dark scanner**: invisible on the refused
  page when the system is light. While the scanner is shown, the bars' icons are light
  (`WindowInsetsControllerCompat.isAppearanceLightStatusBars = false` and the navigation
  bar's likewise), restored when it leaves.
- **R7. Two equal `Scanner` keys** (`PairingStack.kt` `scanAnother`, `openScanner`): e.g.
  scanner → Paste a link instead → a link from another app → its page → Scan another
  code gives [FirstPairing, Scanner, PairWithLink, Scanner], two entries sharing saved
  state and ViewModels, which the file's own rule forbids. When a `Scanner` entry is
  already in the stack, Scan another code returns to it (popping what is above it)
  instead of pushing another. Test.
- **R8. Only the first code in a frame is considered** (`ScannerScreen.kt` ~308): a Hoard
  code beside another QR code may never be acted on. Give every decoded text in the
  frame to `ScanState`, a pairing link winning over others. Test in `ScannerTest`.
