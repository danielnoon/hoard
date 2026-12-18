# Slice: convert-pictures

- Track: formats-server, milestone M2
- Design areas: [server.md](../design/server.md#converting) (Converting, From a file to a
  ready item, Jobs, Items, Ingest), [data-model.md](../design/data-model.md#items-and-their-files),
  [dependencies.md](../design/dependencies.md#server)
- Issues taken: none
- Model: large. The hardest decision left to the implementer is the `convert` job's
  write: adding the conversion as the page's default version and marking the original,
  under the blob store's pin, so that a stop, a crash or a refusal at any point leaves
  the item either unconverted or converted, never half.

## Goal

A still picture outside the set becomes PNG or AVIF and an animation animated WebP, as
the page's default version with the file as added kept as its original, and the item is
ready, with thumbnails of the conversion, once its last job has ended.

## Acceptance checks

- [ ] **Measured**: a throwaway spike encodes full-size photos with ravif at speed 8 and
  qualities 80 to 95 and scores them with SSIMULACRA2; the chosen quality (the lowest at
  which every photo scores at least 90) and the table are in server.md, "Converting",
  as [the thumbnails' measurement](../design/server.md#measured-thumbnail-cost) is, and
  the spike is deleted in the commit after it.
- [ ] Through the API (`tests/convert.rs`, real `ffmpeg`): a committed TIFF becomes
  ready with two versions on its page, a PNG first (`is_default`, kind `image`, media
  type `image/png`, the TIFF's size) and the TIFF last with `original: true`; its
  thumbnails are made of the PNG. A 16-bit TIFF gives a 16-bit PNG.
- [ ] A 10-bit AVIF (made by `ffmpeg` with `libaom-av1` or `libsvtav1`, whichever CI's
  ffmpeg has; the test says which) becomes an 8-bit AVIF default version with the
  original last.
- [ ] An APNG becomes an animated WebP (kind `animation`, `image/webp`), lossless, with
  its transparency.
- [ ] The JPEG XL reader (`formats::jxl`), unit tests over written byte strings: a bare
  codestream and a container, each XYB-encoded or not; a container with a `jbrd` box;
  a truncated header, which reads as "cannot tell".
- [ ] Colour: a PNG conversion of a picture with an ICC profile carries the same
  profile; an AVIF conversion of a Display P3 picture has its pixels converted to sRGB
  (a unit test of the conversion step on a known colour, with a tolerance).
- [ ] Orientation: a picture with EXIF orientation 6 converts to pixels turned and a file
  with no EXIF orientation.
- [ ] The item is processing until its last job ends: the probe's ending write enqueues
  one `convert` per page whose default version is convertible and no `thumbnails`; the
  write that ends the last `convert` enqueues `thumbnails`; an item in the set still
  gets `thumbnails` from the probe (`items::ready` unit tests).
- [ ] A conversion that fails for good refuses the item with `not_convertible` (the
  write that ends the job, files left to reconcile), and so does the sweep for a
  processing item whose `convert` the runner failed (`items::ready` tests). A picture
  `ffmpeg` cannot decode, or an encoder that is missing, fails for good.
- [ ] Running a `convert` twice (a stop after its write) leaves one conversion: the
  second finds the page converted and does nothing (unit test).
- [ ] Adding the original's bytes again finds the item (`existing`), and so does adding
  the conversion's bytes (`tests/convert.rs`).
- [ ] `hoard_api::Version` has `original: bool`; a page's versions are listed default
  first, original last; the OpenAPI document is regenerated. The core builds (CI).
- [ ] server.md and data-model.md say what was built: the `convert` job under Jobs,
  Converting (the measured quality), From a file to a ready item, Items' versions, "Not
  built yet" without pictures. `dependencies.md` already has moxcms. CI green on the
  head commit.

## Out of scope

- Video and sound: `convert-video-and-sound`, which also builds progress that a client
  can tie to its item. Here `convert` reports no progress.
- A video or sound file stays as `format-set` left it: convertible, ready as added,
  until that slice.
- The core and the apps using `original` (Open Original): `formats-clients`.
- A picture of high dynamic range (gain maps, PQ or HLG pictures): converted as any
  other, its extra range not kept. File an issue if the tests show such a file.
- Pages added later, imports that bring their own conversion: M3 and the import slice.

## Plan

1. **Measure** (first, the implementer returns with the numbers before step 2 if the
   rule picks a quality above 95 or the spike cannot run): `spikes/convert-avif-quality/`,
   a binary outside the workspace's default members, with `ssimulacra2` 0.5.1 as its
   only added dependency (throwaway: deleted with the spike, as `spike-avif-throughput`'s
   was). Sources (owner's OK, 2026-12-17): the eight CC0 files of the thumbnails' measurement
   (its source table is in commit `98c6c31`, `spikes/avif-throughput/README.md`),
   already downloaded by the orchestrator to
   `/tmp/claude-1000/s/902846554366/scratchpad/convert-photos/`; download nothing else.
   "The photos" of the rule are the five photos (the four JPEGs and
   `alpha-photo-31mp.png`); the small PNG, the screenshot and the logo are reported
   beside them. For each, decode
   as the conversion will (step 4), encode with image's `AvifEncoder` at speed 8 and
   quality 80, 85, 88, 90, 92 and 95, decode the AVIF, score it against the decoded
   source with SSIMULACRA2, and record size, encode time and score. Run once on this
   machine, alone, with a time limit. Write the table, the machine and the chosen
   quality into server.md under a new "Measured conversion quality" heading after
   "Converting"; commit; delete the spike in the next commit. The quality becomes
   `convert::AVIF_QUALITY`, the speed `convert::AVIF_SPEED = 8`.
2. **Migration `0019-originals`**: `versions` gains `is_original INTEGER NOT NULL
   DEFAULT 0 CHECK (is_original IN (0, 1))` and `convertible INTEGER NOT NULL DEFAULT 0
   CHECK (convertible IN (0, 1))` (`ALTER TABLE ... ADD COLUMN`; no rebuild). That an
   original is never the default would need a rebuild to be a `CHECK`; the `convert`
   write keeps it and a test asserts it.
3. **API**: `Version.original: bool` (serde default false); `items::find` orders
   versions `is_default DESC, is_original ASC, id`. Regenerate `openapi.json`.
4. **The JPEG XL reader**, `crates/hoard-server/src/formats/jxl.rs` (make `formats` a
   directory module): `pub fn lossless(head: &[u8]) -> Option<bool>` reading the first
   64 KiB. A container (`\0\0\0\x0cJXL \r\n\x87\n`): walk its boxes; a `jbrd` box gives
   `Some(false)`; the codestream is the `jxlc` box or the first `jxlp`. A bare
   codestream starts `\xff\x0a`. Read the SizeHeader and the ImageMetadata up to
   `xyb_encoded` by the format's bit layout (ISO/IEC 18181-1; libjxl's
   `lib/jxl/headers.cc` and `image_metadata.cc` as the reference): `Some(false)` when
   set, `Some(true)` when not; `None` when the bytes end first or do not parse.
5. **Judging which conversion** (`formats::Conversion`): `pub enum Conversion { Png,
   Avif, AnimatedWebp { lossless: bool } }` and `pub fn conversion(report, facts, head:
   &[u8]) -> Option<Conversion>` (None for video and audio, not built here). For an
   image: the picture stream's codec `hevc` (HEIC/HEIF), `av1` (AVIF), `jpeg2000` → Avif;
   `jpegxl` → Avif when `jxl::lossless` is `Some(false)`, else Png; anything else → Png.
   For an animation: `apng` → lossless; `jpegxl` by the reader; `av1` and `hevc`
   sequences → not lossless.
6. **The probe marks**: in its `apply` write, for a processing item, set `convertible =
   1` on each page's default version judged `Convertible` whose kind is image or
   animation (and 0 on the others it judged). `Probe::ended` on success enqueues
   `Convert { item, page, device }` for each page whose default version is
   `convertible = 1` and not original, and `thumbnails` only when it enqueued none.
7. **The `convert` job**, `crates/hoard-server/src/convert.rs`: `KIND = "convert"`,
   `CONCURRENCY = 1`, default attempts. Registered in `jobs::kinds()`. `ready.rs`'s
   pending query counts `probe`, `convert` and `thumbnails`. `run`: read the page; if
   its default version is not convertible or the page already has an original, succeed
   (ran before). Decode (below), encode in a blocking task, write the bytes through
   `BlobStore::writer()` and `finish()`, holding a pin from the write through the
   database write as a commit does ("What the code around the store must hold to"),
   then in one write: insert the `blobs` row if absent, insert the conversion as a
   version of the page (`is_default = 1`, kind, media type, width and height, file name
   the original's with its extension replaced by `.png`, `.avif` or `.webp`, `added_at`
   now), set the original's `is_default = 0, is_original = 1`, all only if the page
   still has no original and the item is processing. `ended`: on `Failed`,
   `items::refuse::refuse(tx, item, NotConvertible)` as the probe's does; on success,
   when no `convert` of the item is pending, enqueue `thumbnails`, then
   `items::ready::end_job`.
   - **Decoding a still picture** at full size: `image` first, as
     `thumbnails::decode::read_picture` does but with no resize, keeping 16 bits and
     alpha, reading the decoder's ICC profile and applying the EXIF orientation;
     otherwise `ffmpeg` writing one PNG frame of the whole picture to a pipe (the
     alpha plane merged as `thumbnails::decode` does), `-pix_fmt` `rgba64be` or
     `rgb48be` when the source has more than 8 bits a channel (from its `pix_fmt`), else
     `rgba` or `rgb24`, alpha by whether its `pix_fmt` has one. Its PNG carries the ICC
     profile ffmpeg found. A picture whose decoded pixels would exceed 1 GiB fails for
     good. `ffmpeg` exiting non-zero fails for good with its last stderr line; a
     timeout (10 minutes) or a spawn error retries; a missing program fails for good.
   - **PNG**: image's `PngEncoder` with the ICC profile set; 16 bits kept.
   - **AVIF**: convert to 8-bit sRGB with moxcms 0.8.1 from the ICC profile (none, or
     one moxcms rejects: taken as sRGB), then `AvifEncoder::new_with_speed_quality(_,
     AVIF_SPEED, AVIF_QUALITY)`, full chroma, alpha kept.
   - **Animated WebP**: `ffmpeg -i <src> -c:v libwebp_anim -lossless 1` (or `-quality
     90`), `-loop 0`, `-pix_fmt yuva420p` for lossy with alpha, `-f webp` to a scratch
     file in the library's scratch directory (`crate::scratch`), then into the store.
     The frame rate and size are kept by default.
8. **The sweep**: a processing item whose pending jobs are none, with no failed
   `thumbnails` job, is refused as now; that already covers a `convert` the runner
   failed (test it).
9. **Tests**: as the acceptance checks list; media made by `ffmpeg` in the test, each run
   under a time limit; waits on job events, never a fixed time.
10. **Documents**: as the acceptance check says.

Locally: narrowed `cargo test -p hoard-server` runs, `cargo test -p hoard-api`, `cargo
clippy -p hoard-server --all-targets`, `cargo xtask openapi`. One build at a time, each
with a time limit; the spike run alone. The full check runs in CI.

## Decisions made here

Owner's choices, 2026-12-17, written into [server.md](../design/server.md#converting)
and [dependencies.md](../design/dependencies.md#server):

- A JPEG XL is read by our own header reader (`xyb_encoded`, `jbrd`).
- A PNG conversion keeps the ICC profile; an AVIF's pixels are converted to sRGB with
  moxcms 0.8.1 (already in the tree).
- The orientation is applied to the pixels; no EXIF or XMP is carried.
- The AVIF quality is the lowest at which the measured photos score at least 90.

The orchestrator's: ravif speed 8 as the thumbnails'; lossy animated WebP at quality 90;
a 1 GiB bound on a decoded picture; the probe marks convertible versions in a column it
writes, which `Probe::ended` reads; a conversion's file name takes the new extension.

## State

Approved by the owner, 2026-12-17, with the large model for the implementer; the
measurement's sources approved and downloaded.

2026-12-17, implementer: step 1 run (`spikes/convert-avif-quality/`, results in its
`results/`, committed and **not yet deleted**). The rule picks a quality above 95: at
95 the photos score phone-12mp 88.66, large-45mp 89.19, alpha-photo-31mp 89.33,
camera-24mp 90.17, small-1280 92.19; phone-12mp first reaches 90 at 98 (6.7 MB, above
its 5.7 MB JPEG), and at 100 scores 90.69. Per the plan the implementer returned with
the numbers before going on. Done meanwhile, independent of the quality: the JPEG XL
reader (`formats::jxl`, step 4, its unit tests pass and it agrees with libjxl's own
lossless and lossy files), `formats::Conversion` and `formats::conversion` (step 5,
unit-tested), migration `0019-originals` (step 2, the migrations' tests pass). Nothing
uses them yet. The server.md table is not written.

## Next step

Replanned 2026-12-17 after the measurement (eda62a4): no quality up to 95 reached 90 on
every photo (95 gives 88.7 to 90.2; 98 is the lowest that reaches 90, larger than the
source JPEG). The owner chose **quality 95** (`AVIF_QUALITY = 95`, speed 8); server.md's
Converting bullet already says so. The implementer:

1. Writes the table (the main one and the 96 to 100 check), the machine and the choice
   into server.md under "Measured conversion quality", commits, and deletes the spike in
   the next commit.
2. Goes on from step 3. Two settled points: the animated WebP is read from `ffmpeg`'s
   stdout (no scratch file); a decode of an AVIF whose alpha plane ravif left out falls
   back to the picture alone, as `thumbnails::decode` does.
3. Also makes an animated JPEG XL (`ffprobe` format `jpegxl_anim`) an animation in the
   probe (`video_kind`), so that it is judged convertible and converted to animated
   WebP, with a unit test over a written report.
