# Slice: derivatives

- Track: ingest, milestone M1
- Design areas: [server.md](../design/server.md#derivatives) (Derivatives, Library
  directory, Jobs, the seam, Events, Where code goes),
  [interaction.md](../design/interaction.md#what-this-asks-of-other-slices) (its row for
  `derivatives`), [dependencies.md](../design/dependencies.md#server),
  [tooling.md](../design/tooling.md) (nasm in CI)
- Model: medium (Sonnet). The hardest decision left to the implementer is the picture
  pipeline's order (decode, orient, crop, resize, encode) and its two sources
  (`image`, else ffmpeg) with bounded memory and output; the plan fixes both, which
  leaves following them.

## Goal

A committed item gets a `thumbnails` job that makes AVIF thumbnails of 256 and 512 px on
the long edge from its first page's file (a picture, a video's poster frame or an audio
file's cover art), cut to 2:1 from the middle when longer, and stores them by the blob
they came from.

## Acceptance checks

Unit tests in the new modules and `crates/hoard-server/tests/thumbnails.rs` (through the
API, media made by ffmpeg at test time), unless a check says otherwise.

- [ ] A commit that makes an item enqueues one `thumbnails` job beside its `probe`, in
      the same write; other outcomes enqueue none (the `ingest` unit test extended).
- [ ] After the job, a 640×480 PNG has `derivatives/thumbnails/<2 hex>/<64 hex>-256.avif`
      and `-512.avif`, which decode (with ffmpeg, or ffprobe reports `av1` in an AVIF)
      to 256×192 and 512×384.
- [ ] Never upscaled: a 100×50 PNG gives both files at 100×50.
- [ ] Cut to 2:1: a 1000×200 PNG gives 256×128 and 512×256, from the middle (a test
      picture whose left and right fifths are another colour shows none of it at the
      thumbnail's edges); a 200×1000 gives 128×256 and 256×512.
- [ ] EXIF orientation is applied: a JPEG of 64×48 with orientation 6 gives a 48×64
      thumbnail.
- [ ] A video gets a poster frame: a 2 s MP4 at 320×240 gives 256×192 and 320×240 (not
      upscaled); a video shorter than the poster's moment still gets one.
- [ ] An AVIF original (made by ffmpeg) gets thumbnails through ffmpeg, as `image` here
      cannot decode it; an Ogg or MP3 with cover art gets thumbnails of the cover; one
      without has none and the job succeeds; random bytes have none and the job
      succeeds.
- [ ] Transparency is kept: an RGBA PNG's thumbnail has an alpha plane (ffprobe's
      `pix_fmt` or decoding shows alpha).
- [ ] Running the job again leaves the files as they were and publishes nothing;
      `ffmpeg` missing fails the job permanently, saying so, only when the file needed it
      (a unit test with a program name that does not exist).
- [ ] When the job made files it publishes one `items_changed` with `device` null, the
      item's places and its sensitivity as `hidden`.
- [ ] `Thumbnails::path(blob, size)` answers the file for `media-serving` when it exists,
      `None` otherwise (unit test). A stale temporary file is removed when the store opens.
- [ ] `nasm` is installed by CI's check job (read in `ci.yml`); `cargo xtask check`
      passes (deny included).

## Out of scope

- Serving thumbnails and their address in a grid: `media-serving`.
- Removing a removed blob's thumbnails: `trash-purge`.
- Thumbnails of pages other than the first, and of other versions (M3, with the paged
  viewer).
- Video previews (none in v1, decision 0046); a screen-size preview.
- Regenerating thumbnails for existing items, or after an encoder change: an issue.
- Limits beyond `image`'s default allocation limit (512 MiB) and the ffmpeg path's
  scale-down: an issue if a hostile picture shows a need.
- The Flatpak build's `nasm` (issue #10's last part): M2 packaging; #10 is closed with a
  comment saying so and a new issue for that part.

## Plan

Follow the `probe` job (`hoard_server::probe`) for the job's shape: the item's file
through `BlobStore::local_path`, `tokio::process` with `kill_on_drop` and a timeout, a
missing program permanent, work handed to blocking threads, the event published in a
task of its own with the write's pattern.

