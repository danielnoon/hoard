# Slice: probe-and-thumbnails

- Track: `backlog-server-storage`, milestone M2
- Design areas: [server.md](../design/server.md) (Derivatives: "Probing, as built" and "Thumbnails, as built"; Formats, read only)
- Issues taken: #105, #109
- Model: medium. The plan follows the probe's and the decoder's existing patterns. The hardest thing left to the implementer is reading ffprobe's report for rotation, pixel shape and the alpha stream right, across ffprobe's JSON shapes. That is checked against real files that ffmpeg makes in the tests.

## Goal

A video's or an animation's stored width and height are the shape it is shown in: rotation and pixel shape applied. Its content date prefers the time it was shot over the time it was muxed. The thumbnail of an AVIF with transparency keeps that transparency.

## Acceptance checks

- [ ] **#105, rotation:** a video whose first picture stream carries a display matrix of 90 or 270 degrees (ffprobe's `side_data_list`, `side_data_type` "Display Matrix", `rotation` ±90 or ±270) is stored with its width and height swapped. Shown by a `probe::tests` unit test on ffprobe JSON, and by an integration test in `tests/probe.rs`: a 64×48 video that ffmpeg makes and then copies with a 90° display matrix (`ffmpeg -display_rotation 90 -i made.mp4 -c copy turned.mp4`; checked on 2026-12-16 with ffmpeg 8.1 and `mpeg4`, ffprobe then reports `rotation: 90`) is probed as 48×64.
- [ ] **#105, pixel shape:** a video whose `sample_aspect_ratio` is not 1:1 (and not `0:1` or missing) has its width multiplied by it, rounded, before any swap. For example, 720×480 at 32:27 is stored as 853×480. Shown by a `probe::tests` unit test, and by the integration test with a file ffmpeg makes with `setsar`.
- [ ] **#105, both only for video and animation:** an `image` keeps its size as now (EXIF orientation for photos), so no picture is turned twice. Shown by a unit test: a JPEG-style report with a display matrix keeps its width and height.
- [ ] **#105, date:** a video's or a sound's content date is read in this order: QuickTime's `com.apple.quicktime.creationdate` (RFC 3339, or ISO 8601 with a `+hhmm` offset, as Apple writes it), then a `date` tag that holds a time, then `creation_time`, then a `date` tag that is a year or a day. Shown by `probe::tests` unit tests: each pair of keys present at once, and Apple's `2023-06-01T10:00:00+0200`.
- [ ] **#109:** the thumbnail of an AVIF with an alpha plane has an alpha channel, and a pixel that was half transparent in the source is about half transparent (alpha within 112..=144 of 128) in the 256 thumbnail. Shown by a `thumbnails` test on a fixture that ffmpeg makes from an RGBA PNG: a colour stream and an alpha stream, as decode.rs's existing tests make their fixtures. A test also shows that an AVIF without alpha still makes its thumbnail.
- [ ] `docs/design/server.md` ("Probing, as built" and "Thumbnails, as built") says what is built. Clippy and fmt pass on `hoard-server`, nothing waits a fixed time, and CI passes.

## Out of scope

