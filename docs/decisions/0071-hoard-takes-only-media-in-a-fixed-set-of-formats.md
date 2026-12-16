# 0071: Hoard takes only media, in a fixed set of formats, and converts into it

- Date: 2026-12-16
- Status: Accepted

## Context

The design took any file. An item's kind was image, animation, video, audio or other; a
file of no kind was stored with a generic icon; originals were played directly, and each
client said it could not show or play what its platform had no decoder for. With both
viewers built, the owner's library showed the cost: its JPEG XL pictures say "Can't show
this image" on Android, and a VP9 Profile 1 (4:4:4) WebM plays on the desktop and not on
the phone. What a library held depended on the device looking at it, and a zip or a text
file made Hoard a strange file manager.

Checked on 2026-12-16. Android's supported-formats page and the Android 16 compatibility
definition promise, on every device from Android 12: JPEG, PNG, GIF, WebP and 8-bit AVIF
pictures; H.264 Baseline and Main, HEVC Main, VP8, VP9 and AV1 Main video (AV1 required
from Android 14, shipped as software from Android 10); AAC, MP3, Opus, Vorbis, FLAC and
PCM sound. HEIC and 10-bit AVIF are device-optional. JPEG XL, TIFF, 10-bit H.264 and
HEVC, and 4:4:4 video are promised nowhere. The GNOME 51 runtime decodes all of these,
and its ffmpeg (8.1.4, read in the installed Flatpak) encodes with SVT-AV1 4.2.0,
libopus 1.6.1 and libwebp 1.6.0; libx264 is there only through the GPL codecs-extra
extension.

## Decision

Owner's choices, 2026-12-16:

- **Hoard takes only media.** Kinds are image, animation, video and audio. A file that
  is none of them is refused as an item; any file may still be an attachment of one.
  Documents (PDF, comic archives, e-books) are refused for now.
- **A fixed set of formats** that the server and every client show
  ([server.md](../design/server.md#formats)): JPEG, PNG, WebP, 8-bit AVIF and GIF
  pictures; GIF and animated WebP; H.264, HEVC, VP8, VP9 and AV1 video at 8-bit 4:2:0
  (AV1 also at 10-bit) in MP4, WebM or Matroska; MP3, AAC, Opus, Vorbis, FLAC and WAV.
- **The server converts what it can read but that is outside the set**: a lossless
  picture to PNG and a lossy one to AVIF; an animation to animated WebP; a video to AV1
  by SVT-AV1 with Opus sound in MP4, over VP9 (larger, slower to encode, no promised
  10-bit) and H.264 (x264 is GPL); lossless sound to FLAC and lossy sound to Opus.
  Streams already in the set are copied, not encoded again.
- **The original is kept**, as a version of its own that the viewer never shows. The
  conversion is the page's default version. "Open in Another App" hands over the file
  Hoard shows, and "Open Original in Another App" the original, where there is one.
- **A job converts at ingest**, and the item stays processing until it ends
  ([decision 0057](0057-an-item-appears-once-its-thumbnails-are-made.md)). A file that
  cannot be converted is refused, and so is one whose `probe` or conversion fails for
  any other reason, over keeping it processing and trying again at each start.
- **No upgrade path.** Nothing is released: a library made before this is made again by
  adding its files.
- **Built in M2**, as the tracks `formats-server` and `formats-clients`. Playing
  animations on GNOME (issue #227) joins them.

## Consequences

- Every item in a grid shows on every device. The pages for a file of no kind go, with
  its icon; "Can't play" remains only as a failure (a damaged file, a runtime without
  its codecs).
- A converted file costs its bytes on top of the original's, and a video outside the
  set about its own length in CPU time on the owner's desktop (an estimate; the slice
  measures). A long one is invisible until it is converted.
- The set leans on five things Android's documents do not promise: H.264 High
  profile, FLAC beyond stereo at 48 kHz, and AV1 on Android 12 and 13 where a phone has
  only the software decoder (the owner's choice); an AVIF with full chroma, which every
  thumbnail already is, and a WAV of more than 16 bits (found in this record's review).
  It bounds no resolution or level.
- No item is ready with a default version outside the set, so a `probe` or a
  conversion that ends any way but in success refuses its file. That replaces two
  phrases of [decision 0057](0057-an-item-appears-once-its-thumbnails-are-made.md) for
  those jobs: "failed after their attempts" as an ending that makes an item ready, and
  "A failed job still ends". Both hold from now on for `thumbnails` alone; the rest of
  0057 stands.
- Converting depends on the installed ffmpeg's encoders as well as its decoders.
- The set can change: a format that joins it makes its conversions unneeded, and one
  that leaves it needs them made. Both are a later decision's.
- [Decision 0046](0046-ffmpeg-decodes-what-image-cannot-and-no-video-previews.md)
  stands: ffmpeg decodes what `image` cannot, for conversions as for thumbnails.
