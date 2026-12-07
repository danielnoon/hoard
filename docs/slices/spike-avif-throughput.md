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

- [ ] `server.md` § Derivatives has a dated measurements subsection naming the machine
  (Ryzen 5 5600X, 6 cores / 12 threads, 32 GB), the crate versions and build profile,
  and for each source image: decode, resize and encode time and output size at each
  candidate long edge, for each AVIF speed and quality setting tried.
- [ ] The same subsection gives lossy WebP time and size at a quality matched to the
  AVIF candidates by a perceptual score (SSIMULACRA2), so the cost of AVIF is visible.
- [ ] It gives throughput (items per second, one full ladder per item) with 1, 2, 4, 6,
  8 and 12 encodes in parallel, and the peak resident memory of each run.
- [ ] It gives estimated first-time generation time for 100k and 1M items, with the
  assumptions behind the estimate.
- [ ] The ladder and encoder settings the owner chose are written into `server.md` as
  settled; the **Open** line there and the row in `docs/design/README.md`'s open
  questions keep only the video preview format.
- [ ] If the owner changes the thumbnail format, the `pivot` skill has been run.
- [ ] `spikes/` is deleted before the pull request; nothing from it is merged.
- [ ] The roadmap box is ticked and `cargo xtask check --for-main` passes; its output is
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

## State

Slice file written; plan not yet approved.

## Next step

Get the plan, the test-image source and each benchmark crate approved by the owner.
