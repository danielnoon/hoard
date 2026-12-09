# Slice: probe-and-metadata

- Track: ingest, milestone M1
- Design areas: [server.md](../design/server.md#derivatives) (Derivatives' bullets on
  probing and metadata, Jobs, Blob store and its seam, Ingest's "The commit", Events),
  [data-model.md](../design/data-model.md#fields) (built-in fields),
  [dependencies.md](../design/dependencies.md#server), [tooling.md](../design/tooling.md)
  (what the container and CI install), [core.md](../design/core.md) (`hoard-dev`)
- Model: medium (Sonnet). The hardest decision left to the implementer is reading
  ffprobe's and EXIF's output into the fields by the rules below, and giving jobs the
  blob store and the event hub without changing how the runner behaves; the plan fixes
  the rules and the shape.

## Goal

A committed item gets a `probe` job that reads each of its files with `ffprobe` (and a
photo's EXIF in-process) and sets their kind, media type, width, height and duration, and
fills the item's empty content date, title and artist from the file's embedded metadata.

## Acceptance checks

Tests in `crates/hoard-server/tests/probe.rs` (through the API, media made at test time
with `ffmpeg -f lavfi`) and unit tests in the probe module, unless a check says otherwise.

- [x] A commit that makes an item enqueues one `probe` job in the same write (an
      `existing`, `restored` or `hidden` commit enqueues none). A unit test reads the
      `jobs` table after `ingest::commit`.
- [x] After the job: a PNG committed as `other` (no `filetype`, no extension) is `image`
      with `image/png`, its width and height, no duration; an MP4 is `video`, `video/mp4`,
      width, height and duration in ms; an Ogg Vorbis is `audio`, `audio/ogg`, its
      duration; a 3-frame GIF is `animation`, `image/gif`; a 1-frame GIF is `image`.
      Shown by `GET /api/items/{id}` once the job has succeeded.
- [x] Embedded metadata fills the item's empty fields: an Ogg with `title`, `artist` and
      `date=2019` tags gets that title and artist and the content date 2019-01-01 00:00 in
      the commit's zone; an MP4 with `creation_time=2020-05-01T10:00:00Z` gets that
      moment; a JPEG whose EXIF has `DateTimeOriginal` 2021:06:15 12:00:00 and no offset,
      committed with `time_zone: "Europe/Berlin"`, gets 2021-06-15T10:00:00Z (summer
      time), and with no zone 12:00Z; with `OffsetTimeOriginal` `-05:00` it gets 17:00Z
      whatever the zone.
- [x] A field already set is not overwritten: an item whose title was set through
      `PATCH /api/items/{id}/fields` before the job ran keeps it. The job does not change
      the item's changed date or changed by.
- [x] EXIF orientation 5 to 8 swaps the width and height read (unit test on the mapping).
- [x] A file ffprobe cannot read (random bytes) leaves the version as committed and the
      job succeeds. `ffprobe` missing from `PATH` fails the job permanently with a message
      saying so (unit test running the probe with a program name that does not exist).
- [x] The job runs twice to the same result (run it again directly; the item is equal).
- [x] When the job changed something it publishes one `items_changed` with `device`
      null, the item's places and `hidden` as its sensitivity; when it changed nothing,
      none. Read on the event stream.
- [x] `time_zone` in `CommitRequest` is optional; a name jiff does not know is
      `invalid_request` and consumes nothing.
- [x] `BlobStore::local_path` answers the stored file's path, or `None` for a blob not
      stored (unit test in `blobs`).
- [x] CI's check job installs ffmpeg (shown by reading `.github/workflows/ci.yml`; the
      job itself runs when the pull request is open).
- [x] `openapi.json` regenerated; `cargo xtask check` passes (deny included, with
      BSD-2-Clause allowed).

## Out of scope

- XMP, a photo's title or description from EXIF, an audio file's album, cover art:
  later, as issues if wanted.
- Re-probing existing items (a probe for items committed before this slice): no released
  library has any.
- A setting for where `ffprobe` is; it is found on `PATH`. The Flatpak's runtime has it
  (M2 packaging).
- Thumbnails and poster frames: `derivatives`.
- Video rotation metadata (`displaymatrix`): width and height are the coded ones. Issue.
- The apps sending their zone: `core-uploads` (the core call already carries the
  field).

## Plan

Follow the job pattern in [server.md](../design/server.md#adding-a-job-kind) and the
runner's tests.

1. **Environment.** ffmpeg is installed in the development container already (8.1.2,
   2026-12-09). Add `sudo apt-get update && sudo apt-get install -y --no-install-recommends ffmpeg`
   as a step of the `check` job in `.github/workflows/ci.yml`, before the check. Say so
   in tooling.md (what a session's container and CI install).
2. **Dependencies.** In `hoard-server`: `kamadak-exif = "0.6.2"` (library `exif`),
   `jiff = "1.1.1"` (default features), tokio's `process` feature. `deny.toml`: allow
   `BSD-2-Clause` with a comment naming kamadak-exif (rav1e follows in `derivatives`).
   dependencies.md already records both (this slice's plan commit).
3. **The blob store lends a path.** `BlobStore::local_path(&self, id: &BlobId) ->
   Option<PathBuf>`: the stored file, for an outside program to read, `None` when nothing
   is stored under `id`. Its doc comment and server.md's seam say a later non-local
   backend would stage a temporary copy here. The caller only reads it.
4. **Jobs see the library.** `jobs::Context` gains `blobs() -> &BlobStore` and
   `events() -> &Events`; `Jobs::recover` takes them (`Server::open` passes its own).
   Existing runner tests pass them in. Nothing about scheduling changes.
5. **The commit names a zone.** `CommitRequest.time_zone: Option<String>` (IANA name),
   checked with `jiff::tz::TimeZone::get` before anything moves (`invalid_request`).
   `ingest::enqueue_jobs(tx, item, time_zone: Option<&str>)` enqueues
   `Probe { item, time_zone }`.
6. **`hoard_server::probe`** (new module):
   - `Probe { item: ItemId, time_zone: Option<String> }`, `KIND = "probe"`,
     `CONCURRENCY = 2`, other defaults.
   - `ffprobe(path) -> Result<Option<Report>, Failure>`: runs `ffprobe -v error
     -print_format json -show_format -show_streams <path>` with `tokio::process`,
     `kill_on_drop`, a 60 s timeout (retryable), output read whole; a spawn error of
     `NotFound` is permanent ("ffprobe is not installed"); a non-zero exit is `None` (not
     a media file). `Report` is the serde shape of the fields used.
   - `facts(report) -> Facts { kind, media_type, width, height, duration_ms }`: the first
     video stream whose `disposition.attached_pic` is 0 gives width and height; with none
     and an audio stream, `audio`; a video stream in format `gif` with `nb_frames` > 1,
     or codec `apng` or an animated `webp` (`nb_frames` > 1), is `animation`; a format
     `image2` or ending `_pipe`, or `gif`/`apng`/`webp` with one frame, is `image`;
     another video stream is `video`. Duration from `format.duration` for video, audio
     and animation, rounded to ms. Media type by format name and codec from a table:
     `png_pipe` image/png, `jpeg_pipe` image/jpeg, `webp_pipe` image/webp, `gif`
     image/gif, `apng` image/apng, `bmp_pipe` image/bmp, `tiff_pipe` image/tiff,
     `mov,mp4,...` video/mp4 (audio/mp4 when audio only), `matroska,webm` video/webm when
     the codecs are vp8, vp9, av1, opus or vorbis, else video/x-matroska, `ogg` audio/ogg,
     `mp3` audio/mpeg, `flac` audio/flac, `wav` audio/wav; otherwise the committed media
     type stays. Unit tests from ffprobe JSON written in the tests.
   - `tags(report) -> Tags { title, artist, date }`: the format's tags, then the first
     audio stream's, keys compared ignoring case; `date` from `creation_time` (RFC 3339)
     or `date` (`YYYY`, `YYYY-MM-DD`, or RFC 3339), a date without a time at midnight in
     the zone.
   - `exif_date(path, zone) -> Option<i64>` and `exif_orientation`: kamadak-exif on the
     file; `DateTimeOriginal` (else `DateTimeDigitized`) with `OffsetTimeOriginal` when
     present, else read in the zone with jiff (UTC without one). Run on images only.
   - `run`: read the item's versions (all pages, all versions) and the item's built-in
     fields in one read; for each version, `local_path`, probe, compute; the item's
     metadata from the default version of its first page only. Then one write: set each
     version's kind, media type, width, height, duration where they differ, and the
     item's title, artist and content date only where empty, without touching changed
     date or changed by; answer whether anything changed. An item that is gone is
     success. Between versions, give up with `Failure::stopped` when `is_stopping`.
     Publish `items_changed` with `device: None` when something changed.
   - Register in `jobs::kinds()`.
7. **Tests**, test-first. `tests/probe.rs`: a helper that makes a fixture with ffmpeg
   into a scratch directory, uploads and commits it, and waits (bounded, a few seconds)
   for the job's `succeeded` on the event stream or polls the item. The JPEG with EXIF
   is ffmpeg's one-frame JPEG with an APP1 segment the test inserts, its EXIF written by
   kamadak-exif's `experimental::Writer`.
8. **Core and `hoard-dev`.** The core's `CommitRequest` gains the field with the API
   type; `hoard-dev commit` gains `--time-zone <name>`.
9. **Docs.** server.md: Jobs (the `probe` kind; jobs see the blob store and events),
   the seam (`local_path`), Derivatives' bullets as built, "The commit" (`time_zone`,
   `enqueue_jobs` now enqueues `probe`), Events (jobs publish with `device: null`);
   data-model.md Fields (which built-in fields the probe fills, and that it never
   overwrites); tooling.md; core.md; `cargo xtask openapi`.

## Decisions made here

The owner's, 2026-12-09:

- kamadak-exif 0.6.2 for photos' EXIF; ffprobe's report for everything else; nom-exif
  and lofty dropped (dependencies.md).
- A zoneless EXIF date is read in the uploading client's zone, which the commit names
  by IANA name, with jiff 1.1.1 (against the recommendation of the server's zone;
  [decision 0045](../decisions/0045-a-zoneless-date-is-read-in-the-clients-zone.md),
  server.md, dependencies.md).
- The blob store lends a local path to outside programs, documented as part of the
  seam.
- ffmpeg is installed in the development container (done) and in CI; tests that need
  it fail without it.

The orchestrator's, for the owner to approve with this plan:

- One job kind, `probe`, per item, doing both the probe and the metadata, with
  concurrency 2.
- The probe sets a version's kind and media type from the file when it can tell them,
  overriding what the commit guessed; it fills title, artist and content date only when
  empty, from the first page's default version.
- A probe is the library's own work: it does not set the changed date or changed by.
- A file ffprobe cannot read is not a failure; a missing ffprobe is a permanent one.
- An audio `date` of a year alone is 1 January of that year at midnight in the zone.
- Width and height of a photo follow its EXIF orientation.
- The zone travels in the job's payload, not in a column: no migration.

## State

Approved by the owner, 2026-12-09, with the orchestrator's choices above as written.

Built, 2026-12-09: all nine plan steps; `cargo xtask check` passes. Awaiting the
orchestrator's check and review.

finish-slice (orchestrator, 2026-12-09):
1. Acceptance checks: each shown by its test in the orchestrator's `cargo xtask check`
   (7 in `tests/probe.rs`, 11 unit tests in `probe.rs`, the `ingest` and `blobs` unit
   tests); CI's ffmpeg step read in `ci.yml`. For "Not verified": CI's job has not run;
   real camera files, HEIC, animated WebP and MKV not probed (Matroska only as written
   JSON); "set before the job ran" shown as a re-probe after a PATCH; the 60 s timeout
   and stopping between versions untested; sensitivity as `hidden` in code only.
2. `cargo xtask check` passes (exit 0, every step, deny and android included).
3. Scope: every changed file is in the plan. Departures accepted: `Server::with_events`
   also rewires the runner's hub, the store and hub opened before `Jobs::recover`;
   `Failure::is_permanent`; `kind_column` `pub(crate)`; EXIF read once per file; an apng
   without a frame count is an animation; existing ingest tests wait for the probe.
4. Documentation: server.md, data-model.md, tooling.md, core.md, dependencies.md,
   decision 0045 compared and matching.
5. Review (Opus, one pass): six defects, all to fix; nothing filed or dropped. The
   reviewer's experiments are in `/tmp/claude-1000/s/585044954533/scratchpad/review-probe/`.
   - D1. A one-frame AVIF (and HEIC, through the same demuxer) is reported by ffprobe
     8.1.2 as format `mov,mp4,m4a,3gp,3g2,mj2`, codec av1, so `video_kind` makes it
     `video` and `media_type` `video/mp4`; EXIF is then not read. An ICO (format `ico`)
     is `video` too. Fix (the plan's table was incomplete; orchestrator's correction):
     in the mov format, the format tag `major_brand` decides first: `avif` is `image`
     `image/avif`; `avis` is `animation` `image/avif`; `heic`, `heix`, `heim`, `heis`
     are `image` `image/heic`; `mif1` is `image` `image/heif`; `msf1`, `hevc` are
     `animation` `image/heif-sequence`. The format `ico` is `image`,
     `image/vnd.microsoft.icon`. Unit tests from JSON as ffprobe writes it (the reviewer's
     AVIF and ICO reports), and a `tests/probe.rs` case for an AVIF made with ffmpeg.
   - D2. An animated WebP is `webp_pipe`, codec webp, width and height 0, no `nb_frames`
     in ffprobe 8.1.2, so it is never an animation. Fix: for a `webp_pipe` file, read the
     file's first 30 bytes: `RIFF....WEBPVP8X` with the animation flag (0x02 in the byte
     at offset 20) is `animation`, its width and height the VP8X canvas (24-bit
     little-endian at offsets 24 and 27, plus one each). A unit test on bytes; an
     integration case for a 3-frame WebP made with ffmpeg (`-c:v libwebp -loop 0`) if the
     container's ffmpeg can make one. APNG: ffprobe gives no frame count, and its `apng`
     demuxer is used only for animated PNG, so `apng` is always `animation`; correct
     server.md's sentence that says a one-frame apng is an image.
   - D3. The `ogg` row gives `audio/ogg` even when the file has a video stream. Fix:
     `video/ogg` when the kind is video, `audio/ogg` otherwise, as the mov row does.
   - D4. The version update matches `versions.id` alone; a rowid reused after a hard
     delete would let a late probe write onto another item's version. Fix: scope the
     update to the item (`AND page_id IN (SELECT id FROM pages WHERE item_id = ?)`).
   - D5. The write commits even if the job is aborted at the stop deadline, but the
     event is published after the await, so it can be lost (the rerun changes nothing
     and publishes nothing). Fix: run the write and the publish together in a task of
     their own (`tokio::spawn`), as `AppState::write_and_publish` does for requests, and
     await it.
   - D6. A present but unparseable `DateTimeOriginal` returns no date without trying
     `DateTimeDigitized`. Fix: fall back when the first does not parse. A unit test.

## Next step

The implementer fixes D1 to D6 above, brings server.md's probing bullets to match, runs `cargo xtask check` and reports; the orchestrator then reruns the check and closes the slice.
