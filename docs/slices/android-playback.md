# Slice: android-playback

- Track: android-viewer, milestone M2
- Design areas: [android-screens.md, "Video", "Sound", "The menu"](../design/android-screens.md#video),
  "Touch" (a video's tap and double tap, the seek bar), "The viewer with a mouse" (Space, a
  click), "The viewer's states" (can't play, a video that plays as a sound), "Left to the
  slices that build it" (the player's controls, turning the screen);
  [interaction.md, "Viewer and details"](../design/interaction.md#viewer-and-details);
  [android.md, "The app's structure"](../design/android.md#the-apps-structure) ("The
  viewer"); [core.md](../design/core.md) (`ViewerFile`, `ViewerItem.subtitles`, `cover`);
  [dependencies.md](../design/dependencies.md#android) (Media3)
- Issues taken: none
- Model: large. The hardest decisions left to the implementer are the player's lifetime
  across the viewer's pages, a `MediaSessionService` and the activity (one player, handed
  from item to item, never playing an item no longer shown), telling a decoder failure and
  a picture-only failure from a stream failure, and the gestures shared with the viewer's.

## Goal

A video or a sound item plays in the viewer from a Media3 player held by a media session
service, with the design's controls, the menu (subtitles, speed, audio track, repeat),
Turn, and the page for a video or a sound this device cannot decode.

## Acceptance checks

- [ ] A video starts playing, with its sound, when its item is shown, drawn by Media3's
      `PlayerSurface`; moving to another item stops it (and starts the next if it is a
      video or a sound); closing the viewer stops it (emulator).
- [ ] The controls: a 56 dp round play or pause button in the middle (`play_arrow` "Play",
      `pause` "Pause", `replay` "Play again" at the end), 40 dp round buttons either side
      (`replay_10` "Back 10 seconds", `forward_10` "Forward 10 seconds"), and a row at the
      bottom above the gesture bar: time played, a `Slider`, the length, and Turn at the end
      for a video; dragging the slider seeks and the time follows the thumb; a drag that
      starts on the slider seeks and does not page or close (emulator; JVM test of the time
      text).
- [ ] A tap on a video shows or hides the title bar, the controls and Android's bars
      together; while it plays they hide by themselves after three seconds; while it is
      paused, while a menu is open and while the slider is held they stay (JVM test of the
      rule; emulator).
- [ ] A double tap on the start or end half of a video goes back or forward ten seconds,
      with the number shown briefly on that side; a video does not zoom (emulator).
- [ ] A wait for the stream of more than a second shows a progress ring over the picture,
      at the start and whenever playing stalls (JVM test of the rule on given times;
      emulator with a throttled or paused server if it can be made, else not verified).
- [ ] The screen stays on while a video plays and not while it is paused (emulator:
      `dumpsys power` wake locks, or the window flag).
- [ ] A sound: the cover attachment when the item has one, otherwise `music_note` on a
      tinted square (280 dp, 16 dp corners), the title and description beneath in two lines
      at most, and the same controls without Turn, play, back and forward above the seek
      row; its title bar and controls do not hide (emulator).
- [ ] The menu, for a video or a sound, before "Open in another app": Subtitles (when the
      video has any: the track in use or "Off"; lists "Off" and each track by language or
      name, from the file's tracks and the item's subtitle attachments), Speed ("Normal" or
      the speed; 0.5×, 0.75×, Normal, 1.25×, 1.5×, 2×; for this item only), Audio track
      (when the file has more than one; each by language or name), Repeat (a tick when on;
      off in a new install and remembered on this device). A submenu shows its choices in
      the same menu under a first row that goes back (`arrow_back` and the item's name);
      the one in force has a tick; choosing closes the menu (JVM test of the menu model;
      emulator with a file of two audio tracks and an embedded subtitle track).
- [ ] With Repeat off a video or a sound stops at its end on its last frame and the button
      reads "Play again"; with Repeat on it starts again (emulator).
- [ ] Turn (`screen_rotation`, "Turn") turns the screen to the other way up without turning
      the phone and holds it there until pressed again or the viewer moves to another item
      or closes; then the phone's own turning applies again; absent on a sound, in a window
      that shares the screen, and on a device whose smallest width is 600 dp or more (JVM
      test of where it is offered; emulator).
- [ ] A video or a sound this device cannot decode is the page "Can’t play this video" or
      "Can’t play this sound" with the kind's icon, "It uses <format>, which this device has
      no decoder for" (or "This device has no decoder for it") and Open in another app; a
      video whose picture cannot be decoded but whose sound can plays as a sound with
      `videocam_off` on the tinted square and "This device can’t show the picture" under the
      title; a stream that fails otherwise is "Couldn’t load this item" with Try again (JVM
      test of the failure mapping; emulator with a file of an unsupported codec if one can
      be found or made, else not verified).
- [ ] With a mouse, Space plays or pauses and a click on the video plays or pauses (emulator
      with keyboard; the click if a pointer can be made, as in `android-viewer`).
- [ ] The player lives in a `MediaSessionService` declared in the manifest for media
      playback (`foregroundServiceType="mediaPlayback"`, the foreground-service
      permissions), reached through a `MediaController`; the viewer pauses what plays when
      the app goes out of sight (playing on out of sight is `android-background-playback`).
      Turning the phone keeps the item and its place in it (emulator).
- [ ] The JVM tests named in the plan pass in CI on states, gates and given times, with no
      fixed waits; the `android` job passes on the slice's last code commit.
- [ ] `android.md`'s "The viewer" describes the player, the service and the controls as
      built; `android-screens.md`'s "Left to the slices" records what was found for the
      player's controls, a decoder failure's format name, and turning the screen.

## Out of scope

- Playing with Hoard out of sight, Android's media controls in the shade and on the lock
  screen (their title, library, artwork and actions), headphones, audio focus, calls and
  other players, pausing on a chip or Open in another app, removing the app from Recents:
  `android-background-playback`.
- Picture-in-picture, a volume slider, a mute button (none in M2).
- Zooming a video (none in M2).

## Plan

Follow the viewer's patterns (`ui/viewer/`): rules with no Android types in their own file
with a JVM test, Compose apart; strings from `strings/catalog.toml`, reusing what exists
(`viewer_no_decoder_named`, `viewer_no_decoder`, `viewer_load_failed`, `try_again`,
`open_in_another_app`) and, for new keys, the names `gnome-viewer` uses on its branch for
the same text (`viewer_play`, `viewer_subtitles`, `viewer_subtitles_off`, `viewer_speed`,
`viewer_speed_normal`, `viewer_speed_value`, `viewer_audio_track`, `viewer_repeat`,
`viewer_cant_play_video`, `viewer_cant_play_sound`), so the catalogs merge; icons copied
as vector drawables.

1. **Dependencies** (`android/app/build.gradle.kts`): `androidx.media3:media3-exoplayer`,
   `media3-session`, `media3-datasource-okhttp`, `media3-ui-compose`, all 1.11.1 (the
   owner's choice, 2026-12-15). Opt in to `@UnstableApi` where used, narrowly.
2. **The service** (`ui/viewer/PlaybackService.kt` or `playback/`): a `MediaSessionService`
   holding one `ExoPlayer` built with an `OkHttpDataSource.Factory` over
   `HoardApplication`'s one `OkHttpClient`, and its `MediaSession`; declared in the manifest
   with `foregroundServiceType="mediaPlayback"`, `FOREGROUND_SERVICE` and
   `FOREGROUND_SERVICE_MEDIA_PLAYBACK`, and the session service intent filter. The player's
   own handling of audio focus, becoming noisy and wake locks stays off in this slice (the
   next slice turns it on). The viewer connects with a `MediaController` (its
   `ListenableFuture` awaited with a listener on the main executor; no new dependency) for
   as long as a viewer is on the back stack, and releases it when none is.
3. **What plays** (`ui/viewer/Playback.kt`, no Android types, `PlaybackTest`): from the
   viewer's state, the `MediaItem` to set (the file's URL, the core's headers as the
   request's headers through the data source, the media type, the subtitle attachments as
   `SubtitleConfiguration`s) or none; a change of item (by id) replaces it and resets speed
   and Turn; a picture, an Other or a state page plays nothing. The page mapping extends
   `viewerPage`: `Video`, `Sound(cover)`, `SoundOfVideo` (picture undecodable),
   `CannotPlay(kind, format)`, and stream failures as `Failed` with Try again.
   - `failureOf(error)`: a Media3 `PlaybackException` (decoder init failed, decoding
     format unsupported or exceeds capabilities, or the renderer reports the format
     unsupported in `Tracks`) → `CannotPlay` with a format name made from the track's
     `sampleMimeType` (a table: `video/av01` AV1, `video/hevc` HEVC, `video/x-vnd.on2.vp9`
     VP9, `audio/opus` Opus, `audio/flac` FLAC, `audio/ac3` AC-3, `audio/eac3` E-AC-3, and
     so on; null when not known); a video whose video group is unsupported while its audio
     is → `SoundOfVideo`; I/O and HTTP errors → the no-answer failure with Try again.
     Record in android-screens.md what Media3 actually reports.
   - `controlsShown(playing, paused, menuOpen, seeking, sinceTouchMs)` (the three-second
     hide), `ringShown(waitingSinceMs, nowMs)` (more than a second), `timeText(ms)`
     ("1:05", "1:02:03"), `turnOffered(kind, inMultiWindow, smallestWidthDp)`,
     `turnedOrientation(current)` (upright to its side, its side to upright).
   - The menu model: `playbackMenu(tracks, attachments, speed, repeat)` → rows (Subtitles
     only with any, Audio track only with more than one, Speed, Repeat) and each submenu's
     choices with the one in force; labels by language (the locale's display name) or the
     track's label or name.
4. **The controls** (`ui/viewer/Controls.kt`, Compose): `PlayerSurface` from
   `media3-ui-compose` for a video, fitted like a picture; the buttons, the seek row and
   Turn as the acceptance checks say, from Media3's state holders
   (`rememberPlayPauseButtonState`, the progress state) or the player's listener if those
   do not fit; the ring; the double-tap ten seconds with the number shown briefly; the
   sound's cover or square with title and description. Keep the screen on with
   `Modifier.keepScreenOn()` while a video plays.
5. **The viewer's gestures and bars**: a video's tap toggles the bars and the controls
   together; the auto-hide follows `controlsShown`; a sound's bars and controls never hide;
   the double tap on a video is the ten seconds, not zoom; a drag that starts on the slider
   is the slider's (the viewer's swipe down and the pager ignore it); Space and a click on
   the video play or pause.
6. **The menu**: the title bar's `DropdownMenu` gains the playback rows before "Open in
   another app", with in-menu submenus (a first row `arrow_back` and the item's name, a
   tick on the one in force, `chevron_right` on a row with choices). Speed is set on the
   player for this item only. Repeat is `RepeatStore` (SharedPreferences `view`, key
   `repeat`, false until set), like `DetailsOpenStore`, with a JVM test, applied as the
   player's repeat mode (one item).
7. **Turn**: the activity's `requestedOrientation` set to the other way up while held, and
   back to unspecified when pressed again, when the item changes, when the viewer closes;
   hidden where `turnOffered` says no (`isInMultiWindowMode`,
   `Configuration.smallestScreenWidthDp >= 600`). Record what Android does in
   android-screens.md.
8. **Out of sight (this slice)**: the viewer pauses at `ON_STOP` and does not resume by
   itself; `android-background-playback` replaces this.
9. **Strings and icons**: the keys above, "This device can’t show the picture", "Play
   again", "Pause", "Back 10 seconds", "Forward 10 seconds", "Turn", the number shown on a
   double tap ("10"); icons `play_arrow`, `pause`, `replay`, `replay_10`, `forward_10`,
   `screen_rotation`, `videocam_off`, `check` (if not there), `arrow_back`.
10. **Tests** (JVM, `android/app/src/test/kotlin/dev/beaw/hoard/ui/viewer/`): `PlaybackTest`
    (the media item from a state and when it changes, `failureOf` for each case,
    `controlsShown`, `ringShown`, `timeText`, `turnOffered`, `turnedOrientation`, the menu
    model with no subtitles, one audio track, several of each, labels), `RepeatStoreTest`.
    States and given times only; no fixed waits. Locally run only these classes and the
    app's build when it must be seen; stop Gradle and the emulator after.
11. **Docs**: android.md's "The viewer" gains the player, the service and the controls;
    android-screens.md's "Left to the slices" records the three points of the last
    acceptance check.

## Decisions made here

- Media3 1.11.1 (`media3-exoplayer`, `media3-session`, `media3-datasource-okhttp`,
  `media3-ui-compose`), over 1.12.0-rc01 and Android's `MediaPlayer` (owner, 2026-12-15;
  [dependencies.md](../design/dependencies.md#android)).

## State

Approved by the owner, 2026-12-15.

Planned 2026-12-15. Implementer (Opus) dispatched.

- 2026-12-15/16: the first implementer was cut off by a usage limit mid-way (no commit). Its work is
  kept in the commit "Playback: work in progress" (not pushed): `Playback.kt`, `PlaybackService.kt`,
  `PlaybackConnection.kt`, `RepeatStore.kt`, a start of `Controls.kt`, icons, strings, `PlaybackTest`,
  `RepeatStoreTest`, and changes to the viewer's logic, view model, navigation and application. Not
  known to compile or pass.
- 2026-12-16: the implementer resumed. The viewer screen draws the video and sound pages, the
  controls, the ring, the menu's playback rows, Turn, the auto-hide, Space and a click; the service
  is in the manifest. The app compiles and `PlaybackTest`, `RepeatStoreTest` and `ViewerLogicTest`
  pass locally. Nothing has been seen on the emulator yet.
- 2026-12-16: all the viewer's JVM tests pass locally. Every acceptance check was seen on the
  emulator (API 37) with test media made by the host's ffmpeg (AV1 videos, since the emulator's
  H.264 decoder fails under its software GPU; MPEG-2 and AC-3 files for the can't-play pages); the
  controls now stay their full three seconds after a menu, dialog or seek closes. android.md "The
  viewer" and android-screens.md ("Video", "Left to the slices") describe what was built and found.
  Implementer done; waiting for the orchestrator's checks and review.

- 2026-12-16, orchestrator (finish-slice): scope: every changed file is accounted for by the plan.
  Accepted departures: `ContentFrame` on a texture view (the picture follows the grow, shrink and swipe
  down) and the app's own `Player.Listener` in place of `PlayerSurface` and Media3's state holders;
  text subtitles drawn by the app; the service's notification suppressed until the next slice;
  `controlsShown` without `paused`; `playbackMenu` without attachments; `failureOf` reading tracks;
  `doubleTapSeek`, `decoderMimeOf`, `PlayerUsers`, `turned` in saved state; the extra strings. Review
  (Fable) done: findings P1-P14 below, with the implementer.

- 2026-12-16, implementer (review round): P1-P14 fixed in "Playback review: keep the token in the
  app, ..." and the docs in "Playback review: describe the session's guard, ...". New pure rules with
  tests: `PlaybackFiles`/`filesOf`, `admitsController`, `keepsChoices`, `playErrorOf`, `DRAWN_SUBTITLES`,
  `failureOf(settled)`, `subtitleType`'s fallback, `keptPlayFailure`, `PlayerClaims` (new
  `PlayerClaimsTest`), the view model's acquire and release. The viewer's JVM tests pass locally (115).
  Seen on the emulator: playback and subtitles through `PlaybackFiles`, no token in `dumpsys
  media_session`, media keys from the shell ignored while playing and while out of sight, the double
  tap right after opening, the auto-hide not carried to a picture while a tap's hiding is, the end and
  a Space pause showing the controls, the slider seeking once on release, Try again after a stream
  failure keeping the speed, a held Space toggling once. Not seen: P3's mouse moves (the shell's
  injected mouse moves are refused by Android's input dispatcher on API 37, and the emulator has no
  mouse device), P4's controller connecting while stopped, P5 (no bitmap-subtitle file at hand), P7's
  previous-item tracks, P8's attachment headers (no file with a side subtitle here). Waiting for the
  orchestrator's checks.

## Next step

The orchestrator checks the review round (P1-P14 below, fixed; see State) and closes the slice.

- P1 (high, security). The device's bearer token is readable by any app: the core's headers ride in
  `MediaItem.requestMetadata.extras`, which `toBundle()` sends to any controller, and the exported
  session accepts every controller (no `onConnect`). Fix both: `onConnect` rejects any controller whose
  package/uid is not the app's own (the next slice admits the system's media-notification controller);
  the headers never enter the `MediaItem` (an in-process map, keyed by `mediaId` or URL, that the data
  source reads); a foreign `setMediaItem`/`onAddMediaItems` can no longer clear or change them, nor make
  the player fetch an arbitrary URL. Test the header map and the connection rule where they are pure;
  bring android.md's Playback paragraph to the new mechanism.
- P2. A video's click and double-tap seek use handlers captured at first composition
  (`pointerInput(rtl)`): when the controller connects after the page composed, the double tap shows
  "10" without seeking and a click does nothing. Use `rememberUpdatedState` (or key on the callbacks).
- P3. With a mouse over a playing video the bars flicker every 3 s while the pointer keeps moving (a
  Move does not refresh `lastTouch`); and the pointer-idle rule hides a paused video's controls and the
  slider while it is held. A pointer move refreshes the timer; the idle hide follows `controlsShown`
  (paused, menu, dialog and slider held keep them).
- P4. Playback can start out of sight: `playAnew` runs when the controller connects even with the
  activity stopped. Start (and resume) only while the viewer is at least started; a media key reaching
  the session out of sight must not start it in this slice (P1's restriction, or the commands the
  session allows until the next slice).
- P5. Bitmap subtitle tracks (PGS, VobSub: `application/pgs`, `application/vobsub`, and any other the
  app does not draw) are offered and show nothing. Leave tracks the app cannot draw out of the menu.
  Test in the menu model.
- P6. The auto-hide writes the user's "bars hidden" flag, which carries to the next item: a picture after
  a video opens with its bars hidden, a video's end leaves "Play again" hidden. The auto-hide is
  transient and is not carried; the controls show again on `ENDED` and on a pause (Space or a click).
  Moving to another item starts with the bars as the user last set them by a tap.
- P7. A failure can be judged from the previous item's tracks (the controller masks the item but not
  `currentTracks`), and `playFailure` is not cleared when the item changes (a transient stream failure on
  A stays after A → B → A). Judge tracks only once the new item is `READY`/`ENDED` or its tracks have
  changed since it was set; clear a stream failure on item change. Test.
- P8. Subtitle attachments get the main file's headers and the library's media type as-is: use each
  attachment's own request headers (through P1's map), and fall back to the file name's extension when
  the media type is one Media3 does not parse (`text/plain`, `application/octet-stream`). Test.