1. **Dependencies and environment.** `image = { version = "0.25.10", default-features =
   false, features = ["jpeg", "png", "gif", "webp", "tiff", "bmp", "avif", "nasm"] }` and
   `fast_image_resize = { version = "6.2.0", features = ["image"] }` in `hoard-server`.
   In the workspace `Cargo.toml`, `[profile.dev.package.rav1e]` (and `ravif`)
   `opt-level = 3`, so tests do not encode with an unoptimised rav1e. CI's check job
   installs `nasm` with ffmpeg. `deny.toml` already allows BSD-2-Clause (rav1e); update
   its comment. dependencies.md already records the choices (this slice's plan commit).
2. **The store, `hoard_server::thumbnails`.** `Thumbnails::open(library) -> io::Result<Thumbnails>`
   makes `derivatives/thumbnails/` with its 256 two-hex-digit folders (mode 0700, as the
   blob store's) and empties `derivatives/tmp/`; `Server::open` opens it after the blob
   store, `AppState` and the jobs' `Context` hold it (`Context::thumbnails()`).
   `path(&BlobId, Size) -> Option<PathBuf>` when the file exists; `write(&BlobId, Size,
   bytes)` writes to `derivatives/tmp/` and renames into place (no fsync: derivatives
   are disposable). `Size` is `Small` (256) or `Large` (512). Unit tests.
3. **The picture, `thumbnails::make`** (pure functions on an `image::DynamicImage`, unit
   tested): apply orientation; if the long edge is more than twice the short, crop the
   middle to exactly 2:1; for each size, resize with fast_image_resize (Lanczos3) so the
   long edge is `min(size, long edge)`, keeping the aspect ratio (round the short edge,
   at least 1); encode with `image::codecs::avif::AvifEncoder::new_with_speed_quality(w,
   8, 70)`, RGBA when the picture has alpha, else RGB.
4. **The source, `thumbnails::decode(path) -> Result<Option<DynamicImage>, Failure>`**,
   on a blocking thread for the `image` part:
   - `image::ImageReader::open(path)?.with_guessed_format()`; when it names a format the
     build decodes, decode with its orientation (`ImageDecoder::orientation`) and
     return it. A decode error falls through to ffmpeg.
   - Otherwise ffmpeg: `ffmpeg -v error -ss <t> -i <path> -map 0:v:0 -frames:v 1 -vf
     "scale='min(1024,iw)':'min(1024,ih)':force_original_aspect_ratio=decrease" -f
     image2pipe -c:v png -`, first with `t` = 1 s, and with `t` = 0 when that gives no
     frame. stdout read up to 64 MiB, 120 s timeout (retryable). The PNG is decoded with
     `image`. A non-zero exit or no output at `t` = 0 is `None` (no thumbnail). A spawn
     error of `NotFound` is permanent ("ffmpeg is not installed"). ffmpeg applies a
     video's rotation itself.
5. **The job, `Thumbnails { item: ItemId }`**, `KIND = "thumbnails"`, `CONCURRENCY = 2`,
   registered in `jobs::kinds()`, enqueued in `ingest::enqueue_jobs` after `Probe`. `run`:
   read the item's first page's default version's blob (an item gone is success); if both
   files exist, done, nothing published; `local_path` (a blob not stored is permanent);
   `decode`; `None` is success with nothing made; `make` both sizes on a blocking thread,
   checking `is_stopping` between steps; `write` both; then publish `items_changed`
   (`device: None`, the item's places from `items::state` read after, `hidden` its
   sensitivity) in a task of its own, as `probe` does.
6. **Tests**, test-first, as listed in the acceptance checks; fixtures made with
   `ffmpeg -f lavfi` (`testsrc`, `color`, `sine` with `-attach` or a second input as
   cover with `-disposition:v attached_pic`), the EXIF JPEG as the probe tests make it.
   Decode the AVIF outputs for their size with ffprobe in the tests.
7. **Docs.** server.md: Derivatives (as built: the store, the pipeline, the two sources,
   the job), Library directory, Jobs (the `thumbnails` kind; `Context::thumbnails`),
   "The commit" (`enqueue_jobs` enqueues both), Events, Where code goes; tooling.md
   (nasm in CI); dependencies.md's facts (nasm in CI now). Issue #10: the orchestrator
   comments and closes it, and files the Flatpak part.

## Decisions made here

The owner's, 2026-12-09, written into server.md, dependencies.md and
[decision 0046](../decisions/0046-ffmpeg-decodes-what-image-cannot-and-no-video-previews.md):

- No short video previews in v1; a video's tile is its poster-frame thumbnail (the open
  question closed).
- What `image` cannot decode (AVIF, HEIC, JPEG XL) is decoded by ffmpeg; no dav1d,
  libheif or jxl-oxide (issue #10's libdav1d part dropped; nasm stays).
- An audio file's thumbnail is its embedded cover art; none without.
- Only the first page's default version gets thumbnails.
- image 0.25.10 with default features off and `jpeg`, `png`, `gif`, `webp`, `tiff`,
  `bmp`, `avif`, `nasm`; fast_image_resize 6.2.0 with `image`.

The orchestrator's, for the owner to approve with this plan:

- Thumbnails are files only, named by the source blob and size under
  `derivatives/thumbnails/`, with no table: a file that exists is a thumbnail made.
  Duplicates share them.
- One `thumbnails` job per new item, enqueued at the commit beside `probe` and
  independent of it: the source is tried with `image` first and ffmpeg second, so it
  needs neither the probe's kind nor its duration. Concurrency 2.
- The poster frame is the frame at 1 s, or the first frame of a shorter video.
- The ffmpeg path scales to at most 1024 px before handing the frame over, bounding
  memory.
- Thumbnails are written without fsync: disposable, remade if lost.
- Debug builds compile rav1e and ravif optimised, so tests encode in reasonable time.

## State

Approved by the owner, 2026-12-09, with the orchestrator's choices above as written.
Built and checked: all seven plan steps, tests and docs; `cargo xtask check` passes.

## Next step

The orchestrator reviews the diff and closes the slice.
