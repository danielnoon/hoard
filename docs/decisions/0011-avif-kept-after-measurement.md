# 0011: AVIF stays after measurement; two sizes at speed 8, quality 60

- Date: 2026-12-06
- Status: Accepted

## Context

[Decision 0003](0003-avif-thumbnails.md) chose AVIF over the recommended WebP and asked
for encode throughput to be measured early, with WebP as the fallback. The
`spike-avif-throughput` slice measured it on the owner's desktop (Ryzen 5 5600X) with
the design's stack, `image` over ravif and rav1e
([numbers](../design/server.md#measured-thumbnail-cost)):

- At the same SSIMULACRA2 score, AVIF thumbnails are only 8–10 % smaller than lossy WebP
  on opaque photos, 40–50 % smaller on images with transparency, and about 16 % smaller
  over a photo-heavy library. ravif encodes 4:4:4 chroma only, which costs bytes on
  photos.
- They take 10–13× WebP's encode time, 2.3× the CPU per item once decode and resize are
  counted. A 256 and 512 px ladder costs about 2 hours per 100k items and 17–21 hours
  per 1M with every thread busy, against 0.7–0.9 and 7–9 hours for WebP.
- Adding a 1600 px preview multiplies the cost by about five (4 to 6.5 days per 1M).

## Decision

The owner kept AVIF, with a ladder of 256 and 512 pixels on the long edge and ravif at
speed 8, quality 60 (SSIMULACRA2 about 70). There is no screen-size preview.

## Consequences

- First-time generation of a large library is an overnight job rather than an evening
  one; new items cost about 0.3 s of CPU each.
- The saving is modest on photos; it matters most for images with transparency and for
  grid scrolling over slow links.
- Builds need `nasm`, or AVIF encoding is 2.5× slower.
- If a remote viewer needs fast first paint for huge originals, a preview is a separate
  derivative to add then, possibly made on first view rather than at ingest.
