# Media samples

Real files the server's tests read, for what `ffmpeg` cannot make. All were fetched on
2026-12-23 and are unchanged.

| File | What it is and what wrote it | Source | Licence |
|---|---|---|---|
| `iphone.heic` | A photo made of 48 tiles, by an iPhone 11 Pro with iOS 13.4.1 | [metadata-extractor-images](https://github.com/drewnoakes/metadata-extractor-images), `heic/IMG_2927.HEIC` | Its README: "You are free to use these media files however you wish." |
| `photoshop.jpg` | A JPEG with XMP and IPTC, by Adobe Photoshop CS6 (Windows) | The same, `jpg/Photoshop (3).jpg` | The same |
| `sequence.avif` | An animated AVIF of five frames with transparency, EXIF and XMP, by libavif for its tests | [libavif](https://github.com/AOMediaCodec/libavif), `tests/data/colors-animated-8bpc-alpha-exif-xmp.avif` | BSD-2-Clause, [libavif-LICENSE](libavif-LICENSE) |
| `libwebm.mkv` | A Matroska file with a track of no known codec and no frames, by libwebm's muxer tests | [libwebm](https://github.com/webmproject/libwebm), `testing/testdata/matroska_doctype.mkv` | BSD-3-Clause, [libwebm-LICENSE](libwebm-LICENSE) |

SHA-256:

```text
c00f914293509bc0056c6c8827cbf4dfb089aacb632b4b510276ec95be03097d  iphone.heic
64555969b325525cf729f3029e42c042ac607e40246f5b4cf1ffe42c7c0be7f1  photoshop.jpg
c2e38681057c15009c4b76ea08cea68cdde80806abd41d42a646f697bf5aabb2  sequence.avif
fee1f1b58bdda0696a92eea751e7bf8bf677413fd66cafac94ed26c93fdd4d73  libwebm.mkv
```
