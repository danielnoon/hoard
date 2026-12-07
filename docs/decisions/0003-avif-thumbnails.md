# 0003: Thumbnails are AVIF; Android 12 is the minimum

- Date: 2026-12-06
- Status: Accepted

## Context

Thumbnails are generated once per item and fetched constantly, so size matters more
than encode time. Candidates were lossy WebP (recommended for speed and universal
decoding), AVIF, JPEG and JPEG XL.

- AVIF gives smaller files at the same quality but encodes much more slowly.
- Android decodes AVIF natively only from version 12.
- The GNOME runtime decodes AVIF.
- JPEG XL has no decoder on Android.

## Decision

The owner chose AVIF, and chose to set the Android minimum to 12 so no decoder is
bundled in the app.

## Consequences

- First-time derivative generation for a large import takes longer. Encoder speed
  settings and job concurrency need tuning, and throughput should be measured early.
- Phones older than Android 12 are not supported.
- Decoding AVIF on the server (for AVIF originals) needs the dav1d C library.
- If encode time proves unacceptable, the fallback is WebP; derivatives are disposable,
  so switching format is a regeneration job, not a migration.
