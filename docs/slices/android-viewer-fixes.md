# Slice: android-viewer-fixes

- Track: android-viewer-fixes, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) (the viewer: its states
  table, the grow and shrink, "Left to the slices that build it"),
  [android.md](../design/android.md) (Playback)
- Issues taken: none
- Model: medium. The hardest decision left to the implementer is finding where the
  first frames of a video (and of a picture, if it flashes too) are drawn larger than
  fitted. The method and the fix are set out below; the reviewer is large.

## Goal

The Android viewer's failures and its motion are honest and calm: a video the device
cannot decode says "Can't play" with its format named, a video or a picture shows fitted
from its first frame, and a state page fades as the viewer closes rather than shrinking
into the tile over its thumbnail.

## Acceptance checks

- [ ] `playErrorOf(PlaybackException.ERROR_CODE_DECODING_FAILED, message, mime)` is a
  decoder failure, and `failureOf` turns it into the "couldn't decode" failure with the
  format named from the message or the fallback MIME type: shown by new tests in
  `PlaybackTest` (or the file that tests `playErrorOf` now), with the unknown-format
  case too.
- [ ] `viewerPage` gives the "Can't play" page for that failure, with the new body
  (Decisions, 1) and Open in another app, and no Try again: a `ViewerLogicTest` test.
- [ ] On the emulator (API 37), `mandelbrot-zoom.webm` (VP9 Profile 1, RGB 4:4:4; Plan,
  step 1) opened in the viewer shows "Can't play this video" with "This device couldn't
  decode its VP9". If the emulator plays it instead, say so and what logcat showed; the
  unit tests then carry the check, and the owner's phone goes under "Not verified".
- [ ] On the emulator, a screen recording of opening each test video from its tile, and
  of swiping from a wide video to a tall one, has no frame in which the picture is drawn
  larger than, or stretched beyond, its fitted size. The same for opening a picture whose
  shape differs from the screen's. The frames before and after the fix are kept under
  the scratchpad and listed in the State.
- [ ] On the emulator, closing the viewer (Back, and swiping down) on each state page
  (Couldn't load, Can't play, a file of no kind Hoard shows, This item is gone) fades the
  page in place with the black behind it; nothing of the page is drawn over the tile's
  thumbnail. A screen recording's frames show it. Closing an image or a video still
  shrinks into its tile.