- P9. Docs: dependencies.md's Media3 row still says `PlayerSurface` and Media3's state holders; say
  what is used. android.md says what returning to the viewer does today (from a place over it, or
  after the activity is destroyed in the background: the item starts again from the beginning and
  plays), for the next slice to change.
- P10. `PlaybackConnection.acquire`: a failed connection leaves `future` set and `player` null with no
  retry, and no `onDisconnected`, so a dead session leaves a released controller in `player`. Retry on
  the next `acquire` after a failure; clear on disconnect. Test with the rule split from the controller.
- P11. Tests: `ViewerViewModel` acquires once and releases in `onCleared` (a fake `PlayerUsers`); the
  claim rules (`claim`/`unclaim`/`claimedBy`, release at zero users) split out and tested; `playErrorOf`'s
  code mapping; `decoderMimeOf` with a track label containing a comma (fix the split).
- P12. Space acts on key repeats (holding it toggles again and again) and is taken in the preview pass,
  so a focused button or chip no longer takes Space on a video or sound. Ignore repeats; let a focused
  control have Space first.
- P13. The slider sends a `seekTo` for every drag delta (a network seek each). The time follows the
  thumb while dragging; seek on release (or throttled).
- P14. Try again resets the speed and track choices though the item is the same ("for this item only"):
  keep them on a retry of the same item.
