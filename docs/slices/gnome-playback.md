# Slice: gnome-playback

- Track: gnome-viewer, milestone M2
- Design areas: [gnome-screens.md, The viewer](../design/gnome-screens.md#the-viewer)
  (Controls over the media, The two menus, Pointer and keys, The viewer in a narrow
  window, States), [interaction.md, Viewing](../design/interaction.md#viewing),
  [gnome.md, Video and audio](../design/gnome.md#video-and-audio) and Settings,
  [decision 0064](../decisions/0064-gnome-playback-reads-through-the-apps-own-source.md),
  [dependencies.md, GNOME](../design/dependencies.md#gnome),
  [tooling.md](../design/tooling.md) (the dev container, CI's check job),
  [strings.md](../design/strings.md)
- Issues taken: none
- Model: large (Opus). The hardest decision left to the implementer is the source
  element: a GStreamer `BaseSrc` that serves random-access reads from Range requests on
  the core's runtime. It has to keep one response open for sequential reads, follow
  seeks, and unblock on flush and stop without leaking or deadlocking across GStreamer's
  streaming thread, the core's runtime and the GLib main loop. Reviewer: extra large
  (Fable).

## Goal

A video or a sound plays in the GNOME viewer through GStreamer, reading its file
through the app's own `hoard://` source element with the device's token. It has the
control bar, volume, subtitles, the playback menu (speed, audio track, repeat), the
narrow layout, and the page for a file this computer cannot decode. Moving to another
item, leaving the viewer or closing the window stops it.

## Acceptance checks

- [x] **Dependencies and environment.**
  - gstreamer 0.25.4, gstreamer-base 0.25.4 and gstreamer-play 0.25.0 are in
    `hoard-gnome`'s `Cargo.toml`, each with a comment saying what it is for.
  - `.github/workflows/ci.yml`'s check job installs `libgstreamer1.0-dev`,
    `libgstreamer-plugins-base1.0-dev` and `libgstreamer-plugins-bad1.0-dev`.
  - tooling.md lists them for the dev container, with `gstreamer1.0-gtk4`,
    `gstreamer1.0-plugins-good`, `gstreamer1.0-plugins-bad` and `gstreamer1.0-libav`
    to run under cargo.
  - `cargo deny` passes in CI.
- [x] **The source element.** `viewer/source.rs` holds `HoardSrc`, a
      `gst_base::BaseSrc` subclass and a `gst::URIHandler` for the `hoard` scheme. It
      is registered in the process at start (`gst::Element::register(None, "hoardsrc",
      gst::Rank::PRIMARY, …)`).
  - A `hoard://` address is a key into a small registry of what to read: the
    `HttpRequest`, the size, and the thumbnail loader's `HttpClient` and core runtime
    (`Thumbnails` gains what is needed to hand them out).
  - It is seekable with the size known. Sequential reads use one open response
    (`HttpClient::open` with `Range: bytes=N-`). A read at another offset drops the
    response and opens one there.
  - `unlock` and `stop` end a read in flight. A failed request or a short body is a
    `gst::ResourceError::Read` carrying the reason. The request carries the device
    token's header whenever `HttpRequest` has one.
  - Unit tests with `gst::init` and the core's in-memory HTTP client (the
    `http-testing` feature as a dev-dependency) activate the pad in pull mode and
    call `pull_range`. They cover:
    - two sequential reads use one request;
    - a read elsewhere opens a second request with the right `Range`;
    - a read at the end is EOS;
    - a failed response is an error;
    - the request's headers are sent.

    None waits a fixed time.
- [x] **Playing.** `viewer/player.rs` wraps `gstreamer_play::Play`. Its video sink is
      the runtime's `gtk4paintablesink`, made by name, with its `paintable` in a
      `gtk::Picture` as the media, and its signals reach the main loop through
      `PlaySignalAdapter::new` with the default main context. Opening a video or a
      sound starts it playing at once. Until the first frame, the grid's thumbnail
      shows, fitted as the poster is now. Seen under Weston: a video playing and
      advancing.
- [x] **Control bar.** An `osd` bar at the bottom, centred, at most 680 sp wide:
  - play or pause, with the icons and tooltips the design names;
  - the time played, a seek `GtkScale` (dragging seeks) and the length;
  - Volume: a `GtkMenuButton` with a popover holding a mute toggle and a scale; its
    icon goes high, medium, low or muted with the level;
  - Subtitles, only when the item has subtitle tracks: a menu of Off, then each
    track by its language or name;
  - the playback menu;
  - fullscreen.

  The time texts and the volume icon come from pure functions with unit tests ("0:07",
  "1:02:03"). A picture's zoom box does not show for a video or a sound.
- [x] **Playback menu.**
  - Speed: 0.5×, 0.75×, Normal, 1.25×, 1.5× and 2× as radio items. It applies to
    this item only and is Normal again on the next.
  - Audio Track, when the file has more than one.
  - Repeat: off in a new install, remembered in the settings file (group `playback`,
    key `repeat`) with tests in `settings.rs`'s style.
  - With Repeat off, a video or a sound stops at its end on its last frame, and Space
    then plays it from the start. With Repeat on it starts again.
- [x] **Keys and pointer** for a video or a sound:
  - Space plays or pauses;
  - Left and Right seek ten seconds (and no longer step items there);
  - Page Up and Page Down still step items, and Home and End still go to the first
    and last;
  - Up and Down change the volume, and M mutes;
  - F, like F11, is fullscreen;
  - a click on a video plays or pauses it;
  - a double-click is fullscreen, and its two clicks leave playback as it was.

  The key-to-action mapping is a pure function with tests.
- [x] **Hiding.** While a video plays, the header, the controls and the pointer hide
      after three seconds. While it is paused they stay. A sound's never hide. This is
      `shown::hides_chrome` extended with the playing state, with tests.
- [x] **A sound** shows `audio-x-generic-symbolic` on a tinted square, with its title
      and description under it ([viewer-audio](../design/mockups/gnome/viewer-audio.png)).
      The control bar is below it. Screenshot.
- [x] **Waiting.** A wait for the stream of more than a second, at the start or while
      buffering after a seek, shows the `AdwSpinner` over the media.
- [x] **States.** A stream this computer has no decoder for shows Can't Play This
      Video or Can't Play This Sound, with the kind's icon and "It uses AV1, which this
      computer has no decoder for" (the codec from GstPlay's stream info or the
      missing-plugin message). When the codec cannot be named, the body is "This
      computer has no decoder for its format". Any other playback failure is
      Couldn't Load This Item with the reason and Try Again, which starts the player
      again. Previous and next keep working in both. Seen under Weston, with a decoder
      turned off by `GST_PLUGIN_FEATURE_RANK=<decoder>:NONE`.
- [x] **Stopping.**
  - Moving to another item stops what was playing before the next starts.
  - Leaving the viewer stops and drops the player.
  - Closing the window stops it. The window may hide while the app runs in the
    background (gnome.md, Background permission), so this must not rely on the page
    being dropped.

  No GStreamer pipeline outlives its page: a `Drop` sets it to `Null`.
- [x] **Narrow (under 500 sp).** The control bar spans the window and keeps play, the
      times, the seek bar, the playback menu and fullscreen. Volume and Subtitles
      become sections of the playback menu
      ([viewer-more](../design/mockups/gnome/viewer-more.png) (4)). Screenshot at
      420 px.
- [x] **Strings.** Every new string is in `strings/catalog.toml`, reusing existing
      keys. `cargo xtask strings` is regenerated.
- [x] **Documents.** gnome-screens.md (controls, menus, keys, narrow, states) and
      gnome.md (Video and audio, Settings) describe what was built, and each "Left to
      the slices" point this answers is moved into the text.
- [ ] **Tests and CI.** `cargo test -p hoard-gnome` and `cargo clippy -p hoard-gnome
      --all-targets` pass locally, and CI passes on the slice's last code commit.

## Out of scope

- A sound's cover attachment and subtitle files attached to an item: attaching files
  arrives in M3. A sound shows the placeholder, and Subtitles lists only the tracks
  the video file carries.
- Open in Another App… on the Can't Play pages: `gnome-item-actions`.
- Playback in the background, MPRIS, a mini-player or a queue: not in M2.
- The Keyboard Shortcuts dialog's Viewer, Video and Sound sections (#230):
  `gnome-item-actions`.
- Remembering volume or speed between items or sessions: the design keeps volume for
  the session and speed for the item.

## Plan

Read first:
- decision 0064;
- the mockups `viewer-video`, `viewer-audio`, `viewer-menus`, `viewer-more` and
  `viewer-states`;
- `viewer/mod.rs`, `viewer/shown.rs`, `viewer/file.rs` and `grid/thumbnails.rs`
  (the HTTP client and runtime to reuse);
- `crates/hoard-core/src/http/` (`HttpClient::open`, `ResponseBody`, and the
  in-memory client under `testing/`);
- `application.rs`, for where the window hides and where start-up work goes.

1. **Environment.** Install the packages above in the dev container
   (`sudo apt-get install -y --no-install-recommends …`). Add the three dev packages
   to `ci.yml`'s check job and the lot to tooling.md. Add the crates and run
   `cargo deny check` locally for `licenses` only if it is quick; CI runs it in full.
2. **Source element, test-first** (`viewer/source.rs`): registry, then `BaseSrc`
   (`start`, `stop`, `is_seekable`, `size`, `create(offset, length)`, `unlock`,
   `unlock_stop`), then `URIHandler`. Blocking reads on the streaming thread wait
   on a channel fed by a task on the core's runtime (`Core::run` or the runtime's
   handle), cancelled by `unlock`. Read ahead within the open response, never past
   what `create` was asked for plus one chunk.
3. **Pure rules, test-first** (`viewer/playback.rs`): time text, volume icon and
   steps, the speed list, key-to-action for video and sound, end of stream with and
   without Repeat, which controls show by width. Extend `shown.rs` for the playing
   state and the Can't Play page.
4. **Player** (`viewer/player.rs`): `Play` with `gtk4paintablesink`, the adapter's
   signals for state, position, duration, buffering, end of stream, error, warning and
   media info (tracks, codecs). Play, pause, seek, volume, mute, rate and track
   selection.
5. **The page** (`viewer/mod.rs`): the media for a video is the sink's picture. The
   control bar and its popovers and menus go over it in the overlay, with the
   narrow variant by a breakpoint at 500 sp (the page's `AdwBreakpointBin`). The
   sound page, the keys, hiding with the pointer, the spinner and the states.
   Stopping on item change, on pop, and on the window's `close-request` or hide
   (from `window.rs`).
6. **Settings:** `playback_repeat()` and `set_playback_repeat(bool)`.
7. **Strings**, then `cargo xtask strings`.
8. **Look at it.** Headless Weston with `--renderer=pixman` and a 1400 × 1150 output,
   with a library under the scratchpad. Make the test media with the container's
   ffmpeg:
   - a 20-second H.264 and AAC MP4 with two audio tracks and a `mov_text` subtitle
     track;
   - an Opus or MP3 sound;
   - a video whose decoder is then turned off with `GST_PLUGIN_FEATURE_RANK`.

   With no sound device in the container, set the audio sink to a fake one through an
   environment variable read only by the app's debug path, or `GST_AUDIO_SINK` if
   GstPlay honours it; write down which. Take screenshots: a video playing (controls
   shown and hidden), the menus, a sound, Can't Play, and narrow at 420 px. Stop
   Weston, D-Bus and the app afterwards.
9. **Documents** to what was built.

Commit after each step, with **State** and **Next step** kept current. This is a large
slice: if the context runs low, commit and return with the state written down, and a
fresh implementer continues from it.

## Decisions made here

- The source is the app's own `hoard://` GStreamer element reading through the core's
  HTTP client, over the socket for the bundled library (owner, 2026-12-15;
  [decision 0064](../decisions/0064-gnome-playback-reads-through-the-apps-own-source.md),
  gnome.md, Video and audio).
- Dependencies: gstreamer and gstreamer-base 0.25.4, gstreamer-play 0.25.0, and the
  runtime's `gtk4paintablesink` rather than the gst-plugin-gtk4 crate (owner,
  2026-12-15; dependencies.md, GNOME).
- The design change lands in this track's pull request, not as a separate pivot (owner,
  2026-12-15): nothing else in flight used the old line.

- Subtitles start Off; the person picks a track from the menu (owner, 2026-12-15,
  confirming the implementer's choice). In gnome-screens.md, Controls over the media.

## State

Approved by the owner, 2026-12-15.

- Step 1 done: the GStreamer packages are installed in the dev container (with
  `gstreamer1.0-tools` for `gst-inspect-1.0`); `ci.yml`'s check job installs the three
  dev packages; tooling.md lists them; the three crates are in `hoard-gnome`'s
  `Cargo.toml`, and `hoard-core` with `http-testing` as a dev-dependency.
  `cargo deny check licenses bans` passes locally.

- Step 2 done: `viewer/source.rs` holds `HoardSrc` (a `BaseSrc` filling buffers, and
  the `hoard` URI handler), the registry (`register` gives a `Registered` that removes
  its entry when dropped), and `register_element`, called in `main` after `gst::init`.
  `Thumbnails` keeps its `Core` in an `Arc` and hands out a `Source` (`source()`).
  Eight tests pass (`cargo test -p hoard-gnome --bin hoard-gnome source::`), unlock
  and a short body included. A response that has served reads and then fails is opened
  again once at the same offset (the server may drop one left idle while paused).

- Step 3 done: `viewer/playback.rs` (time text, volume icon and steps, speeds and
  their labels, track labels, `play_key`, `seek_target`, `at_end`, `toggle`,
  `placement` by width, `missing_codec`), with tests. `shown.rs`: `Page::Poster` is
  `Page::Playback`, `Page::CantPlay` is new, `FileState` also stands for the player
  (`Fetching` waits for the stream, `Decoded` flows, `CouldNotDecode` is no decoder,
  `CouldNotPlay` another failure), `media_to_play`, and `hides_chrome` takes whether
  it plays. The strings are in the catalog and generated (step 7's part done early).
  `mod.rs` only compiles against them: nothing plays yet.

- Steps 4 to 6 written, not yet seen running: `viewer/player.rs` (GstPlay with
  `gtk4paintablesink`, the adapter's signals as `Event`s over a channel, the missing
  decoder read from the pipeline bus's `message::element`, `HOARD_AUDIO_SINK` in debug
  builds), `viewer/controls.rs` (the bar, the volume popover, the subtitles and
  playback menus as `player.*` actions, the narrow variant), and `mod.rs` (the video
  and sound children of the stack, the second breakpoint at 500 sp, keys, click and
  double-click, hiding with the pointer, the spinner, Can't Play, stopping on item
  change, page drop and `Window::hide`). Settings: `playback_repeat` with a test,
  plumbed through `Window::new` like the details.

- Steps 4 to 9 done (2026-12-15). Seen under headless Weston: videos and a sound
  playing, the controls showing and hiding, the three menus, speed, audio track and
  subtitle track switched, Repeat on and off and remembered, the end on the last frame
  and Space from the start, the keys, the spinner, Can't Play This Video and This
  Sound, Couldn't Load This Item and Try Again, stopping on item change, on going back
  and on closing the window, and narrow at 420 px. Fixed on the way: tracks are chosen
  by stream id (gstreamer-play's `v1_26` feature), a read failure is told by its
  error's details, the bar's popovers are opaque and open upwards, subtitles start
  off, Escape closes an open menu first. gnome-screens.md, gnome.md and
  dependencies.md describe what was built. `cargo test -p hoard-gnome` and `cargo
  clippy -p hoard-gnome --all-targets` pass.

Orchestrator's check (finish-slice), 2026-12-15:
- Step 2: the run on 2aed296 has its flatpak job passed (so the GNOME SDK has
  gstreamer-play), the check job pending; CI runs again after the fixes.
- Step 3: every changed file is accounted for by the plan.
- Step 5: Fable review done; findings below, fixed in this round, not reviewed again.

## Next step

The implementer fixes these, each in this slice's files, with a test where the rule can
be pure, then reports:

1. **Keys with a bar menu open step items.** `viewer/mod.rs:936-964`: while a bar menu
   or the volume popover is open, Left, Right, Page Up/Down, Home and End fall into the
   generic match and step items. While a menu is open, every key but Escape, F9 and
   F11 is the menu's (`Proceed`). Move the "menu open" input into the pure
   `playback::play_key` (or a pure wrapper over the whole key choice) and test it.
2. **A new request for every read that is not exactly contiguous.**
   `viewer/source.rs:217-220`: serve a read from the bytes already buffered when its
   offset falls inside them, and for an offset ahead of the open response's position
   by up to a threshold (say 256 KiB), read and discard forward instead of reopening;
   reopen only behind or beyond that. Tests: a read inside the buffer makes no new
   request; a small skip forward makes none; a read behind makes one; a large skip
   makes one.
3. **A seek after the end plays with the page saying paused.** `mod.rs:1554-1562`,
   `1665-1668`: at the end with Repeat off, pause the player (`player.pause()`), so a
   seek afterwards leaves it paused and Space plays; or follow GstPlay's state events
   for `wants_play`. A pure rule with a test for end → seek → still paused → Space
   plays.
4. **The codec's name from a translated string.** `playback::missing_codec`: name the
   codec from the stream's caps or media info (the missing-plugin message's caps, read
   with `gst_pbutils`-free code: the caps' structure name mapped through a small table
   such as `video/x-av1` AV1, `video/x-h265` H.265, `video/x-vp9` VP9,
   `audio/x-opus` Opus …), not by stripping an English suffix from the localised
   description; with no mapping, the generic body. Tests on the mapping.
5. **A video-kind file with no video stream.** `mod.rs:1324-1336`: when the media info
   says there is no video stream, show the sound page (placeholder, title,
   description) instead of waiting forever for a first frame.
6. **Teardown on the main thread.** `player.rs:206-209`: `Player::drop` sets `Null` and
   joins GstPlay's thread on the main thread; check whether `gtk4paintablesink` can
   need the main thread during that state change (read its source or the docs), and
   if it can, avoid the join on the main thread (drop on a worker, or release without
   joining). Under Weston, step through several videos quickly (Page Down repeated)
   and confirm no hang.
7. **Hardening and tests** in `source.rs`:
   - Test the reopen-once: a served read, a failing body, a good second response
     gives two requests, the second at the read's offset; a second failure is an
     error. Test that a response failing before it served anything is not retried.
   - Test a 200 at a non-zero offset (error) and at offset 0 (accepted).
   - Test a tail read `(size-2, 8)` giving 2 bytes.
   - Test that reads work again after `unlock` then `unlock_stop`.
   - Test that a stop mid-read releases the body.
   - Test that `start` gives NotFound once `Registered` is dropped.
   - Check a 206's `Content-Range` against the offset asked for; a mismatch is an
     error.
   - Break the `Shared` → `Open` → `Task` → `Arc<Shared>` cycle on dispose as well as
     on `stop()`.
   - Hold the `Source` in an `Arc` rather than cloning it per read.
   - Shift+F and Shift+M: either drop the dead arm or accept them; say which.

Then `cargo test -p hoard-gnome`, `cargo clippy -p hoard-gnome --all-targets`, `cargo
fmt --all`; commit; report each item with what shows it fixed. Weston only for items
1, 3 and 6; stop everything afterwards.
