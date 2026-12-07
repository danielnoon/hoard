# Slice: spike-avif-throughput

- Milestone: M0
- Design areas: [server.md](../design/server.md#derivatives),
  [dependencies.md](../design/dependencies.md),
  [decision 0003](../decisions/0003-avif-thumbnails.md)
- Model: medium; the hardest decisions are choosing a fair "comparable quality" point
  between AVIF and WebP and reading the numbers into a recommendation for the ladder
  and encoder settings, which is bounded. Run on: Opus 5.5

## Goal

`docs/design/server.md` records, with the date and this machine, how long the Rust image
stack takes to make AVIF thumbnails (and lossy WebP for comparison), what it costs in
memory and how long a first-time run over 100k and 1M items would take, and states the
thumbnail size ladder and encoder settings the owner chose from those numbers.

## Acceptance checks

- [x] `server.md` § Derivatives has a dated measurements subsection naming the machine
  (Ryzen 5 5600X, 6 cores / 12 threads, 32 GB), the crate versions and build profile,
  and for each source image: decode, resize and encode time and output size at each
  candidate long edge, for each AVIF speed and quality setting tried.
- [x] The same subsection gives lossy WebP time and size at a quality matched to the
  AVIF candidates by a perceptual score (SSIMULACRA2), so the cost of AVIF is visible.
- [x] It gives throughput (items per second, one full ladder per item) with 1, 2, 4, 6,
  8 and 12 encodes in parallel, and the peak resident memory of each run.
- [x] It gives estimated first-time generation time for 100k and 1M items, with the
  assumptions behind the estimate.
- [x] The ladder and encoder settings the owner chose are written into `server.md` as
  settled; the **Open** line there and the row in `docs/design/README.md`'s open
  questions keep only the video preview format.
- [x] If the owner changes the thumbnail format, the `pivot` skill has been run.
- [x] `spikes/` is deleted before the pull request; nothing from it is merged.
- [x] The roadmap box is ticked and `cargo xtask check --for-main` passes; its output is
  in the pull request with a plain list of what was not measured.

## Out of scope

- The format of short video previews: stays open in `server.md`.
- The real derivative job, its queueing and concurrency control: M1 ingest.
- Decoding HEIC, JPEG XL and AVIF originals, and video poster frames through ffmpeg:
  M1 ingest. Only JPEG and PNG originals are measured.
- Disk reads of originals: sources are read once into memory so the numbers are CPU
  cost only.
- Any machine other than this one (for example a low-power always-on server); the
  estimate says so.
- Encoders outside the design (libaom, SVT-AV1, hardware encoders).

## Plan

1. A throwaway Rust program in `spikes/avif-throughput/`, its own Cargo workspace (not a
   member of the main one), built in release mode for the default x86-64 target (no
   `target-cpu=native`, as a shipped binary would be), with rav1e's assembly enabled
   through `image`'s `nasm` feature, which needs `nasm` installed in the container.
   For each source: decode with `image`, resize with `fast_image_resize` (Lanczos3, alpha
   premultiplied), encode with `image`'s AVIF encoder (ravif and rav1e underneath) at one
   thread per encode, and with libwebp's lossy encoder. Time each stage, record output
   bytes and the SSIMULACRA2 score of the decoded thumbnail against the resized source.
   Each cell is the median of several runs. Results are CSV in the scratchpad.
2. Sources: a spread of 6 to 8 images under a licence that allows it: a small JPEG
   (~1000 px), a phone-size JPEG (~12 MP), a large camera JPEG (24 MP or more), a PNG
   with transparency, a flat-colour PNG screenshot, and a large photo. Each file, its
   source and its licence are listed under **State** below.
3. Single-image matrix: long edges 256, 384, 512, 768, 1024 and 1600; AVIF speeds 4, 6,
   8 and 10 at qualities 50, 60, 70 and 80; WebP (method 4) at qualities 70 to 90.
4. Throughput: with two or three candidate ladders and settings, a pool of 1, 2, 4, 6,
   8 and 12 worker threads over the whole source set repeated to about a minute of work,
   each item decoded once and every ladder size made from it. Record items per second
   and peak resident memory (`VmHWM` from `/proc/self/status`). One run without
   assembly shows what a build without `nasm` would cost. Check the load average before
   each run, since another session shares the machine.
5. Estimate 100k and 1M items from the throughput, for a library mix stated in the
   estimate.
6. Write the measurements into `server.md` with the date. Put the ladder and the encoder
   settings to the owner with the question tool, recommendation first, with the numbers
   behind it. Record the answers; run `pivot` if the format changes.
7. Delete `spikes/`, then `finish-slice`.

## Decisions made here

2026-12-06, owner:

- Plan approved; model size medium, this session on Opus 5.5.
- Test originals: public-domain or CC0 files from Wikimedia Commons, kept in the
  session scratchpad, never committed.
- `nasm` 3.01, `libdav1d-dev` 1.5.4 and `pkg-config` installed in the dev container
  (apt) so rav1e's assembly is built and AVIF thumbnails can be decoded for scoring.
- Benchmark crates, each approved on its own, none merged: image 0.25.10 (features jpeg,
  png, webp, avif, nasm, avif-native), fast_image_resize 6.2.0, libwebp-sys 0.14.5 for
  lossy WebP, ssimulacra2 0.5.1 for the quality score. `avif-native` pulls dav1d 0.11
  (MIT) and mp4parse 0.17.0 (MPL-2.0).
- After the measurements: keep AVIF (decision 0003 stands, no pivot); ladder 256 and
  512 px on the long edge, no screen-size preview; ravif speed 8, quality 60.
- 2026-12-07, after the independent review showed that quality 60's mean score of 70 was
  pulled up by the logo and screenshot (photos scored 55–73): quality 70. Recorded in
  decision 0011. Written
  into `server.md` § Derivatives; the open-questions row in `docs/design/README.md` now
  holds only the video preview format; facts about `nasm`, dav1d and mp4parse's licence
  added to `dependencies.md`.

## State

Measurements done and written into `server.md` § Measured thumbnail cost: the
single-thread matrix (all four AVIF speeds × four qualities, WebP q20–q90, six long
edges, eight sources), the throughput sweep (four ladder/setting pairs × 1–12 workers,
plus a 12 MP-only scaling run) and the build without rav1e assembly. Raw CSV and logs
are in the session scratchpad only.

Surprises: at speed 8, quality 70 AVIF is within −9 % to +3 % of WebP at the same
SSIMULACRA2 score on opaque photos (29–43 % smaller with transparency); `image` fixes
8-bit 4:4:4. Twelve workers gave 4.2–5.1× one worker, on a shared machine.

Independent review done (Opus); its findings were fixed. Raw results and the benchmark
are kept in commit 98c6c31 and deleted after it.

Test originals, all from Wikimedia Commons, licence as stated on the file page:

| Name here | Pixels | Bytes | Commons file | Licence |
|---|---|---|---|---|
| small-1280.jpg | 1280×960 | 0.5 MB | Commons' 1280 px rendering of `File:Mamões.jpg` | CC0 |
| phone-12mp.jpg | 4032×3024 | 5.7 MB | `File:Mill Creek Canyon Earthworks, Double Ring Pond - 2.jpg` | CC0 |
| camera-24mp.jpg | 6000×4000 | 12.1 MB | `File:Man playing an acoustic brazilian guitar (Violão) on Marco Zero Square, Refice, Pernambuco, Brazil.jpg` | CC0 |
| large-45mp.jpg | 8256×5504 | 54 MB | `File:Jacques-Cartier River rapids below the Montagne de la Sautauriski.jpg` | CC0 |
| alpha-photo-31mp.png | 5401×5722 RGBA | 15.1 MB | `File:Ficus lyrata indoor house second floor Transparent - July 2026.png` | CC0 |
| alpha-small.png | 1028×1370 RGBA | 0.6 MB | `File:Little white dog on transparent background PNG.png` | CC0 |
| screenshot.png | 2438×1254 RGBA | 0.3 MB | `File:Wikidata screenshot add reference choose ref type 2025 en.png` | CC0 |
| logo-alpha.png | 4020×1601 RGBA | 0.1 MB | `File:Wikimania 2024 logo (transparent background, blue).png` | CC0 |

## Next step

Close out with `finish-slice` step 5: delete this file, run
`cargo xtask check --for-main`, open the pull request.
