# Slice: probe-metadata

- Track: backlog-probe, milestone M2 (backlog)
- Design areas: [server.md](../design/server.md#derivatives) ("Probing, as built"; Jobs'
  `probe`; [Converting](../design/server.md#converting) for the blob-writing pattern),
  [data-model.md](../design/data-model.md#fields),
  [dependencies.md](../design/dependencies.md),
  [decision 0092](../decisions/0092-what-a-files-own-metadata-fills.md)
- Issues taken: #106, #275, #280
- Model: large. The hardest decision left is reading untrusted containers (HEIF boxes,
  JPEG segments, IPTC records) without a panic, a runaway allocation or a refused item.

## Goal

A new item's empty fields are filled from everything its file says of itself (XMP, IPTC,
EXIF, tags), and a sound's embedded cover is its cover attachment.

## Acceptance checks

Named tests; `tests/probe.rs` unless said otherwise.

- [ ] The committed Photoshop JPEG, added through the API, has the title "Test document
  title string for metadata-extractor", the description "Test description string for
  metadata-extractor" and the artist "Test author string for metadata-extractor" (the
  whole creator of the XMP, not IPTC's cut one), and the content date
  2015-06-29T18:15:36+01:00.
- [ ] The committed iPhone HEIC is an image, `image/heic`, 3024 by 4032 (not a tile's 512
  by 512), dated 2020-05-04 18:39:11 by its EXIF (its offset if it has one, else the
  commit's zone), with no title, description, artist or rating.
- [ ] The committed AVIF sequence is an animation, `image/avif`, 150 by 150; the
  committed Matroska file is judged as its report says and neither fails the job.
  A `msf1` file, made in the test by changing a sequence's brand, is an animation of
  `image/heif-sequence`.
- [ ] Unit tests: XMP is found in JPEG, PNG (`iTXt`), WebP, TIFF and HEIF/AVIF; IPTC in
  JPEG and TIFF; each field's order of sources, language choice, list joining, rating
  and date rules below; an EXIF `ImageDescription` a camera writes by itself is ignored.
- [ ] Unit tests: truncated and hostile input (every prefix of each sample container up
  to a few KB; lengths past the end of the file; a box of size 0 or 1; XML that is
  malformed, holds a DTD or nests 100,000 deep) yields no metadata: no panic, no
  unbounded allocation.
- [ ] A field set by hand before the probe ends is kept, for description and rating too;
  probing again changes nothing and adds no second cover.
- [ ] A video's and a sound's `description` tag fills the description.
- [ ] An MP3, an M4A and a FLAC made with a JPEG or PNG cover have, once ready, one
  `cover` attachment whose bytes are the cover as embedded, with its media type and
  `cover.jpg` or `cover.png`; two sounds with one cover share the blob. A sound
  converted from outside the set (a WMA or ALAC with a cover) has it too. A sound with no
  cover has none. When `ffmpeg` cannot take the cover out, the item becomes ready
  without one.
- [ ] A still and an animated JPEG XL's media type is `image/jxl`; every format in
  `probe::media_type`'s reach that the set's documents call convertible has a type
  (#280): at least JPEG 2000 `image/jp2`, and a sound's or video's convertible
  containers the tests already name (AIFF, WMA/ASF, AVI, FLV, MPEG-TS, ...). `None` stays
  for a format unknown to the table.
- [ ] `cargo deny check licenses bans sources` passes with roxmltree added (CI).
- [ ] CI green on the head commit.

## Out of scope

- A sound's album: `album-field`, this track. Keywords to tags: `file-tags`, this track.
  `embedded` need not read either yet.
- Probing again (#106): dropped by the owner.
- XMP in videos, sounds and animations; XMP sidecar files; extended XMP (over 64 KB in a
  JPEG); XMP in a GIF; keywords, copyright, places and people in XMP. Issue.
- A picture whose `irot` and EXIF orientation disagree: the EXIF rule stays. Issue.
- The GNOME sound page showing the cover: issue. Android's shows a cover attachment
  already, by its code; not looked at on a phone.
- Converting the samples (#274).

## Plan

1. **Samples.** Copy from
   `/tmp/claude-1000/s/317100254847/scratchpad/samples/` into
   `crates/hoard-server/tests/media/`: `iphone.heic`, `photoshop.jpg`, `sequence.avif`,
   `libwebm.mkv` (and nothing else from there). Add `README.md` beside them: for each,
   source, licence, what wrote it, SHA-256, fetched 2026-12-23.
   - `iphone.heic`, `photoshop.jpg`: github.com/drewnoakes/metadata-extractor-images
     (`heic/IMG_2927.HEIC`, `jpg/Photoshop (3).jpg`); its README: "You are free to use
     these media files however you wish."
   - `sequence.avif`: github.com/AOMediaCodec/libavif
     (`tests/data/colors-animated-8bpc-alpha-exif-xmp.avif`), BSD-2-Clause: put
     libavif's copyright notice and BSD text in the folder (from `libavif-LICENSE`, its
     first licence only).
   - `libwebm.mkv`: github.com/webmproject/libwebm
     (`testing/testdata/matroska_doctype.mkv`), BSD-3-Clause: `libwebm-LICENSE` whole.
   Mark `*.heic *.avif *.mkv *.jpg` there as `binary` in a `.gitattributes`.
2. **`hoard_server::embedded`**, a new module; `probe.rs` only calls it.
   - `embedded/container.rs`: `pub(super) struct Packets { xmp: Option<Vec<u8>>, iptc:
     Option<Vec<u8>> }` and `packets(file) -> Packets`, choosing by the first bytes:
     JPEG APP1 `http://ns.adobe.com/xap/1.0/\0` and APP13 `Photoshop 3.0\0` (its `8BIM`
     resource 0x0404, joined over several APP13 segments), up to start of scan; PNG
     `iTXt` keyword `XML:com.adobe.xmp`, uncompressed; WebP `XMP ` chunk; HEIF/AVIF the
     `meta` box's first `iinf` item of type `mime` and content type
     `application/rdf+xml`, by `iloc` (construction methods 0 and 1). TIFF gives none
     here: its tags 700 and 33723 are read from the `exif::Exif` already parsed. Seek,
     do not read the whole file; a packet over 4 MiB is none.
   - `embedded/xmp.rs`: `parse(&[u8]) -> Option<Xmp>` with roxmltree (default options:
     no DTD; set `nodes_limit` to 100,000). A property is an attribute or an element of any
     top-level `rdf:Description`, matched by namespace URI, never by prefix.
   - `embedded/iptc.rs`: `parse(&[u8]) -> Iptc`: record 2 datasets 5, 55, 60, 80, 120;
     text is UTF-8 when 1:90 says so or when it is valid UTF-8, else Latin-1.
   - `embedded/mod.rs`: `pub struct Embedded { pub title, pub description, pub artist:
     Option<String>, pub rating: Option<u8>, pub date: Option<i64> }` and
     `pub fn of_picture(path: &Path, exif: Option<&exif::Exif>, zone: &TimeZone) ->
     Embedded`. Blocking; called in the `spawn_blocking` of `probe::read_file` that
     reads the EXIF, for `Kind::Image` only.
   - The rules. Each field takes the first source with a value that is not blank once
     trimmed; NULs are cut.

     | Field | XMP | then IPTC | then EXIF |
     |---|---|---|---|
     | title | `dc:title` | 2:05 | `XPTitle` (0x9C9B, UTF-16LE) |
     | description | `dc:description` | 2:120 | `ImageDescription` |
     | artist | `dc:creator`, joined with ", " | 2:80, joined with ", " | `Artist` |
     | rating | `xmp:Rating`, 1 to 5 (a decimal rounds; 0 and -1 are none) | | |
     | date | see below | | first of all |

     An `rdf:Alt` gives its `x-default`, else its first item. The date is EXIF's as now,
     then XMP `exif:DateTimeOriginal`, `photoshop:DateCreated`, IPTC 2:55 with 2:60,
     then `xmp:CreateDate`. An XMP date is `YYYY[-MM[-DD[Thh:mm[:ss[.s]][Z|±hh:mm]]]]`;
     missing parts are the earliest, a date without an offset is read in the zone.
     `ImageDescription` is ignored when it is one a camera writes by itself: a constant
     list in `embedded` ("OLYMPUS DIGITAL CAMERA", "SONY DSC", "KONICA MINOLTA DIGITAL
     CAMERA", "MINOLTA DIGITAL CAMERA", "SAMSUNG CAMERA PICTURES", "SAMSUNG", "DIGITAL
     CAMERA", "DCIM\..." paths as DJI writes them, "default"), compared trimmed and
     ignoring case.
3. **`probe.rs`.** `Tags` gains `description` (`description`, then
   `com.apple.quicktime.description`). `Meta` gains `description` and `rating`; `apply`
   fills them as it fills the title. A picture's fields come from `Embedded`, ffprobe's
   tags after them. `media_type` gains the formats of #275 and #280.
4. **A tiled HEIF's size.** For a file `by_brand` calls an image, a second run,
   `ffprobe -v error -print_format json -show_stream_groups`, reads the first "Tile Grid"
   group's component `width` and `height`; these replace the stream's before the EXIF
   orientation is applied. Its failure (an ffprobe before 7.0 has no such option) leaves
   the size as it was: never a refusal.
5. **The cover.** Only for a processing item with no `cover` attachment, whose first page's
   default version is `Kind::Audio`, once every page is judged: the first attached
   picture of codec `mjpeg` or `png` is copied out by `ffmpeg` (`-map 0:<index> -c copy`)
   to stdout, at most 64 MiB and 60 seconds, with `kill_on_drop`. It is stored as
   `convert.rs` stores a conversion: `blobs().pin()` held from before the bytes are
   written until the row is; the attachment goes in `apply`'s write, which looks again
   that the item exists and has no cover. Any failure to get or store it is logged and
   the probe goes on: a cover never refuses or retries an item.
6. **Docs.** server.md's Jobs and "Probing, as built" and its code table, tooling.md if
   the samples need a line, interaction.md, gnome-screens.md and android-screens.md where they say
   no item has a cover or an attachment before M3, brought to what is built.

Tests wait on the job or event as `probed` and `ready_with_thumbnails` do. Committing
`iphone.heic` also enqueues a 12-megapixel conversion: wait for the probe only, and
let the server stop. Run one cargo command at a time, `nice -n 10`, with `-j 4` and a
`timeout`: other sessions build on this machine.

## Decisions made here

By the owner, 2026-12-23, in
[decision 0092](../decisions/0092-what-a-files-own-metadata-fills.md) and
[data-model.md](../design/data-model.md#fields): what a file fills beyond a photo's title
and description; a cover is an attachment; album and tags are slices of their own.
roxmltree 0.21.3 ([dependencies.md](../design/dependencies.md)). The four samples may be
downloaded and committed.

## State

Built, 2026-12-23: every step of the plan. The crate's unit tests and `tests/probe.rs`,
`convert.rs`, `thumbnails.rs`, `items.rs`, `ingest.rs` and `media.rs` pass locally, as do
its lints and `cargo deny check licenses bans sources`. Not run: CI.

## Next step

The review ran once (extra large, 2026-12-23, on 5b5d5795). Fix these in the slice's own
files, each with a unit test; they are not reviewed again:

1. `embedded/mod.rs` `tag_bytes`: a tag over `MAX_PACKET` bytes (a `Long`: count x 4) is
   none, checked before cloning. Test: tag 700 of 4 MiB + 1.
2. The descriptions cameras write by themselves are skipped in XMP and IPTC too, and the
   next source is looked at.
3. `first_tile_grid` prefers the group whose `disposition.default` is 1, else the first.
4. `embedded/xmp.rs`: before parsing, a packet in which any stretch between two `<` holds
   more than 5,000 `=` is none (roxmltree compares an element's attributes pairwise; `<`
   cannot stand in an attribute's value, so a stretch holds at most one tag). Do not cap
   the whole packet: an edit history from Lightroom has many.
5. A date from XMP or IPTC in year 1 or before is no date (`0001-01-01` is written for
   "none"); older real years stay, for scans of old works.
6. `xmp_item` checks that a box is an `infe`.
7. A test that about 90,000 nested elements, under the node limit, parse without a stack
   overflow.

Filed instead: a cap on the text a file may fill, and the ffmpeg seam for the cover's test
(#273). Then: CI, scope, documents, close.
