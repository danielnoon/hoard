# Slice: gnome-animations

- Track: formats-clients, milestone M2
- Design areas: [gnome.md](../design/gnome.md#images),
  [gnome-screens.md](../design/gnome-screens.md) (The viewer),
  [dependencies.md](../design/dependencies.md) (Images),
  [tooling.md](../design/tooling.md) (Build environment)
- Issues taken: #227
- Model: medium; the hardest decision left is where the frame task is stopped and started,
  for which the picture's load and the player's stop are the patterns

## Goal

A GIF and an animated WebP play in the GNOME viewer, over and over, from the moment they
are opened until they are left, and Space or a click pauses them.

## Acceptance checks

- [ ] An item of `ItemKind::Animation` shows its frames in order, each for its own delay,
      and starts again after the last (unit tests on the frame task with a scripted source
      of frames; seen with a GIF and an animated WebP in the running app under Weston).
- [ ] A frame with a delay of 10 ms or less shows for 100 ms, as browsers do (unit test).
- [ ] A frame that comes late shows at once, and the frames after it keep their delays
      without racing to catch up (unit test).
- [ ] Zoom and position stay as the person set them while frames change (unit test on
      `picture.rs`, or on what it calls).
- [ ] Moving to another item, leaving the viewer and closing or hiding the window stop the
      frames, and no further frame is asked for; a window shown again plays on (unit test on
      the task's drop; the rest by reading the code).
- [ ] Space, and a click on the picture, pause an animation on the frame it shows and
      resume it; while paused no frame changes. A double-click is fullscreen and leaves it
      playing or paused as it was. A drag that pans does not pause. On a still picture
      Space and a click do nothing (unit tests on the pause and on the rule of what a key
      or a click does; the gestures seen under Weston where they can be driven, else listed
      as not verified).
- [ ] An animation whose frames cannot be had shows its first frame by the way still
      pictures are decoded; if that fails too it is Can't Show This Image. A frame that
      fails later leaves the last one standing (unit tests).
- [ ] A still picture is decoded as before.
- [ ] CI's check job and Flatpak build pass with the new system packages.

## Out of scope

- A pause button, a sign over the picture that it is paused, a progress bar, and the
  video's other keys (seek, volume, F).
- Following the desktop's Reduced Motion setting: issue to file.
- A GIF's own count of loops: every animation repeats for as long as it is shown.
- Tiles in the grid stay still, and Copy takes the first frame.
- The ghosting of some lossy animated WebPs, which is the runtime's loader's (image-webp
  0.2.4; fixed in 0.2.5): an issue to look again when the runtime updates.
- APNG and other animations: the library converts them to animated WebP.

## Plan

1. **Dependencies.** In `hoard-gnome`: `libglycin-rebind` 0.2.0 and `libglycin-gtk4-rebind`
   0.2.0 (MIT; default features), renamed to `gly` and `gly_gtk`. They link the system's
   `glycin-2` and `glycin-gtk4-2`. Add `libglycin-2-dev` and `libglycin-gtk4-2-dev` to CI's
   check job beside the GTK packages, and to the dev container (`sudo apt-get install -y
   --no-install-recommends`). tooling.md's Build environment names them, and
   `glycin-loaders` and `bubblewrap` for playing an animation under cargo.
2. **`viewer/animation.rs`**, new, in two parts:
   - with no GTK and no glycin: `shown_for(delay_us: i64) -> Duration` (10 ms or less is
     100 ms) and `play(source, show)`, an async function that asks `source` for the next
     frame while the one on screen is showing, waits until that one's time is over, and
     calls `show`. The time of a frame counts from when it was shown. It ends when the
     source fails. `source` is a small trait, `Frames`, with one async `next`. A `Pause`
     shared with the page (a flag and what wakes the task) holds it: the task looks at it
     when a frame's time is over, waits there while it is set, and shows the next frame
     once it is lifted;
   - `Glycin`, which is `Frames` over `gly::Loader::for_bytes`, `load_future`,
     `next_frame_future`, `Frame::delay` (microseconds) and `gly_gtk::frame_get_texture`.
     glycin decodes a frame at a time in its own sandboxed process, and goes back to the
     first after the last by itself.
3. **`viewer/file.rs`**: for an animation `load` first asks `Glycin` for the first frame.
   `Answer` gains `Animated { first, frames }`; where the first frame fails, `decode` as
   for a still picture. Whatever is not an animation goes the way it does now.
4. **`viewer/mod.rs`**: `arrived` with `Animated` sets the picture as `Decoded` does and
   starts the frame task (`glib::spawn_future_local`), whose handle the page keeps. The task
   is aborted, and the source dropped with it, wherever `loading` is and in
   `stop_playback`, which today returns early without a player. It holds the page weakly.
   A window shown again fetches and plays the animation anew, through the map handler, as a
   video plays again.
5. **Pausing**, in `viewer/mod.rs`: Space (`KP_Space` too, no modifier) in the key handler
   and a click on the picture toggle `Pause` while an animation plays. A click acts on each
   press as the video's `play_click` does, so that a double-click toggles twice and goes
   fullscreen; a drag that pans or a pinch must not toggle, so where the video's gesture
   acts on the press this one acts on the release of a press that did not become a drag.
   Another item starts playing, whatever the last one was.
6. **`viewer/picture.rs`**: `set_frame(texture)` replaces the texture, keeps the zoom and
   queues a draw. A frame of another size than the first is drawn in the first's place.
7. **Tests** wait for the frame they check, never for a time. The scripted source's delays
   are what the task waits for; a test of lateness gives `play` its clock, or tests the
   rule as a plain function of the times.
8. **See it.** Under headless Weston in the dev container, with a scratch library or the
   development copy and never the owner's: a GIF with uneven delays and an animated WebP
   play; stepping quickly through ten animations leaves no glycin process behind once the
   viewer is closed.
9. **Design files.** gnome.md's Images: what is built, in place of "shows its first frame
   until", with the ghosting and its cause. gnome-screens.md: a line in the viewer's
   section, and the keys and clicks as built. dependencies.md's Images row: the two crates with versions, licence and date,
   the owner's choice of 2026-12-24, and what was ruled out: the glycin crate (4.0.5, about
   90 crates), `image` (0.25.10, decodes in the app's own process), GStreamer (the GNOME 51
   runtime cannot decode an animated WebP) and gdk-pixbuf's animations (deprecated in 2.44).
   The open question in docs/design/README.md goes.

## Decisions made here

- The library is glycin's own C library, `libglycin`, through its Rust bindings (owner,
  2026-12-24, over the `image` crate and the glycin crate): dependencies.md, gnome.md.
