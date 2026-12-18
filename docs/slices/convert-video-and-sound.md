# Slice: convert-video-and-sound

- Track: formats-server, milestone M2
- Design areas: [server.md](../design/server.md#converting) (Converting, From a file to a
  ready item, Jobs, Events, Derivatives), [core.md](../design/core.md) (the upload list's
  sentence on progress, already edited)
- Issues taken: none
- Model: large. The hardest decision left to the implementer is the per-stream plan of a
  video's conversion (copy, encode or drop each stream, with HDR passed through and
  interlacing removed) and running `ffmpeg` for as long as a film lasts with progress,
  a stop that starts it over, and its output staged and stored safely.

## Goal

A video outside the set becomes AV1 by SVT-AV1 with Opus sound in MP4, its streams in the
set copied and a file with only a wrong container repackaged, and a sound becomes FLAC
or Opus or is repackaged, one conversion at a time, its progress tied to its item, and
started over after a stop.

## Acceptance checks

- [ ] **Measured**: a throwaway spike encodes 20 to 30 s of each of the five clips the
  owner approved with SVT-AV1 (`ffmpeg -c:v libsvtav1`) at presets 4 to 12 and CRF 20 to
  44, measuring encode speed against real time and SSIMULACRA2 on sampled frames. The
  rule (owner's choice): the slowest preset that encodes every 1080p clip at least as
  fast as it plays, and at it the highest CRF at which every clip's sampled frames
  average at least 85. The table, the machine, the load and the choice are in
  server.md under "Measured video conversion" after "Measured conversion quality", and
  the spike is deleted in the commit after it.
- [ ] Through the API (`tests/convert.rs`, real `ffmpeg`, short generated media, each
  ffmpeg run under a time limit):
  - an MPEG-4 Part 2 (or Theora) video with MP2 sound in AVI (or Ogg) becomes an MP4
    of AV1 (8-bit `yuv420p`) and Opus, kind `video`, `video/mp4`, its duration and size
    kept, the original last;
  - H.264 with AAC in MOV is repackaged: the MP4's streams are the same codecs, copied
    (the H.264 stream's packets byte-identical, or its `ffprobe` codec, profile and
    frame count equal);
  - a 10-bit H.264 (`High 10`) becomes 10-bit AV1 (`yuv420p10le`);
  - an interlaced H.264 becomes progressive AV1 (`field_order` progressive);
  - a video of two picture streams keeps the first only, a video of two sound streams
    keeps both, a SubRip subtitle becomes `mov_text`, a picture subtitle (`dvd_subtitle`
    or `hdmv_pgs_subtitle`, whichever CI's ffmpeg can make) is dropped;
  - HDR: a 10-bit HEVC tagged `smpte2084`/`bt2020` becomes AV1 tagged the same.
- [ ] Sound (`tests/convert.rs`): AAC as ADTS becomes an M4A, copied; Opus in WebM an
  Ogg, copied; FLAC in Ogg a FLAC, copied; ALAC (in M4A) and AIFF become FLAC at their
  bit depth; WMA (or AC-3, whichever CI's ffmpeg can make) becomes Opus in Ogg at the
  planned bit rate; tags (title, artist) are kept in each; a FLAC from ALAC with cover
  art keeps it; an Opus from a source with cover art has none, and the item's
  thumbnail is made from the original's cover art.
- [ ] Progress: a `converting { item, done, total }` event (`hoard_api::ServerEvent`,
  milliseconds encoded and the whole length) is published while a video converts, to
  the streams a ready notice would reach (the `hidden` rule, unit test of the hub); at
  most one a second; the OpenAPI document regenerated.
- [ ] One conversion at a time (`convert`'s concurrency is 1, unchanged) and a stop
  starts it over: a `convert` stopped mid-encode kills `ffmpeg`, leaves no staged file
  once the library reopens, and is requeued; run again, it converts (unit test with a
  manual stop).
- [ ] A conversion that fails for good (an encoder missing, `ffmpeg` failing) refuses
  the item `not_convertible`, as a picture's does (unit test).
- [ ] server.md says what was built: Converting (the rules for a video and a sound,
  the measured table), the `convert` job, Events (the `converting` row), Derivatives (a
  thumbnail from the original's cover art), "Not built yet" gone. CI green on the head
  commit.

## Out of scope

- The core and the apps using `converting` (the upload list's row): `vm-formats`.
- Cancelling a conversion: an issue, filed at close.
- Measuring on a phone HEVC or HDR clip: the approved clips are VP8 and VP9; the gap is
  written beside the table.
- A conversion's own speed limits (nice level, a cap on threads): an issue if the
  measurement shows the desktop unusable during an encode.

## Plan

1. **Measure** (the implementer returns with the numbers before step 2 if no preset
   reaches real time, or the CRF the rule picks is outside 20 to 44): `spikes/
   convert-av1/`, outside the workspace, `ssimulacra2` 0.5.1 its only added dependency,
   deleted after. Sources: the five clips at
   `/tmp/claude-1000/s/902846554366/scratchpad/convert-clips/` (downloaded with the
   owner's OK; download nothing else). Cut 20 s (the clips of 15 s whole) from each into
   lossless intermediates (`ffv1` in Matroska) so decoding the source is not timed.
   Encode each at presets 4, 6, 8, 10, 12 and CRF 20, 24, 28, 32, 36, 40, 44 (8-bit
   `yuv420p`), time it (wall clock, the encoder's default threads, alone), decode, and
   score 20 frames sampled evenly against the intermediate with SSIMULACRA2. Record
   size, fps against the clip's own and the score. Run alone with a time limit; it may
   take an hour or more: run it in the background and wait for it, one run. Write the
   table, the machine, the load average and the choice into server.md; commit; delete
   the spike next. The choice becomes `convert::AV1_PRESET` and `convert::AV1_CRF`.
2. **Judging which conversion** (`formats::conversion`): add `Conversion::Video` and
   `Conversion::Sound(SoundPlan)` (enum names the implementer's, documented). A video's
   plan, per stream:
   - the first picture stream that is not an attached picture: copy when it is in the
     set and not interlaced; else encode AV1 (`libsvtav1`, `AV1_PRESET`, `AV1_CRF`),
     `yuv420p10le` when the source has more than 8 bits a channel (`formats::
     has_bit_depth` or its successor) else `yuv420p`, through `bwdif` when interlaced;
     the colour tags (`color_primaries`, `color_trc`, `colorspace`, `color_range`)
     passed explicitly, and an HDR source's mastering display and content light level
     passed through (as ffmpeg's `libsvtav1` takes them from side data; check with the
     HDR test);
   - other picture streams and attached pictures: dropped;
   - each sound stream: copied when its codec is AAC, MP3, Opus or FLAC (MP4 holds no
     Vorbis), else Opus at 80 kbit/s a channel, at most 512 kbit/s;
   - text subtitles (`subrip`, `ass`, `ssa`, `webvtt`, `mov_text`, `text`): `mov_text`;
     others dropped; data and attachment streams dropped;
   - `-map_metadata 0 -map_chapters 0 -movflags +faststart`, MP4.
   A sound's plan (audio kind), its first sound stream only, tags kept with
   `-map_metadata 0`:
   - repackage (`-c:a copy`): AAC not in MP4 → M4A (`ipod` or `mp4` muxer, `.m4a`);
     Opus or Vorbis not in Ogg → Ogg (`.opus` for Opus, `.ogg` for Vorbis); FLAC not
     native → FLAC; MP3 not native → MP3;
   - lossless (`alac`, `wavpack`, `ape`, `tak`, `tta`, `shorten`, `mlp`, `truehd`, any
     `pcm_*` not in WAV) → FLAC (`-c:a flac`, the source's sample format kept where FLAC
     holds it);
   - anything else → Opus in Ogg at the bit rate above;
   - cover art: an attached picture copied (`-map 0:v? -c:v copy -disposition:v
     attached_pic`) into FLAC, M4A and MP3; none into Ogg.
   Unit tests over written reports, one per rule.
3. **The probe** marks video and audio versions convertible as it does pictures
   (`convertible = 1`), so `Probe::ended` enqueues their `convert`.
4. **The `convert` job** runs `ffmpeg` for a video or a sound: output to a staged file
   in `derivatives/tmp/` (which opening empties), named by the job, `-progress pipe:1
   -nostats`; reads `out_time_us` and publishes `converting` and `context.progress`
   (done and total in milliseconds, total the probe's duration) at most once a second;
   checks `is_stopping` between progress lines and, when stopping, kills `ffmpeg`,
   removes the staged file and answers `Failure::stopped()`. A run over 24 hours, or
   `ffmpeg` silent (no progress line) for 10 minutes, retries. On success it streams
   the staged file into the blob store and writes the version as a picture's
   conversion does (kind, media type `video/mp4`, `audio/mp4`, `audio/ogg`,
   `audio/flac` or `audio/mpeg`; width, height, duration from `ffprobe` of the
   output), the file name taking the new extension, then removes the staged file.
   `ffmpeg` failing fails for good with its last stderr line.
5. **The event**: `hoard_api::ServerEvent::Converting { item, done, total }`,
   `events::Events::converting(Conversion { item, done, total, hidden })`, filtered as
   `items_changed` is. Regenerate the OpenAPI document. The core compiles, treating it
   as unknown.
6. **Thumbnails from the original's cover art**: `MakeThumbnails` decodes the first
   page's default version; when that gives no picture and the page has an original,
   it decodes the original.
7. **Tests**: as the acceptance checks list; waits on events, never a fixed time.
8. **Documents**: as the acceptance check says.

Locally: narrowed `cargo test -p hoard-server` runs, `cargo test -p hoard-api`, `cargo
clippy -p hoard-server --all-targets`, `cargo xtask openapi`. One build at a time, each
with a time limit; the measurement run alone. The full check runs in CI.

## Decisions made here

Owner's choices, 2026-12-17, written into [server.md](../design/server.md#converting)
and [core.md](../design/core.md):

- A new `converting { item, done, total }` event, with the ready notice's audience; no
  cancel (an issue).
- A video keeps every sound stream and its text subtitles as `mov_text`; picture
  subtitles are dropped; chapters and tags kept.
- A sound keeps its tags and its cover art where the container carries it; a thumbnail
  falls back to the original's cover art.
- HDR stays HDR: 10-bit AV1 with its tags and metadata.
- The measurement's rule: the slowest preset at real time for 1080p, and at it the
  highest CRF at which sampled frames average 85; the five clips the owner approved.

The orchestrator's: Opus at 80 kbit/s a channel, at most 512; Vorbis in a video becomes
Opus (MP4 holds none); `bwdif` for deinterlacing; staging in `derivatives/tmp/`; the
24-hour and 10-minute limits; progress at most once a second.

## State

Approved by the owner, 2026-12-17, with the large model for the implementer.

2026-12-17, implementer: step 1 measured (commit 3f0c6ed, `spikes/convert-av1/`, kept
until the owner settles the rule; `results/results.csv` and `results/below-20.csv`).
On the AMD Ryzen 5 5600X (12 threads), ffmpeg 8.1.2 with libSvtAv1Enc 4.1, load
average 6 to 23 (median 16) through the run, the five clips cut to 20 s FFV1:

- Preset 4 does not reach real time on four clips (0.60x to 0.92x); preset 6 does on
  all five (1.07x to 2.27x at CRF 20 to 44), so the rule picks **preset 6**.
- At preset 6 **no CRF from 20 to 44 averages 85 on every clip**: at CRF 20 the
  means are 83.1, 76.0, 74.5, 79.2, 75.2. An extra run at preset 6 below 20: CRF 4
  gives 88.5 to 90.5 on all (12 to 97 Mbit/s, the Rio clip at 0.98x), CRF 10 gives
  82.6 to 86.9 (7 to 44 Mbit/s), CRF 14 gives 79.2 to 85.3. The sources are 2.4 to
  27.5 Mbit/s VP8/VP9 WebM.
- By the plan, the implementer returned with these numbers before step 2: the CRF the
  rule picks is outside 20 to 44. The owner is to choose the rule again.

Steps 2 to 6 are written ahead, uncommitted-numbers aside, in the commit after
3f0c6ed: `formats::conversion` with `VideoPlan`/`SoundPlan` and unit tests, the probe
marking video and audio convertible, the `convert` job running `ffmpeg` into
`derivatives/tmp/convert-<job>` with progress, stop, the 24-hour and 10-minute limits
and `BlobStore::adopt`, `ServerEvent::Converting` and `Events::converting`, thumbnails
from the original, and the integration tests in `tests/convert.rs`. `AV1_PRESET` and
`AV1_CRF` hold placeholders (8 and 32). `cargo check -p hoard-server --tests` and
`cargo check -p hoard-core --tests` pass; the lib's `formats::`, `convert::` and the
hub's `converting` unit tests pass (60). Not yet run: `tests/convert.rs` (the
integration tests, the HDR side-data check among them), `cargo clippy`, `cargo fmt`,
`cargo xtask openapi`. server.md is edited for all but the measured table, and a
`HDR_NOTE` placeholder in Converting awaits the HDR test.

## Replan (2026-12-17)

The measurement's rule could not be met: only preset 6 reaches real time on every clip,
and at it no CRF from 20 to 44 averages 85 on every clip (85 needs about CRF 5 to 9,
files several times the sources). Owner's choice, 2026-12-17: **preset 6, CRF 24**
(lowest clip mean 71.6, 2.4 to 13.5 Mbit/s, under each clip's own bit rate), over CRF
20, over keeping 85 at about CRF 8, and over CRF 28. The table in server.md says the
rule that was set, that it could not be met, the choice, and that the desktop was under
other load (load average median 16), so speeds may read low.

## Review (extra-large, once, 2026-12-17)

Sorted by the orchestrator. Fixed in one round, not reviewed again:

1. Defect: a sound layout libopus does not take (`5.1(side)` from AC-3, `2.1`, `3.1`,
   `4.0`, `5.0(side)`, `7.1(wide)`) fails the encode and refuses the item.
2. Defect: an RGB-coded source (`color_space=gbr`) passes `-colorspace gbr`, which
   ffmpeg rejects; the matrix tag of an RGB source must not be carried onto YUV.
3. Defect: `bwdif` defaults to one frame a field, doubling the frame rate, against
   server.md's "keeps the frame rate".
4. Hardening: an `ffmpeg` ended by a signal (OOM kill, Ctrl-C to the process group), or
   failing while the server is stopping, is a permanent failure.
5. Hardening: `converting` events, kept in the 1024-event ring at one a second with the
   job's progress, turn the ring over in about 8.5 minutes.
6. Hardening: a stop is seen only when a progress line arrives.
7. Hardening: the 24-hour limit is a retry, which starts a too-slow film over each time.
8. Hardening: stream tags carry container fields (`handler_name`, `language`,
   `vendor_id`) into a sound's tags.

Departures the owner will see in the pull request: VP8 encoded, FLAC re-encoded, PNG and
JPEG covers only, `SVT_LOG=1`, tags read from the sound stream too. Filed: the issue
listed at close (cancel, purge mid-conversion, speed limit, `hev1`, covers in other
formats, multi-page progress, lossless codecs not listed, clips under 4x4, B-frames out
of AVI).

## Next step

The implementer fixes review findings 1 to 8:

1. Every Opus encode (video and sound) gets the layout libopus takes for its channel
   count: mono, stereo, 3.0, quad, 5.0, 5.1, 6.1, 7.1 (`-filter:a:<n> aformat=
   channel_layouts=<layout>`, or `-ac 8` then 7.1 above eight channels). Integration
   test: AC-3 5.1 (`5.1(side)`) in a video and as a sound file becomes Opus of six
   channels.
2. Colour tags are passed only when the output takes them: `colorspace` is dropped for
   `gbr`, `reserved` and any value ffmpeg's option does not name; likewise unknown
   primaries and transfers. Integration test: a `libx264rgb` (or FFV1 `bgr0`) video
   converts.
3. `bwdif=mode=send_frame`; the interlaced test also checks the frame rate is kept.
4. In `convert_media`: when `stopping()` is true, any end of `ffmpeg` answers stopped;
   an exit by a signal (`status.code() == None`) answers retry. Unit test with a
   killed `ffmpeg`.
5. `converting` events are published live only and not kept in the ring (a resumed
   stream does not replay them); the convert job's `context.progress` at most once every
   30 s. server.md's Events says so. Unit test of the hub.
6. The loop selects on `Context::stopping()` (or polls the stop with the line read)
   so a stop is seen without a progress line.
7. Past `MEDIA_TIMEOUT` (24 hours) the failure is permanent, and server.md says so.
8. A sound conversion clears `handler_name`, `vendor_id`, `language` and `encoder`
   copied from the stream's tags (`-metadata:g <key>=`); test that an ALAC M4A's FLAC
   has none of them.
