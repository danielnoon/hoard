# 0046: ffmpeg decodes what `image` cannot, and v1 makes no video previews

- Date: 2026-12-09
- Status: Accepted

## Context

The design said still images are decoded by Rust image crates, AVIF originals through
dav1d (a C library every build would need), HEIC through libheif-rs as an optional LGPL
feature, and JPEG XL through jxl-oxide; and it left the format of short video previews
open for `derivatives`. Planning `derivatives`, two facts bore on both: ffmpeg is
installed beside the server anyway, for probing and poster frames, and its usual builds
decode AVIF, HEIC and JPEG XL; and no approved screen of either app plays a video
preview: a video's tile shows a thumbnail and a duration badge.

## Decision

Owner's choices, 2026-12-09:

- A thumbnail's source is decoded by the `image` crate when it can (JPEG, PNG, GIF, WebP,
  TIFF, BMP), and otherwise by ffmpeg, the same path as a video's poster frame and an
  audio file's cover art. No dav1d, libheif or jxl-oxide is linked into the server.
- There are no short video previews in v1. A video's tile is its poster-frame thumbnail.
  A design slice that wants previews chooses their format.

## Consequences

- The server builds with no C decoder library and no LGPL feature; issue #10's libdav1d
  part is no longer needed (nasm still is, for rav1e).
- Which AVIF, HEIC and JPEG XL originals get a thumbnail depends on the installed
  ffmpeg's build, which the server does not control: a minimal build makes none.
- Decoding through ffmpeg starts a process per file, slower than in-process decoding;
  it is used only for what `image` cannot read.
- Adding previews later is a new derivative kind and a job, with no change to
  thumbnails.