- Space and a click pause and resume an animation, as they do a video (owner, 2026-12-24,
  over playing without a pause): interaction.md, gnome-screens.md.

## State

Approved by the owner, 2026-12-24, with pausing added. All nine steps are built; the
crate's tests and clippy pass. Seen under Weston (playback) and through GTK's broadway
backend (Space, click, double-click, drag, zoom, stepping) on 2026-12-24.

Reviewed once, 2026-12-24 (Opus); the findings to fix are under Next step. Dropped: on an
animation Space no longer presses a focused button, and a changed address or a window
shown again starts it anew at fit (as videos do, and as planned).

## Next step

The five findings below are fixed (2026-12-24). See them in the running app, then push.
Nothing else of the slice is open but CI.

1. **A press becomes a drag only past GTK's drag threshold** (`picture.rs`,
   `connect_drag_update`). On a zoomed picture the first motion claims the sequence, which
   cancels the page's click: a click with a pixel of movement does not pause, and a
   double-click whose second click moves leaves the animation toggled and may miss
   fullscreen. Claim and pan only once the drag's offset has passed the threshold
   (`drag_check_threshold` on the widget), and from then on for the rest of that press; the
   picture then follows the pointer without a jump.
2. **A drag out and back is a drag.** The picture remembers, as it does a pinch, that the
   press passed the threshold, fitted or zoomed, and `media_released` asks that instead of
   comparing the press's and the release's positions; `pressed_at` goes if nothing else
   needs it.
3. **Trashed or gone while the animation is still loading** (`mod.rs`, `take`): the load is
   dropped too, with `stop_loading` and the same condition `stop_playback` uses. Put that
   condition in one pure function in `shown.rs` used by both places, with a test over
   playing, fetching, and a still picture that is fetching.
4. **A press counts only if an animation was showing when it began**, so a press on the
   thumbnail that is released after the first frame came does not pause it.
5. **No spinner timer runs while the window is hidden** (`wait_for`): the map handler
   already draws again, which starts it.

Tests: the rules above as pure functions where they can be; what only the running app can
show (the claim reaching the page's click) seen through broadway with a click that moves a
pixel on a zoomed animation, and a double-click whose second click moves.
