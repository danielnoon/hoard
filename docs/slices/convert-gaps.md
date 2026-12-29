# Slice: convert-gaps

- Track: `backlog-server`, milestone M3
- Design areas: [server.md](../design/server.md): "Converting", the `convert` job under "Jobs" and "From a file to a ready item"
- Issues taken: #274, #276, #277
- Model: medium; each point is small and has its pattern in `convert.rs` or `formats`, and the choices are made below

## Goal

The conversion handles the formats and cases it gets wrong today, stops when its item is
gone, and leaves the machine usable while it runs.

## Acceptance checks

Pictures:

- [ ] #274: these convert through the real job or `convert_file`: `iphone.heic` (AVIF of
  3024 by 4032), the same with `irot` changed to a quarter turn (4032 by 3024), a JPEG
  2000, a lossy and a lossless JPEG XL (AVIF and PNG), an AVIF of more than 8 bits with an
  alpha plane (its alpha kept), and `sequence.avif` (animated WebP, lossy, with alpha).
  Those ffmpeg has to encode are made in the test; one whose encoder the installed ffmpeg
  lacks is a committed sample, not a skipped test.
- [ ] #276: an AVIF of more than 8 bits tagged Display P3 with no ICC profile converts to
  the same sRGB colours, within a small tolerance, as the same pixels with a P3 profile;
  BT.2020 likewise.
- [ ] #276: a 16-bit wide-gamut picture is converted to sRGB at 16 bits and cut to 8 after
  (a gradient keeps more levels than when cut first).
- [ ] #276: a HEIF whose picture is `h264`, `vvc` or `mjpeg` becomes AVIF.
- [ ] #276: a converted animation's version has its `duration_ms`.
- [ ] #276: a JPEG XL whose codestream starts past 64 KiB is judged by its header.

Video and sound:

- [ ] #277: HEVC copied into an MP4 has the tag `hvc1`.
- [ ] #277: H.264 with B-frames from an AVI plays in order: the times of the MP4's frames,
  in the order the decoder gives them, rise, and the picture starts with the sound. One
  without B-frames is copied as it was before this slice.
- [ ] #277: a 2 by 2 video converts, to 4 by 4.
- [ ] #277: `wmalossless`, `mp4als`, `dst`, `dsd_*` and DTS-HD MA become FLAC, by unit
  tests of the plan; a DSD one also asks for 24 bits at 88,200 Hz.
- [ ] #277: a cover that is neither PNG nor JPEG is a PNG in the conversion.
- [ ] #277: the `converting` progress of an item of several pages counts all its pages and
  never goes back.
- [ ] #277: an encode whose item is deleted stops: its ffmpeg ends, nothing staged is left,
  and the job succeeds with nothing written.
- [ ] #277: ffmpeg runs at low priority with SVT-AV1's `lp=3`; ravif uses at most half the
  cores, on more than one thread.

## Out of scope

- A call, and buttons, to cancel an item still processing: issue #407.
- The other pages of a TIFF: issue #406.
- Tone-mapping a still of high dynamic range (PQ, HLG): taken as today.
- `probe`'s own cover, taken from the file as added: PNG and JPEG as today.
- #276's bound on an animation's size: it is there (`MAX_OUTPUT`, `TIMEOUT`).

## Plan

Facts tried on 2026-12-28 with ffmpeg 8.1.2 are marked (tried).

1. **Colour** (`convert.rs`). A still picture without a usable ICC profile, whose stream's
   `color_primaries` are `smpte432`, `smpte431` or `bt2020` and whose transfer is not
   `smpte2084` or `arib-std-b67`, gets a profile made by moxcms: Display P3 for the first,
   DCI-P3's primaries with the sRGB curve for the second, BT.2020 for the third
   (`ColorProfile::new_display_p3`, `new_bt2020`, or `update_rgb_colorimetry_from_cicp`).
   `ffmpeg`'s PNG of such a picture carries no profile (tried). It is used for the
   conversion to sRGB of an AVIF, and embedded in a PNG. `avif` converts a picture of more
   than 8 bits at 16 (`create_transform_16bit`), then cuts it to 8.
2. **Which conversion** (`formats`). A still that `by_brand` calls a HEIF or AVIF is AVIF
   for every codec but `rawvideo`. The lossless sounds gain `wmalossless`, `mp4als`,
   `dst`, `dsd_*`, and `dts` whose profile starts `DTS-HD MA`. `Sound::Flac` says whether
   the source is DSD (`dst`, `dsd_*`), which adds `-sample_fmt s32 -ar 88200
   -bits_per_raw_sample 24`.
3. **JPEG XL** (`formats/jxl.rs`). `lossless` reads from a `Read + Seek`, stepping over
   boxes, at most 10,000 of them; of the codestream it reads 64 KiB as now. `conversion`
   is given the answer in place of the head; it is asked only for a JPEG XL, off the async
   threads.
4. **An animation's duration**: the sum of the `ANMF` chunks' durations in the WebP that
   was made (24 bits each, in milliseconds), read from its bytes.
