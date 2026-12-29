# 0149: An edited picture is written as a conversion writes

- Date: 2026-12-29
- Status: Accepted

## Context

An edit makes a new file. The library already writes pictures when it converts one
into the set ([0071](0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)): a PNG
from a lossless source, an AVIF at quality 95 from any other, with no EXIF or XMP.

## Decision

The owner chose the recommended option on 2026-12-29: an edited picture is written by
those rules, whatever the format of the version it was made from.

Over the format it had, a JPEG staying a JPEG and a WebP a WebP: familiar when a copy
is saved out of Hoard, at the cost of a quality to choose for each format and a lossy
WebP encoder, a new dependency.

## Consequences

- A JPEG's edit is an AVIF: smaller, about visually lossless, and a different format
  from its source in Save a Copy.
- The edit carries no EXIF or XMP. The item's fields were read when it was added and
  are not read again.
- No new encoder. An edit of an edit is encoded again from decoded pixels, at a
  quality where that costs little.
