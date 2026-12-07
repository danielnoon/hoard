# 0011: AVIF stays after measurement, at 256 and 512 px, speed 8, quality 70

- Date: 2026-12-06
- Status: Accepted

## Context

[Decision 0003](0003-avif-thumbnails.md) chose AVIF over the recommended WebP and asked
for encode throughput to be measured early, with WebP as the fallback. The
`spike-avif-throughput` slice measured it on the owner's desktop (Ryzen 5 5600X) with
the design's stack, `image` over ravif and rav1e, which encodes 8-bit 4:4:4
([numbers](../design/server.md#measured-thumbnail-cost)). At speed 8, quality 70, with
WebP interpolated to the same SSIMULACRA2 score:

- AVIF thumbnails of opaque photos range from 9 % smaller to 3 % larger than WebP;
  images with transparency are 29 to 43 % smaller (WebP's alpha being lossless); over a
  photo-heavy library mix a 256+512 item is 12 % smaller (43.8 against 49.7 KiB).
- AVIF takes 9–11× WebP's encode time, and about 2.4× the CPU per item once decode and
  resize are counted. A 256 and 512 px ladder costs about 2 hours per 100k items and
  18–22 hours per 1M with every thread busy, against 0.7–0.9 and 7–9 hours for WebP.
- Adding a 1600 px preview multiplies the cost by about five (3.7 to 5.8 days per 1M).
- Quality 60 was chosen first on a mean score of about 70, which the logo and screenshot
  pulled up; on the photos it scored 55 to 73. The owner then chose quality 70, where
  the photos score 63 to 78.

## Decision

The owner kept AVIF, with a ladder of 256 and 512 pixels on the long edge and ravif at
speed 8, quality 70. There is no screen-size preview.

## Consequences

- First-time generation of a large library is an overnight job rather than an evening
  one; new items cost about a third of a second of CPU each.
- The saving over WebP is small on photos; it matters for images with transparency and
  for already-compressed small images. AVIF was kept for those, for the owner's earlier
  preference, and because the cost is a one-off.
- Builds need `nasm`, or AVIF encoding is 2.5× slower.
- If a remote viewer needs fast first paint for huge originals, a preview is a separate
  derivative to add then, possibly made on first view rather than at ingest.