5. **A video's options** (`video_args`). A copied `hevc` gets `-tag:v hvc1` (tried). An
   `avi` whose picture stream has `has_b_frames` over 0 is encoded, not copied: AVI holds
   no presentation times, and neither `+genpts` nor `dts2pts` makes right ones (tried). An encode is given
   `-svtav1-params lp=3`, and, when a side is under 4 pixels, a filter that scales that
   side to 4 (`scale=w='max(4,iw)':h='max(4,ih)':flags=neighbor`).
6. **Covers** (`sound_plan`, `sound_args`). A cover of another codec is kept in FLAC, M4A
   and MP3, encoded `png`, per stream; PNG and JPEG are copied as now.
7. **Progress**. `total` is the sum of the durations of the item's pages that are, or
   were, to convert, and `done` starts at the sum of those converted. Read with the source.
   A page without a duration counts nothing.
8. **Its item gone**. While `convert_file` runs, `run` reads `to_convert` every 2 seconds;
   when it answers none, the same check that stops an encode for a stopping server stops
   it, ffmpeg is waited for and the staged file removed as there, and the job ends in
   success. A picture stops between its decode and its encode.
9. **Load**. Every ffmpeg the conversion runs has a low priority: nice 10 on Unix, set
   right after the spawn with rustix's `setpriority_process` (a failure is logged and
   ignored), `BELOW_NORMAL_PRIORITY_CLASS` at creation on Windows. Both crates are there;
   a feature of `windows-sys` may be added. The thumbnails' ffmpeg stays as it is.
   `AvifEncoder::with_num_threads` gets half of `available_parallelism`, at least 1, for a
   conversion.
10. **server.md**: "Converting" and the `convert` job say all this; the sentence "A
    conversion cannot be cancelled (an issue)" says what stops one and what does not yet.
    The measured section gets a line on `lp`: 4 s of 1080p `testsrc2` with noise at preset
    6, CRF 24, 12 threads, another build running, one run each: `lp` 2 8.1 s at 264 % CPU,
    3 6.7 s at 390 %, 4 6.5 s at 438 %, 5 5.9 s at 476 %, 6 6.6 s at 430 %.

A sample that has to be committed goes to `tests/media` with its row in the README, made
by ffmpeg from `testsrc` and at most a few tens of KiB; it is not downloaded.

## Decisions made here

Owner, 2026-12-28:

- Low priority and a cap (`lp=3`, half the cores for AVIF), over a harder cap and over
  priority alone.
- The server stops an encode whose item is gone; a call and buttons to cancel are an issue.
- `image` gets its `rayon` feature, so that an AVIF conversion takes half the cores: a 12 MP
  phone photo took 7.6 s on one thread and 2.3 s on 6 (release build, 2026-12-28).
- An AVI's H.264 with B-frames is encoded again as AV1, over copying it with wrong times.
- DSD becomes FLAC of 24 bits at 88.2 kHz; a multi-page TIFF stays its first page.

## State

Approved by the owner, 2026-12-28; replanned with two answers of theirs the same day.
Steps 1 to 10 are built (c5b191ac). The HEIC test that encodes 12 MP is `ignore`d and
passed by name on 2026-12-28 (638 s); a fast one runs in CI. The review ran once, on
c5b191ac; its findings are the list below, all open.

## Next step

Fix these, each with its test:

1. **AVI with B-frames.** Remove `generate_pts` and the input options it needed. In
   `video_plan`, an `avi` whose picture stream has `has_b_frames` over 0 is not copied. Such
   an encode comes out 2 frames late against the sound (0.080 s at 25 fps, tried); try
   `setpts=PTS-STARTPTS` as its first filter, for this case only. The test reads the frames
   (`ffprobe -show_entries frame=pts_time`), wants them rising, and the picture's
   `start_time` within a frame of the sound's; it uses `-bf 3 -g 12` and MP3 sound. A second
   one: an AVI without B-frames is still copied, its start at 0. If the start cannot be put
   right so, return with what you found.
2. **A cover that cannot be decoded** (a damaged BMP, or a codec this ffmpeg lacks) must not
   fail the sound: when a plan with covers to encode fails for good, it is run once more
   without those covers, as `animate` falls back without its alpha plane.
3. **BT.2020 with the sRGB transfer** (`iec61966-2-1`): the profile has sRGB's curve, built as
   the `smpte431` one is. Add the pair to the colour test (greys stay as they were).
4. **HEIF brands** `avci`, `vvic` and `jpeg` are stills, `image/heif`, in `probe::by_brand`:
   without them such a file is judged a video. Extend the unit tests of both modules.
5. **A tiny interlaced video**: no `bwdif` when `small`, which refuses the size (tried).
6. **The niceness test** looks at ffmpeg's main thread only: a thread started before the
   priority was set keeps its own.
7. **rayon**: `image`'s `rayon` feature in `crates/hoard-server/Cargo.toml`. Check that the
   thumbnails still encode on one thread (`make.rs` asks for it) and that no other use of
   `image` in the crate goes parallel for it; say in the report what you found. With it the
   ignored HEIC test may be fast enough for CI: time it once; under 60 s in all, un-ignore
   it and drop the fast one. dependencies.md's row for `image` and server.md's "Load" say
   what is now so, with the two times above.
8. server.md: "H.264 in MOV, AVI or MPEG-TS is only repackaged", the `+genpts` sentence, and
   whatever else 1 to 7 change.
