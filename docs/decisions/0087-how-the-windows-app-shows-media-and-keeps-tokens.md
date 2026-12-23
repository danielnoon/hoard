# 0087: The Windows app decodes pictures in Rust, plays through FFmpegInteropX, and keeps tokens in Credential Manager

- Date: 2026-12-23
- Status: Accepted

## Context

Every client shows or plays the whole set of formats
([decision 0071](0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)), which was
judged against Android and the GNOME runtime only. Windows promises less of it.

Checked on 2026-12-23; nothing was run on Windows:

- **Pictures.** Windows decodes JPEG, PNG and GIF itself. WebP and AVIF come from Store
  extensions, shipped with Windows 11 from 24H2 but removable, and absent from CI's
  Windows Server runners. Hoard's thumbnails are AVIF with full chroma, which nobody
  has confirmed Windows decodes; WinUI has an open bug drawing some AVIF wrongly
  (microsoft-ui-xaml 12373). `BitmapImage` takes no request headers, and WinUI has no
  image-loading library with a cache, as Coil is on Android.
- **Playback.** Microsoft's codec tables do not promise the set: HEVC is an optional,
  sometimes paid, extension, and Ogg, Vorbis and WebM rest on removable ones.
  `MediaSource.CreateFromStream` plays from a stream the app supplies.
- **FFmpegInteropX** 2.1.0 (2026-07-08; Apache-2.0, over an LGPL FFmpeg package) feeds
  the standard player control from such a stream; few people maintain it.
  **LibVLCSharp** 3.10.2 (LGPL-2.1 or later, VideoLAN's) has an official WinUI control,
  about 140 MB of libVLC, and reports of blocking reads on app-supplied streams.
- **Tokens.** Credential Manager holds a generic credential of up to 2,560 bytes per
  Windows user; `PasswordVault` roams with the Microsoft account. Every store on
  Windows can be read by any program running as the same user.

## Decision

Owner's choices, 2026-12-23:

- **Pictures are decoded in Rust**, by the app's own code beside the core, and handed to
  the interface as pixels, over Windows' own codecs and over a spike of both. dav1d
  (BSD-2-Clause), through the `image` crate, decodes AVIF.
- **Video and audio play through FFmpegInteropX**, confirmed by a spike that plays one
  file of every format in the set, seeking, through the app's own stream. LibVLCSharp
  is the fallback if the spike fails. The stock player alone is not used.
- **Device tokens are kept in Credential Manager**, one generic credential per paired
  library, kept on that PC only, over a file encrypted with DPAPI.

## Consequences

- What a library shows does not depend on which extensions a PC has, and CI can test
  the pictures. Playback still needs a real machine: CI's runners have a software GPU.
- The token never leaves Hoard's own HTTP code: the grid's pictures and the player's
  bytes are both fetched by it, as on GNOME
  ([decision 0065](0065-gnome-playback-reads-through-the-apps-own-source.md)).
- The app owns its picture pipeline: fetching, a bounded cache, decoding off the
  interface's thread, cancelling. Its cost while a grid of 100,000 items scrolls is
  unmeasured.
- dav1d is C, built with meson and nasm, for MSVC; that build is untried.
  [dependencies.md](../design/dependencies.md) ruled it out for the server, which has
  ffmpeg; the client has no such program to ask.
- The app ships decoders for H.264, HEVC and AAC in its player's FFmpeg as well as in
  the server's.
