# Slice: android-background-playback

- Track: android-viewer, milestone M2
- Design areas: [android-screens.md, "Playing with Hoard out of sight"](../design/android-screens.md#playing-with-hoard-out-of-sight);
  [android.md, "The app's structure"](../design/android.md#the-apps-structure) (the
  **Playback** paragraph of "The viewer"); [dependencies.md](../design/dependencies.md#android)
  (Media3 1.11.1, already chosen)
- Issues taken: none
- Model: large. The hardest decision left to the implementer is a security check: opening
  the exported session to Android's media controls, headphones and the notification
  without letting any other app read the device's token, the library's address, a file's
  URL or a request header, and without letting a foreign controller make the player fetch
  anything. Beside it, protocol state: the player's claim across a viewer that is covered
  by a page, returns, or leaves the back stack. Reviewer: extra large (Fable), asked to
  check the security points below one by one.

## Goal

A sound, and a video's sound, play on with Hoard out of sight while the viewer is the open
screen, with Android's media controls in the notification and on the lock screen,
headphone and Bluetooth buttons, and the design's behaviour with calls and other players,
and nothing the session publishes or admits lets another app read the token, the library's
address, a URL or a header.

## What Media3 1.11.1 does (read from its source, tag `1.11.1`, 2026-12-15)

The plan rests on these; the reviewer checks the code against them.

- **The platform session** (the framework `MediaSession` Media3 keeps inside, which the
  notification, the lock screen, Bluetooth and a car use) publishes, from the current
  item, whatever any holder of its token can read: `mediaId`, the `MediaMetadata` text
  fields, `artworkUri` (as `ART_URI`, `ALBUM_ART_URI`, `DISPLAY_ICON_URI`), the artwork
  bitmap, every `MediaMetadata.extras` value that is text or a whole number, and
  `requestMetadata.mediaUri` (as `MEDIA_URI`). It never publishes `localConfiguration`
  (the item's URI). It publishes the queue (each item's `artworkUri`, `requestMetadata.mediaUri`
  and extras) only when the media notification controller is given `COMMAND_GET_TIMELINE`.
  This happens whether or not `onConnect` admits anyone (`MediaSessionLegacyStub`,
  `LegacyConversions`).
- **A Media3 controller in another process** gets each `MediaItem` without
  `localConfiguration`, but with `mediaId`, `MediaMetadata` (artwork URI and bytes, extras)
  and `RequestMetadata`. One in the app's process gets the whole item.
- **Controllers through the platform session** (Bluetooth AVRCP, a car, an app with the
  token) reach `onConnect` with their real package and uid and `controllerVersion` 0;
  `com.android.systemui` skips `onConnect` and gets the media notification controller's
  commands. The platform session's actions are those commands intersected with the
  player's: `COMMAND_PLAY_PAUSE` → play/pause; `COMMAND_SEEK_BACK`/`_FORWARD` →
  rewind/fast-forward; `COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM` (with
  `COMMAND_GET_CURRENT_MEDIA_ITEM`) → the seek bar.
- **The media notification controller** is the app's own, in its process
  (`isMediaNotificationController`: the app's package, not a platform controller, and a
  connection hint `MediaNotificationManager` sets). The app's package-and-uid rule admits it.
- **Media buttons** from headphones reach `onMediaButtonEvent` without `onConnect`; the
  default handling plays, pauses, and treats a double press of the headset button as next.
  With no `MEDIA_BUTTON` receiver in the manifest, on API 31+ a button reaches only a live
  session (nothing restarts the app).
- **Artwork**: the session's `BitmapLoader` decodes `artworkData` when present, else fetches
  `artworkUri` with a plain data source and no headers. The notification and the platform
  metadata both use it.
- **`replaceMediaItem`** with an item that differs only in `mediaMetadata` updates in place
  without preparing again, also for the `MergingMediaSource` that side-loaded subtitles
  make (`MergingMediaSource.canUpdateMediaItem` asks the main source, at index 0).
- **`onTaskRemoved`** by default stops only when nothing plays; the service stays in the
  foreground for ten minutes after a pause (`setForegroundServiceTimeoutMs`); the
  notification shows while the player has an item and is not idle.
- **Audio focus** (`setAudioAttributes(…, true)`): a transient loss (a call) pauses and
  the regained focus resumes; a permanent loss (another player) pauses and stays paused.
  `setHandleAudioBecomingNoisy(true)` pauses when headphones are unplugged.
  `setWakeMode(C.WAKE_MODE_NETWORK)` needs `WAKE_LOCK`.

## The security rules (each one is an acceptance check and a review point)

1. **No header, token or URL in anything the session hands out.** A `MediaItem` the viewer
   sets carries its URI and subtitle URIs only in `localConfiguration` (which no other
   process sees), and `mediaId`, `MediaMetadata` and nothing else: no `RequestMetadata` at
   all, no `MediaMetadata.extras`, no `artworkUri`. Headers stay in `PlaybackFiles`, as now.
2. **Only the title, the library's name and the cover reach the platform session.**
   `MediaMetadata` holds `title` (the viewer's title for the item), `artist` (the library's
   name, as the frame shows it), `artworkData` (below) and the media type; `mediaId` stays
   the item's id and attempt (an id, no address).
3. **Artwork through the app.** The cover attachment of a sound, else the item's thumbnail,
   is fetched by the app's own Coil `ImageLoader` with the attachment's or thumbnail's
   request headers, scaled down to at most the session's bitmap limit (cap 512 px on the
   long side), compressed (PNG or JPEG) and put into `artworkData`; the item is then
   updated in place with `replaceMediaItem` (same `localConfiguration`, only
   `mediaMetadata` changed), only if it is still the current item. The session gets a
   `BitmapLoader` of the app's that decodes data and **refuses every URI**
   (`loadBitmap(uri)` fails), so nothing is fetched from a URI even if one slipped in.
4. **Media3 controllers: the app only.** `onConnect` admits a Media3 controller only from
   the app's package under its uid (as now; this admits the media notification controller).
   The media notification controller is given exactly the commands below.
5. **Platform controllers: play, pause and seek only** (owner, 2026-12-15). A controller
   through the platform session (`controllerVersion` 0, any package) is admitted with only
   `COMMAND_PLAY_PAUSE`, `COMMAND_SEEK_BACK`, `COMMAND_SEEK_FORWARD`,
   `COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM`, `COMMAND_GET_CURRENT_MEDIA_ITEM`,
   `COMMAND_GET_METADATA` and `COMMAND_STOP`, and no session commands: nothing that sets,
   adds or replaces an item, so it cannot point the player at a URL, and `PlaybackFiles`
   refuses any URL the viewer did not set in any case.
6. **No queue.** Neither the notification controller nor a platform controller gets
   `COMMAND_GET_TIMELINE`, so the platform session publishes no queue.
7. **No restart from outside.** No `MEDIA_BUTTON` receiver and no `onPlaybackResumption`:
   a button or a controller cannot start the app or set an item when no viewer has.

## Acceptance checks

- [ ] **What is published** (emulator, a sound and a video with a cover or thumbnail, from
      the emulator's library): while each plays, `adb shell dumpsys media_session` and
      `adb shell dumpsys notification --noredact` show the item's title and the library's
      name, and neither output contains `http`, the library's host or port, `Bearer`,
      `Authorization` or any header name the core sends; recorded in the slice file.
- [ ] **Rules 1 to 6 hold in code**: a JVM test of the pure rules (below) for each, and the
      reviewer's check of `PlaybackService`, `mediaItemOf` and the metadata update against
      them.
- [ ] **Out of sight**: a sound plays on with the screen off and with the app in the
      background (Home), and so does a video's sound; coming back shows the video's
      picture again (emulator: `dumpsys media_session` state `PLAYING` after
      `input keyevent KEYCODE_HOME` and `KEYCODE_SLEEP`; the picture seen on return).
- [ ] **The media controls**: while something plays or is paused in the viewer, the
      notification and the lock screen show the title, the library's name beneath, the
      cover or the video's thumbnail, play and pause, ten seconds back and forward
      (`ICON_SKIP_BACK_10`, `ICON_SKIP_FORWARD_10`) and the seek bar, and no next or
      previous; a tap on them returns to the viewer; they go when the viewer moves to
      another item that is not a video or a sound, or closes (emulator, screenshots of the
      shade and the lock screen).
- [ ] **Buttons**: `adb shell input keyevent KEYCODE_MEDIA_PLAY_PAUSE` (and
      `KEYCODE_HEADSETHOOK`) plays and pauses with the app out of sight (emulator).
- [ ] **Focus and noise**: the player takes audio focus, pauses on becoming noisy, and holds
      a wake lock while playing (`setAudioAttributes(…, true)`,
      `setHandleAudioBecomingNoisy(true)`, `WAKE_MODE_NETWORK`, `WAKE_LOCK` in the
      manifest; code read by the reviewer). Another player taking the sound pauses Hoard and
      it stays paused (emulator, if another app that plays can be had there; else not
      verified). A call resuming it, and unplugging headphones: not verified on the
      emulator; listed for the owner's phone.
- [ ] **Pausing without restarting**: going from the details to a tag or collection, and
      Open in another app, pause what is playing; returning to the viewer leaves it paused
      at its place and does not start it again by itself; if another viewer played
      something meanwhile, returning sets the item anew at its start, paused (JVM test of
      `PlayerClaims`; emulator).
- [ ] **Stopping**: moving to another item stops what played, closing the viewer stops it,
      and removing the app from the recent apps stops the sound and the controls
      (emulator: `dumpsys media_session` after swiping the task away).
- [ ] No pause at `ON_STOP` remains, and `android.md`'s Playback paragraph and the classes'
      KDoc describe this slice's behaviour (diff read).
- [ ] `./gradlew :app:testDebugUnitTest --tests 'dev.beaw.hoard.ui.viewer.*'` passes locally;
      the whole check passes in CI on the slice's last code commit.

## Out of scope

- Android Auto, Wear and other Media3 controllers from other apps: refused, as the design
  asks for none.
- Playback resumption (a media button or "resume" from the system starting Hoard with no
  viewer open, `onPlaybackResumption`, a `MEDIA_BUTTON` receiver): not in the design.
- A mini-player, a queue, picture-in-picture: the design has none in M2.
- What the controls show on a phone that refuses Hoard notifications, and the picture
  coming back at once on a phone: observations for the owner's phone (android-screens.md,
  "Left to the slices").
- When Android destroys the activity out of sight while the process lives (rare; the
  "Don't keep activities" developer option), the viewer's view model is cleared, which
  releases as that viewer and stops the sound; the restored viewer sets its item anew and
  plays it once seen (android.md, "Playback"). Keeping the sound through it is not built
  here.

## Plan

Files are under `android/app/src/main/kotlin/dev/beaw/hoard/ui/viewer/` unless named.
Follow the patterns there: pure rules with no Android types in `Playback.kt` and
`PlayerClaims.kt` with JVM tests beside the existing ones; Android code only wires them.

1. **Admission and commands** (`Playback.kt`, pure). Replace `admitsController` with
   `controllerAccess(packageName: String, uid: Int, platform: Boolean, ownPackage: String, ownUid: Int): ControllerAccess`,
   `enum class ControllerAccess { App, PlayPauseSeek, Refused }`: the app's package under
   its uid and not platform → `App`; any platform controller → `PlayPauseSeek`; anything
   else → `Refused`. `val PLATFORM_COMMANDS: Set<Int>`: the seven `Player.COMMAND_*` of
   rule 5 (compile-time constants, so the JVM test may name them). Tests in `PlaybackTest`:
   own app; another package; the own package under another uid; a platform controller of
   another package and of the own package; that `PLATFORM_COMMANDS` holds no
   `COMMAND_SET_MEDIA_ITEM`, `COMMAND_CHANGE_MEDIA_ITEMS`, `COMMAND_GET_TIMELINE`,
   `COMMAND_SEEK_TO_NEXT*`/`PREVIOUS*`, `COMMAND_SET_*`.
2. **What the session shows** (`Playback.kt`, pure). `data class NowPlaying(val title: String, val library: String, val artwork: ArtworkSource?)`
   and `ArtworkSource(url, headers)`; `nowPlayingOf(view: ViewerView, library: String): NowPlaying?`
   (a `Sound` page's cover attachment, else the item's thumbnail request; null for a page
   that does not play), and `artworkScale(width: Int, height: Int, limit: Int): Pair<Int, Int>`
   (fits the long side to `min(limit, 512)`, never enlarges). Tests: title and library;
   cover before thumbnail; no artwork when neither; scaling.
3. **The media item** (`Controls.kt`). `mediaItemOf(request, nowPlaying)` sets
   `MediaMetadata` (title, artist, media type music or video, no extras, no artwork URI)
   and nothing in `RequestMetadata`; `withArtwork(item, bytes)` copies the item with
   `artworkData` (`PICTURE_TYPE_FRONT_COVER`). KDoc names rules 1 to 3.
4. **The library's name for the viewer.** The viewer reads it as `LibraryFrame` does
   (`shell.name.ifEmpty { entry.name }`, `About.kt`'s pattern over `core.libraries()` and
   the shell's states), in `ViewerViewModel` as a `StateFlow<String>`; an empty string until
   known. JVM test in `ViewerViewModelTest` if the view model's fakes allow it, else the
   pure function that picks the name.
5. **Artwork** (`ViewerScreen.kt` or a small `Artwork.kt`). After an item is set, load its
   `NowPlaying.artwork` with `HoardApplication.imageLoader` (an `ImageRequest` with the
   headers, `size` from `artworkScale`, `allowHardware(false)`), compress it off the main
   thread, and `replaceMediaItem(0, withArtwork(current, bytes))` only if the player's
   current `mediaId` is still the request's. A failure leaves the controls without a
   picture.
6. **`PlaybackService`.**
   - `onConnect`: by `controllerAccess` (platform = `controller.controllerVersion == 0`,
     Media3's `LEGACY_CONTROLLER_VERSION`). `App` → for the media notification controller
     (`session.isMediaNotificationController(controller)`), an accepted result with
     `PLATFORM_COMMANDS` as its player commands and media button preferences: a seek-back
     `CommandButton` in `SLOT_BACK` (`ICON_SKIP_BACK_10`, `COMMAND_SEEK_BACK`, "Back 10
     seconds") and a seek-forward one in `SLOT_FORWARD` (`ICON_SKIP_FORWARD_10`,
     `COMMAND_SEEK_FORWARD`, "Forward 10 seconds"), from the catalog's existing
     `viewer_back_10` and `viewer_forward_10` strings (widen their notes to the notification); for the viewer's own
     controller, everything as now. `PlayPauseSeek` → accepted with `PLATFORM_COMMANDS` and
     no session commands. `Refused` → reject.
   - Remove the `onMediaButtonEvent` override (Media3's default handling) and the
     `onUpdateNotificationAsync` override (Media3's notification).
   - `setBitmapLoader` with the app's loader of rule 3 (decodes data, fails every URI).
   - `setSessionActivity`: an immutable `PendingIntent` to `MainActivity`
     (`singleTask`, so the task comes forward with the viewer on its back stack; no extras).
   - `ExoPlayer`: `setAudioAttributes(…, true)`, `setHandleAudioBecomingNoisy(true)`,
     `setWakeMode(C.WAKE_MODE_NETWORK)`; `WAKE_LOCK` in `AndroidManifest.xml`. No
     notification permission is asked for.
   - `onTaskRemoved`: `pauseAllPlayersAndStopSelf()` always (and clear the items), so
     removing the app stops the sound and the controls.
7. **The claim across pages** (`PlayerClaims.kt`, `PlaybackConnection.kt`,
   `ViewerScreen.kt`, `ViewerViewModel.kt`). Add `PlayerClaims.cover(by)`: the viewer `by`
   is covered by a page but stays on the back stack, so what it plays pauses (a new `pause`
   callback) and it keeps the claim. `unclaim(by)` stays the stop. The view model's
   `onCleared` unclaims (a covered viewer popped without coming back stops what it held;
   `PlayerUsers.release` gains the viewer, or the view model calls the connection's
   `unclaim` through a small interface the tests fake). In `ViewerScreen`: the
   `DisposableEffect`'s dispose calls `cover` when the viewer is still on the back stack
   (`ViewerExits.onStack`, as `leave` reads it) and `unclaim` otherwise (never during a
   turn); **remove the `ON_STOP` pause**; Open in another app pauses
   (`openInAnotherApp` in the screen's handler, before the model's). On coming back, the
   existing `LaunchedEffect` finds the same `mediaId` and sets nothing, so the item stays
   paused at its place; when another viewer replaced the item, it sets the item anew and
   does not play (`playAnew` gains `play: Boolean`; a returning viewer passes false, a
   newly shown item true). Tests in `PlayerClaimsTest`: cover pauses and keeps the claim
   without stopping; claim by another viewer while covered, then the first claims again;
   unclaim after cover stops; release with a covered claim stops.
8. **Docs.** Rewrite `android.md`'s **Playback** paragraph to the present (what is admitted
   with which commands and why, what the platform session shows, artwork through the app,
   focus, noise, wake lock, task removal, cover and return, no `ON_STOP` pause); update the
   KDoc of `PlaybackService`, `PlaybackConnection`, `PlayerClaims` and the comments in
   `ViewerScreen` that say "android-background-playback turns those on". Add what the
   emulator showed to android-screens.md's findings with the date.
9. **Emulator run**, one build, the emulator only for it, stopped after: the checks marked
   emulator above, recording `dumpsys` greps and outcomes in this file's State, and the
   screenshots (shade, lock screen) saved under
   `/home/daitarou/.config/Claude/side-session-notes/local_fd40f66f-7b46-4f28-b99a-59732c9640b5/android-viewer-shots/`
   for the pull request.

## Decisions made here

- Controllers through the platform session (Bluetooth, a car, the lock screen, an app
  with the session's token) may play, pause and seek, and nothing else; only the app's own
  Media3 controllers get more (owner, 2026-12-15; android-screens.md, "Playing with Hoard
  out of sight").
- Implementer large, reviewer extra large, for the security check (owner, 2026-12-15;
  roadmap line changed from medium).
- Coming back to a viewer whose item another viewer replaced sets it anew at its start,
  paused: the design's "does not start it again by itself" read for that case
  (orchestrator; android.md in step 8).

## State

Approved by the owner, 2026-12-15.

2026-12-15, implementer: steps 1 to 9 built and committed. The viewer's JVM tests pass
(`./gradlew :app:testHttpTestingUnitTest --tests 'dev.beaw.hoard.ui.viewer.*'`, 125 tests:
the unit tests run on the `httpTesting` build type, `testBuildType`, so `testDebugUnitTest`
does not exist). The artwork is in `Artwork.kt` (`artworkBytes`, `BytesOnlyBitmapLoader`);
what the viewer set last is the view model's `lastSet`, so a returning viewer knows its own
request; `PlayerUsers.release(by)` carries the viewer.

Emulator run (API 37, `hoard-api37`, debug build `-Pabis=x86_64`, a server of dc6110b on
port 4697 through `adb reverse`, a library of an MP3 with a cover attachment put into the
database by hand, since no API makes one yet, and an AV1 video; the emulator's H.264 decoder
fails, as android-playback found):

- What is published: `dumpsys media_session` while the sound and the video played: metadata
  `description=tone.mp3, bazzite, null` and `clip-av1.mp4, bazzite, null` (title, library's
  name), custom actions "Back 10 seconds" and "Forward 10 seconds", no queue
  (`queueTitle=null, size=0`), `mediaButtonReceiver=null`. `dumpsys notification --noredact`:
  `android.title` the title, `android.text` the library's name, `android.largeIcon` a bitmap
  (126x126 for the cover, 126x70 for the thumbnail). Neither output matched `http`,
  `127.0.0.1`, `localhost`, `4697`, the host's LAN or tailnet address, `bearer`,
  `authorization`, `content-type`, `accept`, `event-stream` or `/api/` (case-insensitive, 0
  lines each, both items).
- Out of sight: after `KEYCODE_HOME` and after `KEYCODE_SLEEP`, `PLAYING` with the position
  moving, `ExoPlayer:WakeLockManager` partial wake lock held, for the sound and the video;
  the video's picture was there on return (screenshot).
- Media controls: shade and lock screen (lock screen turned on for it with `locksettings
  set-disabled false`, and back off after) show title, library's name, cover or thumbnail,
  play/pause, ten seconds back and forward, seek bar, no previous or next; the forward button
  moved the position by about +10 s and the back one by about -10 s; a tap on the card
  brought the viewer back (`topResumedActivity` MainActivity, still playing). They went on
  moving to an image and on closing the viewer.
- Buttons: `KEYCODE_MEDIA_PLAY_PAUSE` and `KEYCODE_HEADSETHOOK` each paused and played again
  with the screen locked.
- Focus: Google Photos (opened on another video) took transient focus: Hoard paused and
  resumed when Photos closed (transient focus, as a call). A player taking focus for good: not
  seen. A call and unplugging headphones: not verified; for the owner's phone.
- Pausing without restarting: the Demo tag chip from the details paused the video
  (`PAUSED`, position 87007) and back to the viewer left it `PAUSED` at 87007 with its picture;
  opening the sound from the tag's page over it played the sound, and coming back to the
  first viewer after that viewer closed set the video anew at 0, `PAUSED`. Open in another app
  paused it (Photos opened the file) and coming back left it paused.
- Stopping: moving to another item and closing the viewer stopped what played; removing the
  task from the recent apps while playing removed the session, the notification and the
  service.
- Found and fixed: Media3 starts the service when something plays and never stops it when
  the item is cleared, so after the viewer closed the service stayed started and its session
  listed. `PlaybackService.onUpdateNotificationAsync` now stops the service once the player
  has no item, after each notification update (a stop from the player's own listener came
  before a late notification update that started it again); seen: after closing, no session
  and no service.
- Screenshots: `android-viewer-shots/background-*.png` in the side-session notes.

2026-12-15, orchestrator (finish-slice): step 1, the checks are shown by the emulator record
above and its screenshots (seen: shade and lock screen with title, library's name, picture,
ten seconds back and forward, seek bar, no previous or next); not rerun, to spare the
machine. Not verified: a call resuming, unplugging headphones, a player taking focus for
good, anything on a real phone. Step 3, scope: every changed file is the plan's. Step 4,
documents: android.md and android-screens.md match the code; decision 0066 records the
constraint the design rests on (what the framework session publishes). Step 2: CI running on
de440de. Step 5: Fable review running.

CI on de440de: every job passed (run 49718510254). Fable review done: findings B1 to B9
below; B1, B2, B3, B5, B8 (as far as it can run on the JVM) and B9 go back to the
implementer; B4 and B6 are documents plus an issue; B7 dropped (the override is sound and
recorded).

2026-12-15, implementer, the review's findings: B1 to B9 fixed in code and documents, the
emulator rerun still to do. B1: the session's player is `PublicErrorsPlayer`
(`PublicErrors.kt`), errors cut to code and top-level message (Media3 1.11.1's
`PlaybackException.toBundle` checked with `javap`: code, timestamp, message, extras, the
cause's class name and message); each listener is wrapped in `CutErrors` with every
callback written out, since Kotlin's `by` does not forward Java default methods (seen with
`javap`: only the two overridden ones were in the class), and `PublicErrorsTest` checks none
is missed and that those it can call on the JVM reach the listener unchanged. B2: the service is not exported; `onGetSession` refuses
what `controllerAccess` refuses. B3: `LastSet` (in `Playback.kt`, tested) replaces the
view model's request; clearing the player clears it for playing but keeps the choices made
for the item, as before the slice. B5: one effect keeps the current item's metadata up
(`mediaItemOf` plus the picture) whenever it differs. B8: `publicItemOf`/`PublicItem` hold
rules 1 and 2 and are tested; `withArtwork` is tested on the JVM except whole-metadata
equality (Media3's `MediaMetadata.equals` calls Android's `TextUtils`); `mediaItemOf` itself
cannot run on the JVM (`Uri.parse`). B9: Media3 1.11.1's `MediaSession.Builder.build` does
wrap a given loader in `SizeLimitedBitmapLoader` and `CacheBitmapLoader`
(`ensureBitmapLoaderIsSizeLimited`), so the KDoc now says that and that the bytes are
already within the limits. B4/B6 in android.md and Out of scope. Viewer JVM tests: 132,
0 failures.

## Next step

The implementer has fixed the review's findings (State); next it reruns the emulator checks
marked below and records them.
Files under `android/app/src/main/kotlin/dev/beaw/hoard/ui/viewer/` unless named.

- **B1 (security).** `controllerVersion` is the caller's word: a Media3 controller from any
  app that says library version 0 is taken for a platform controller and admitted with
  `PLATFORM_COMMANDS` (`PlaybackService.kt`, `platform = controllerVersion == 0`). Admitted,
  it gets `PlayerInfo`, including the player's error, whose bundle (check
  `PlaybackException.toBundle` in 1.11.1) carries the cause's message: OkHttp's "Failed to
  connect to /host:port" is the library's address. Fix both halves: (a) B2's unexported
  service leaves only holders of the platform token able to reach the session at all; (b)
  the session's player is a `ForwardingPlayer` (around the `ExoPlayer`, given to
  `MediaSession.Builder`) that reports every error as a new `PlaybackException` with only the
  error's code and its own top-level message, no cause and no extras, both from
  `getPlayerError` and in every listener callback that carries one (`onPlayerError`,
  `onPlayerErrorChanged`, and `onEvents`' player if Media3 reads the error from it), so no
  controller, the viewer's included, gets a cause. The viewer's `failureOf`/`playErrorOf` use
  only the code and the message, so nothing changes for it; check the decoder error's
  `Format(…)` is in the top-level message (it is how `decoderMimeOf` reads it). KDoc and
  android.md say why.
- **B2 (security).** The exported service hands the platform session token to every app:
  `onBind` answers `android.media.browse.MediaBrowserService` with the legacy browser binder,
  whose `onGetRoot` connects a version-0 controller, and `onStartCommand` takes
  `ACTION_MEDIA_BUTTON` from any app. The media controls do not need the export (the
  notification controller is in the app's process; the shade, the lock screen, Bluetooth and
  buttons use the framework session's token, which the system hands out). Fix: `android:exported="false"`
  on `PlaybackService`, and `onGetSession` returns null for a controller that is not the
  app's package under its uid or a platform controller (the media-button placeholder, own
  package with an unknown uid, gets null; check it does not break buttons, which come
  through the framework session). Correct the manifest comment, android.md ("The session is
  exported…") and decision 0066 (`docs/decisions/0066-…`, not yet merged, so edit it): the
  service is not exported; who can reach the session is the app and holders of the framework
  session's token.
- **B3 (defect).** In one viewer: video X plays, swipe to an image (the player is stopped and
  cleared), swipe back to X: X waits paused at 0, since `lastSet` still names X. Fix: clear
  `ViewerViewModel.lastSet` when the viewer clears the player (`request == null` branch of
  `ViewerScreen`), so only a viewer whose own item was displaced by another viewer comes back
  paused. JVM test where the view model allows it.
- **B5 (hardening).** The title and the library's name are fixed when the item is set; the
  library's name starts as "" and arrives later, so a viewer that sets its item in its first
  frame shows no name, ever, when the item has no artwork. Fix: one effect keyed on the
  request's id, `nowPlaying` and the artwork bytes replaces the current item's metadata in
  place (`mediaItemOf(request, nowPlaying)` plus `withArtwork` when the bytes are there,
  `replaceMediaItem`, only while the current media id is the request's), so a late library
  name or a rename reaches the controls.
- **B8 (missing test).** Rules 1 to 3 have no test of `mediaItemOf`/`withArtwork`. A
  `MediaItem` cannot be built in a JVM test without Android (`Uri.parse`). If it can be made
  to run (e.g. a pure function listing what an item carries, tested), add it; otherwise say
  so in the report and the reviewer's reading plus the `dumpsys` check stand.
- **B9.** `BytesOnlyBitmapLoader`'s KDoc says Media3 limits the decoded size; for a custom
  loader the limit is only `artworkBytes`' (at most 512 px). Say that.
- **Documents for B4 and B6** (no code): android.md says what the code does when Android
  destroys the activity out of sight (the covered viewer's model is cleared, which stops the
  sound; the restored viewer sets its item anew and plays it) and that returning to a
  covered viewer after **any** other viewer was opened over it (one that showed only an image
  included, since its claim and its leaving stop the player) sets the item anew at its start,
  paused. Fix the slice file's "Out of scope" line on the destroyed activity to match.
- **Emulator, after the fixes** (one build, the emulator only for it, stopped after): the
  shade and lock-screen controls still appear and work, `KEYCODE_MEDIA_PLAY_PAUSE` and
  `KEYCODE_HEADSETHOOK` still play and pause out of sight, the `dumpsys` greps still find
  nothing, `dumpsys package dev.beaw.hoard` (or the debug id) shows the service not
  exported, B3's swipe away and back plays X again, and the controls show the library's
  name. Record outcomes here.