- Probing again (#106), deferred by the owner on 2026-12-16 until `formats-server` settles what a probe does to a ready item. #106 stays open with a comment saying so, together with its other points (XMP, a photo's title or description, an album, cover art as a field, a pass with real camera files).
- #109's other two points. A file that is no picture costs two ffmpeg runs: `format-set` makes that moot, since the probe refuses such a file before thumbnails are made. Encoding the two sizes in parallel: filed as a new issue. #109 closes with this slice.
- An AVIF or HEIC whose picture is a grid of tiles (`-map 0:v:0` takes one tile), and the `irot`/`imir` turn of a HEIF picture: not asked for. If the implementer sees either in passing, it is a new issue.
- Anything of `format-set` (kinds, judging, refusing): that is the next track's.

## Plan

1. **Rotation and pixel shape (`crates/hoard-server/src/probe.rs`)**
   - `Stream` gains `sample_aspect_ratio: Option<String>` and `side_data_list: Vec<SideData>` (`#[serde(default)]`), where `SideData { side_data_type: Option<String>, rotation: Option<f64> }`. `rotation` is a number in ffprobe's JSON, an integer in some versions and fractional in others. Also read the older `tags.rotate` (text, degrees) as a fallback.
   - `fn displayed(stream: &Stream, width: u32, height: u32) -> (u32, u32)`: multiply the width by a valid SAR (both parts > 0, not 1:1), rounded and at least 1. Then swap when the rotation, normalised to 0..360 and rounded to the nearest 90, is 90 or 270.
   - `facts` applies `displayed` when the kind is `Video` or `Animation`, and leaves `Image` as now. Unit tests on JSON, following the existing `report(json!(…))` tests.
2. **Date order (`probe.rs`, `tags`, `parse_date`)**
   - Find `com.apple.quicktime.creationdate` first. Then `date` when it holds a time (more than a day, i.e. it parses as a moment). Then `creation_time`. Then `date` as a year or day.
   - `parse_date` also accepts ISO 8601 with a `+hhmm` or `-hhmm` offset and no colon. Through `jiff`, already a dependency: try `jiff::Timestamp::from_str`, then a `strptime` with `%Y-%m-%dT%H:%M:%S%z`.
   - Unit tests as in the acceptance check.
3. **Integration test (`crates/hoard-server/tests/probe.rs`)**
   - Make the two videos with the `ffmpeg` program, as `tests/thumbnails.rs` or decode.rs's tests make fixtures (`testsrc`, a few frames). Commit them through the server, wait for the item to be ready (the existing helpers), and read `width` and `height` from `GET /api/items/{id}`.
4. **AVIF alpha (`crates/hoard-server/src/thumbnails/decode.rs`)**
   - Before the ffmpeg frame, when the file's first bytes are an ISO BMFF `ftyp` box whose major brand, or one of whose compatible brands, is `avif` or `avis`, run `ffprobe` (through `probe::ffprobe`, already public) on it. If it has a second video stream that is not an attached picture, with a `gray`-family pixel format and the same width and height as the first, use `-filter_complex "[0:v:0][0:v:1]alphamerge,<video_filter>"` in place of `-map 0:v:0 -vf <video_filter>`. Otherwise run as now. A failure of that ffprobe run is no alpha, not a failure.
   - The PNG that ffmpeg pipes out then carries alpha (`rgba`), and the pipeline already encodes RGBA when the picture has alpha. Check that `video_filter`'s scale and crop keep it (`format=rgba` at its end if needed).
   - Tests in decode.rs's `tests` module, beside `a_video_with_non_square_pixels_is_shown_in_its_shape`. Make the AVIF with ffmpeg: `-i rgba.png -filter_complex "[0:v]format=rgba,split[c][a];[c]format=yuv420p[cy];[a]alphaextract,format=gray,setparams=colorspace=bt709[al]" -map "[cy]" -map "[al]" -c:v libaom-av1 -still-picture 1 out.avif`. The orchestrator checked on 2026-12-16 that ffmpeg 8.1 reads this file back as `yuv420p` and `gray` streams, and that `alphamerge` gives alpha 127 for a half-transparent source. Then decode, and check `has_alpha()` and the pixel's alpha. A second test runs the same for an AVIF without the alpha stream.
5. **Documentation**: server.md, "Probing, as built" (the rotation, the pixel shape, the date order; take "or a video's rotation" out of the not-read list) and "Thumbnails, as built" (the AVIF alpha path). In `docs/design/api.md` or the OpenAPI descriptions, if a version's `width`/`height` are described there, say they are the shown size.

## Decisions made here

- **#106 (owner, 2026-12-16):** probing again is deferred until `formats-server` has settled what a probe does to a ready item. This slice does #105 and #109 only. The roadmap line is changed to match.
- **Date order (approved by the owner with the plan, 2026-12-16):** QuickTime's creation date, then a `date` with a time, then `creation_time`, then a `date` that is a year or a day. A year-only `date` must not beat a precise `creation_time`.
- **Rotation and pixel shape only for video and animation:** photos keep EXIF, so nothing is turned twice.

## State

Approved by the owner, 2026-12-16. Implemented steps 1 to 5 (probe rotation, pixel shape, date order, AVIF alpha, server.md); tests pass locally. Awaiting the orchestrator's review and CI.

- Orchestrator's check: the tests pass locally (lib `probe`/`thumbnails` 41, `tests/probe.rs` 10, `tests/thumbnails.rs` 12), and the scope matches the plan. The independent review (large model) ran once. Its findings are below, to be fixed in one round that is not reviewed again. Dropped from the review: a second gray AVIF stream that might be a depth or gain map rather than alpha (uncertain; it goes under "Not verified"), and `by_brand` reading only the major brand while `is_avif` also reads the compatible brands (consistent with the plan; `format-set` rewrites `by_brand`).

## Next step

Implementer: fix these review findings, each test-first, then report.

1. **Defect: an animated GIF (or APNG) is stretched by a pixel shape that nothing shows** (`probe.rs`, `facts`/`displayed`). For example, `ffmpeg -f lavfi -i testsrc=size=64x48:rate=5:duration=1 -vf setsar=2/1 -frames:v 5 wide.gif` gives `sample_aspect_ratio=2:1` and is stored as 128×48. Browsers, the apps and Hoard's own thumbnail (decoded by `image`) ignore it. Fix: apply the pixel shape to `Kind::Video` only, and keep the rotation for video and animation. Add a unit test (an animation report with SAR 2:1 keeps its width) and update server.md's sentence.
2. **A date test that proves nothing.** In `a_content_date_prefers_the_time_it_was_shot_over_the_time_it_was_muxed`, the Apple-versus-`date` pair uses the same instant. Give `date` a different moment so that the order is shown, and add a case with a `-hhmm` offset.
3. **The alpha path loses the thumbnail when it fails** (`thumbnails/decode.rs`). When `alpha` is true and the `alphamerge` command gives no frame at either try, fall back to the plain `-map 0:v:0` command, as before this slice. Test: a file with the AVIF brand whose alpha command fails still gets a picture. If no real file can make it fail, inject the failure with a test-only seam: give `frame` the filter to use, and call it with a deliberately broken alpha filter.
4. **Unit tests for `Report::has_alpha_stream`** on JSON: a second stream that is an attached picture, one in a `yuv` format, one of a different size, and a single stream each give `false`; a gray stream of the same size gives `true`.
5. **`is_avif` and an `ftyp` box of size 1 or 0** (`decode.rs`). Handle a 64-bit `largesize` (size 1: the major brand at bytes 16..20, and the compatible brands after the 16-byte header and the 8 bytes of brand and version) and size 0 (the box runs to the end of what was read). Unit tests for both.

Then run the tests of what changed, clippy on `hoard-server` and `cargo fmt --all --check`, commit, and report as before.