- [ ] `docs/design/android-screens.md` says all three: the states table and its notes,
  the shrink ("When the tile or the shape is not known, the picture is zoomed in, or a
  state page is shown, the viewer fades"), and the finding about decoding errors
  rewritten to the new rule. A decision record says why a decoding error is no longer
  "Couldn't load".
- [ ] The viewer's unit tests pass: `./gradlew :app:testHttpTestingUnitTest --tests
  'dev.beaw.hoard.ui.viewer.*'`; CI passes on the pushed head.

## Out of scope

- Playing VP9 Profile 1, JPEG XL or any other format the device lacks: the server's
  conversion of known formats into a fixed set is the media formats pivot, run in its own
  session (2026-12-16).
- Trying another decoder, or the sound of a video whose picture fails mid-way: #246.
- "The library did not answer" on a first request after a server restart: #256.
- The connection banner: the next slice, `android-banner`.
- The GNOME viewer's handling of the same errors.

## Plan

1. **A test file like the owner's.** The owner allowed reading
   `mandelbrot-zoom.webm` from their desktop library, read-only. It is the blob
   `b3:3fb6349f…` under `~/.var/app/dev.beaw.Hoard/data/hoard/library` (find the full
   name with `ls`). Copy it, never move or open it for writing, into the scratch test
   library the emulator's server serves (the same `hoard-dev` flow the earlier slices
   used for test files, from the scratchpad). Nothing of it is committed.

2. **The decoding error** (`Playback.kt`, `ViewerLogic.kt`, `ViewerScreen.kt`):
   - Add `ERROR_CODE_DECODING_FAILED` to the codes `playErrorOf` reads as
     `PlayError.Decoder`. Leave `ERROR_CODE_DECODING_RESOURCES_RECLAIMED` and any other
     code as `PlayError.Stream`.
   - Keep `PlayError.Decoder` as it is, but give it a field that says whether the decoder
     failed to start or take the format (init failed, query failed, format unsupported,
     exceeds capabilities) or failed while decoding (`ERROR_CODE_DECODING_FAILED`), e.g.
     `data class Decoder(val mime: String?, val whileDecoding: Boolean)`.
   - Add `PlayFailure.CannotDecode(val format: String?)` for the while-decoding case;
     the other decoder errors stay `PlayFailure.CannotPlay`. `keptPlayFailure` treats it
     as it treats `CannotPlay` (kept, not dropped like `Stream`).
   - `ViewerPage.CannotPlay` gets the body it shows from the failure: add a field (e.g.
     `decodingFailed: Boolean`) rather than a new page, so the page, its icon, its title
     and its Open in another app button stay one.
   - In `ViewerScreen.kt`'s `ViewerPage.CannotPlay` branch, the body is
     `viewer_couldnt_decode_named` with the format, or `viewer_couldnt_decode` when it is
     not known.
   - Strings, in `strings/catalog.toml` beside `viewer_no_decoder_named`, then
     `cargo xtask strings`:
     - `viewer_couldnt_decode_named`: "This device couldn’t decode its {format}",
       args `{ format = "text" }`, note "Android viewer, the body under a can't-play
       title when the device has a decoder for the format but it failed on this file
       ({format} is its name, such as VP9)".
     - `viewer_couldnt_decode`: "This device couldn’t decode it", the same note for an
       unknown format.
     Use the typographic apostrophe, as the catalog's neighbours do.
   - Tests: `playErrorOf` for `ERROR_CODE_DECODING_FAILED` with a `Format(…)` message
     (the format read from it) and without one (the fallback); `failureOf` giving
     `CannotDecode`; `viewerPage` giving the page with the decoding body;
     `keptPlayFailure` keeping it.

3. **The flash of a larger size** (`Controls.kt`'s `VideoPage`, `ViewerScreen.kt`):
   - First reproduce it on the emulator with `adb shell screenrecord` and split the
     recording into frames (`ffmpeg` in a container, or the emulator's own recording).
     Open each video from its tile, swipe between a wide video and a tall one, and open
     a picture whose shape differs from the screen's. Note which frames are wrong and
     what they show (stretched to fill the page, or drawn at 100 %).
   - Read Media3 1.11.1's `ContentFrame` and `PresentationState` source (the tag on
     GitHub) to see what size the surface takes before the player reports a video size,
     and whether `coverSurface` can be false before `videoSizeDp` is known, or still hold
     the previous item's size.
   - The fix, for a video: the frame is sized from the file before the player knows.
     `ViewerFile` already carries `width` and `height` (read them from `ViewerItem.file`).
     When both are known, wrap the `ContentFrame` in a box fitted to that ratio
     (`Modifier.aspectRatio(w / h, matchHeightConstraintsFirst = …)` chosen by the page's
     own ratio, centred) so the surface can never fill the page. When they are not known,
     keep the shutter over the surface until the player reports a non-zero video size
     for the current item, as well as its first frame. Pass what `VideoPage` needs as a
     new parameter (e.g. `aspect: Float?`).
   - For a picture: only if the recording shows the same flash. Then find where
     (the enlarged thumbnail, Telephoto's first layout, or the file replacing the
     thumbnail) and fit it from the file's `width` and `height` the same way. If pictures
     do not flash, say so in the State and change nothing there.
   - Tests: a pure function for the fitted size or ratio of a frame from the file's
     dimensions and the page's size (with unknown, zero and rotated-looking dimensions),
     tested in `ViewerLogicTest` or a new `FitTest`. The recording is the evidence for
     the rest.

4. **A state page fades as the viewer closes** (`ViewerScreen.kt`):
   - Where the close sets `shrinkTo = if (zoomed) null else tileXform(state?.item)`, also
     take the fade path when the current page is a state page: `ViewerPage.Failed`,
     `CannotPlay`, `CannotDecode` (images), `OtherKind` and `Gone`. `Waiting`, images,
     videos and sounds keep shrinking into the tile. Put the rule in a pure function
     (e.g. `fun shrinksIntoTile(page: ViewerPage?, zoomed: Boolean): Boolean` in
     `ViewerLogic.kt`) and test it.
   - The page the close reads is the one shown when the close starts (`view` and the
     failures it was drawn with), not one computed after `leaving` is set.

5. **Design files** (the documentation step of `finish-slice` checks them):
   - `android-screens.md`, the viewer's states table: add the row or note for a decoder
     that failed on the file ("This device couldn’t decode its VP9", Open in another
     app); the shrink sentence; the findings entry "A decoder failure's format name",
     rewritten so a decoding error during playback is "Can't play", with the emulator's
     H.264 decoder (`c2.goldfish.h264.decoder`) now showing that page too; and a dated
     finding for the flash (what was seen, what fixed it).
   - `android.md`'s Playback paragraph if it says how errors are read.
   - A decision record, the next free number in `docs/decisions/`, from the README's
     template: "A decoder that fails on a file says so", the owner's call of
     2026-12-16, replacing the earlier rule that a decoding error is a retryable
     "Couldn't load".

## Decisions made here

1. A decoder that fails on the file (Media3's `ERROR_CODE_DECODING_FAILED`) is shown as
   "Can't play this video" (or sound), with the body "This device couldn’t decode its
   {format}" ("This device couldn’t decode it" when the format is not known) and Open in
   another app, and no Try again. It replaces the rule in
   [android-screens.md](../design/android-screens.md)'s finding "A decoder failure's
   format name" that such an error is "Couldn't load" with Try again (owner,
   2026-12-16).
2. A state page fades in place as the viewer closes, as a zoomed picture does; only
   media shrinks into its tile (owner, 2026-12-16: "maybe have it fade out").

## State

Approved by the owner, 2026-12-16, with the body "This device couldn’t decode its
{format}" and no Try again.

Built 2026-12-16, all steps. Decoding error: `PlayError.Decoder(mime, whileDecoding)`,
`PlayFailure.CannotDecode`, `ViewerPage.CannotPlay.decodingFailed`, strings, tests.
Fade: `shrinksIntoTile(page, zoomed)`, the page read at the start of `exit`. Frame:
`frameAspect`, `VideoPage(aspect, videoSized)`. Docs: android.md, android-screens.md
finding, decision 0070. Emulator: the VP9 file shows the decode page; state pages fade on
Back and swipe down, video shrinks. The flash of a larger size did not reproduce (wide and
tall MPEG-4, a picture) before or after; the fix is by the source reading. Frames are under
the scratchpad's `rec/` (before-m4.mp4, after-m4.mp4, after-vp9.mp4, after-close.mp4, pic.mp4).

Checked 2026-12-16 (finish-slice): CI passed on 0c0290d (run 49937519484). Acceptance
checks 1–3, 5 and 6 shown as the implementer reported; check 4 is replaced below.

**Replan, 2026-12-16 (the owner chose to try it on their phone).** Recorded on the owner's
Pixel 11 Pro with the build installed there before this track (2026-12-15), opening and
closing seeded 16:9 H.264 videos (`two-languages.mp4` and its neighbours): the flash is on
**closing**, not opening. On Back the picture jumps from fitted to filling the whole page,
stretched, and shrinks into the tile stretched (frames under the scratchpad's
`phone/sheetA.png` and `sheetC.png`, from `phone/rec1.mp4`). The cause: once `leaving` is
set, `ViewerScreen` passes `player = null` to the page, `ContentFrame` loses the video's
size, so its texture view fills the page with the last frame on it. The emulator recordings
did not show it.

The review (Opus, one pass) found the frame fitted from `ViewerFile.width`/`height` wrong
for real files: the server stores a video's coded size, without its rotation or its pixel
shape (`probe.rs`), so a phone's portrait video (stored 1920x1080, rotated 90°) would play
in a 16:9 box at about a third of its size, and a film wider than the 2:1 thumbnail starts
its grow smaller than the tile. The seeded videos have neither (checked with `ffprobe`:
H.264 1280x720 and 720x1280, AV1 1280x720, VP9 960x540, no rotation, square pixels).

So step 3 becomes:

3. **The flash on opening and closing** (`Controls.kt`, `ViewerScreen.kt`, `ViewerLogic.kt`):
   - Take out `frameAspect` from the file's width and height, `VideoPage`'s `aspect` from
     the file, `PlayerState.videoSized` and the extra shutter, and their test.
   - Fit the frame to the shape **the player** last reported for the current item, and keep
     it after the player is let go. `PlayerState` gets `videoAspect: Float?`, from
     `player.videoSize`: `width * pixelWidthHeightRatio / height`, null while either side
     is 0 (Media3 has applied the rotation to the width and height it reports). A pure
     function computes it, tested with a plain size, a 0 side, and a pixel ratio other
     than 1.
   - `CurrentPage` remembers, keyed by the item's id, the last non-null `videoAspect` read
     while the player holds that item (`playerState.mediaId == playRequest(view)?.id`), and
     passes it to `VideoPage` as `aspect`. With an aspect, the `ContentFrame` is in a box of
     that ratio, centred in the page (as built now); without one, it fills the page as before.
     So the frame keeps its fitted shape through the shrink, when `player` is null.
   - **Opening too** (the owner's screenshot from their phone, 2026-12-16: `two-languages.mp4`
     at 0:00 with the controls shown, the picture stretched over the whole page). The first
     frame can be drawn before the size reaches the page. So until the page has an aspect
     for the current item (above), draw the shutter (`Enlarged(item)`, the thumbnail fitted)
     over the `ContentFrame` as well as `ContentFrame`'s own shutter, so no frame is shown
     unfitted. Once the aspect is known the shutter goes and the frame is in its box.
4. Unchanged (the fade).
5. Docs: rewrite the flash finding in `android-screens.md` to what was seen on the phone
   and what fixed it; drop the claim that the server's width and height fit the frame.

Acceptance check 4 becomes: on the emulator, a screen recording of opening a 16:9 video and
a 9:16 one from their tiles, swiping between them, and closing each by Back and by swiping
down, has no frame in which the picture is stretched or fills the page; it stays its fitted
shape while it shrinks into the tile. The
orchestrator then installs the build on the owner's phone and records the same there.

Also from the review, for the implementer: the decision record's sentence that going Back
and returning "plays it anew" is true only for closing the viewer and opening the item from
the grid again; swiping away and back keeps the failure. Say so.

Replanned step 3 built (commit after 3e335b7): `videoAspect` (pure, tested), `PlayerState.videoAspect`,
`CurrentPage` remembers it per item, thumbnail shutter over the frame until known; file-shaped
box and `videoSized` removed; decision 0070 sentence and the android-screens finding rewritten.
Emulator check 4 (`rec/fin.mp4`: 16:9 and 9:16 MPEG-4, open, swipe, Back and swipe down on
each): no stretched or page-filling frame; the picture keeps its shape while shrinking.

**On the owner's phone, 2026-12-16** (profile build of 672939e, installed over theirs with
`adb install -r`, data kept): closing is fixed, as the owner saw and the recording
(`phone/rec2.mp4`) shows. Opening still shows **one** stretched frame (`phone/o2a.png`,
frame 24). Frames 18–23 are the thumbnail shutter (it looks like the video at 0:00); in the
frame the shape arrives, the shutter is taken off and the `ContentFrame` goes from
`fillMaxSize` to the 16:9 box in the same frame. The texture view is an Android view
inside Compose and its new size lands a frame after Compose's, so for one frame it draws
the picture at the page's size.

Built 2026-12-16 after the phone's one stretched frame on opening: `VideoPage` keeps the
shutter until the frame's laid-out size (`onSizeChanged`) has the aspect's ratio and two frames
(`withFrameNanos`) have been drawn after it, per item and aspect (`itemId` parameter). Viewer
unit tests pass. Emulator `rec/fin2.mp4` (16:9 and 9:16, open, swipe, Back, swipe down): no
stretched frame on opening, every frame read at 30 fps.

**On the owner's phone, second build, 2026-12-16** (profile build of 161c185): the VP9
file shows "Can't play this video / This device couldn’t decode its VP9"; logcat shows the
phone's `c2.google.vp9.decoder` was made and failed. Closing is fitted. Opening still shows
one stretched, page-filling frame, at the moment the shutter comes off (`phone/rec3.mp4`,
`phone/o3a.png`, frames 66 and 580), so the one-frame-late view resize was not the cause.
Two answers have failed at this frame; it goes to the extra-large model (AGENTS.md,
"Harder than sized for").

## Next step

Orchestrator: review, push, install on the owner's phone and record there, roadmap, delete this file.
