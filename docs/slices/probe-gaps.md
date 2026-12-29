# Slice: probe-gaps

- Track: `backlog-server`, milestone M3
- Design areas: [server.md](../design/server.md): "Derivatives" ("Probing"), the row of `PATCH /api/items/{id}/fields`; [data-model.md](../design/data-model.md): the item's fields and the custom fields' types
- Issues taken: #331, #332, #333, #334, #335
- Model: medium; the readers follow `embedded/container.rs`, which has the pattern for untrusted files, and the rules below leave no choice open

## Goal

The probe reads the metadata it misses today, gives a HEIF its right shape and a MOV or
3GP its own media type, and no text of an item is longer than a set bound.

## Acceptance checks

- [ ] #335: a MOV's version has the media type `video/quicktime`, a 3GP's `video/3gpp`, a
  3G2's `video/3gpp2`; an MP4's stays `video/mp4` and a file of these with sound only
  `audio/mp4` (unit tests, and a MOV made by ffmpeg in `tests/probe.rs`).
- [ ] #333: `iphone.heic` with its `irot` changed to a quarter turn is 4032 by 3024; the
  same with `irot` 0 and an EXIF orientation of 6 stays 3024 by 4032 (`tests/probe.rs`).
- [ ] #331: a FLAC and an Ogg (Vorbis, and Opus) whose Vorbis comments hold both a
  `DESCRIPTION` and a `COMMENT` give the item the first as its description; one with only
  a `COMMENT` gives none (`tests/probe.rs`).
- [ ] #332: XMP fills an item from an animated WebP, a GIF, `sequence.avif`'s format, an
  MP4 and a MOV; extended XMP of a JPEG fills a field its standard XMP lacks (unit tests
  in `embedded`, and one MP4 and one animation through the job).
- [ ] #334: a title, artist or album from a file is cut at 1,000 characters and a
  description at 10,000; `PATCH /api/items/{id}/fields` refuses longer ones, and a custom
  text field's value or a source over 10,000, with `invalid_request`, changing nothing;
  exactly the bound is taken.
- [ ] An issue is filed for what #332 leaves: sidecar files, and the properties for
  copyright, places and people.

## Out of scope

- XMP in `.xmp` sidecar files and the properties for copyright, places and people: both
  need a design (how a sidecar is added; fields an item does not have). A new issue.
- Files already in a library: nothing probes them again.
- The clients checking a text's length before they send it. A new issue.
- Anything in the conversion: `convert-gaps`.

## Plan

1. **Media types** (`probe.rs`, `media_type`): in the MP4 family, not audio, by
   `major_brand`: `qt` is `video/quicktime`, one that starts `3g2` `video/3gpp2`, any other
   that starts `3g` `video/3gpp`. `hoard-gnome/src/originals.rs` gives the two new types
   the extensions `3gp` and `3g2`, `hoard-core/src/viewer/records.rs` the name `3GP`.
2. **The turn of a HEIF** (`embedded/container.rs`): `pub fn quarter_turned(path) ->
   Option<bool>`, for a file whose bytes 4 to 8 are `ftyp`: the primary item (`pitm`,
   versions 0 and 1), its property associations (`iprp` / `ipma`, versions 0 and 1, with
   7- and 15-bit indexes) and the `irot` among `ipco`'s boxes they name (1-based). `true`
   for an angle of 1 or 3, `false` for another or no `irot`, `None` when the file is no
   HEIF or does not parse. In `probe.rs` a picture that `by_brand` calls an `Image` takes
   this in place of its EXIF orientation; with `None` it is not turned. (`ffprobe` 8.1
   prints no display matrix for a tile grid in its JSON, tried on 2026-12-28, so the file
   is read. EXIF's orientation only informs in a HEIF.)
3. **Vorbis comments** (a new `embedded/vorbis.rs`): `pub fn description(path) ->
   Option<String>`, the first non-blank `DESCRIPTION`, its name compared without case. In
   a FLAC, the metadata block of type 4. In an Ogg, the second packet of the first stream
   that is Vorbis (`\x03vorbis`), Opus (`OpusTags`) or FLAC (a block of type 4), put
   together over pages by their lacing; pages of other streams between are skipped. A
   comment block over `MAX_PACKET` is none, except that a FLAC's or an Ogg's
   `METADATA_BLOCK_PICTURE` may make one larger: read past comments without keeping them,
   at most 64 MiB in all. Used by the probe for the formats `flac` and `ogg` when the
   report's tags give no description. `ffprobe`'s `comment` is still not read.
4. **XMP in more files** (`embedded`): `of_picture` becomes what a picture, an animation or
   a video says of itself.
   - An animation is read as a picture is; the WebP and HEIF readers find its XMP already.
     A GIF's is the application extension `XMP DataXMP`, looked for before the first image,
     without its 258-byte trailer.
   - A video of the MP4 family: a `uuid` box
     `BE7ACFCB-97A9-42E8-9C71-999491E3AFAC` at the top level, else `moov` / `udta` /
     `XMP_`. No other video's.
   - Extended XMP of a JPEG: the APP1 segments that start
     `http://ns.adobe.com/xmp/extension/\0`, then 32 bytes of GUID, the whole length and
     this part's offset, four bytes each. The parts of the GUID that the standard packet's
     `xmpNote:HasExtendedXMP` (`http://ns.adobe.com/xmp/note/`) names are put together, at
     most `MAX_PACKET`, all of it there or none. It is parsed as a packet of its own and
     fills what the standard one lacks; keywords are the standard's, then its own.
   - For a video XMP comes before `ffprobe`'s tags for the texts and the rating, and after
     them for the date. Keywords tag a new item, as a picture's do.
5. **The bound**: `fields::MAX_LINE_CHARS = 1000` (title, artist, album) and
   `MAX_TEXT_CHARS = 10_000` (description, source, a custom text field), counted in
   characters. `built_in_value` and `custom_value` refuse a longer one as
   `valid_key` does. The probe cuts every text it fills, wherever it came from, at a
   character, and trims what is left. Texts already stored stay, and an edit of another
   field does not check them.
6. **Documents**: server.md "Probing" (media types, HEIF's turn, the XMP and Vorbis
   sources, the bound, and the sentences that say these are not read) and the `PATCH`
   row; data-model.md where it describes the texts and the text type.

Test files are made in the tests by ffmpeg or by hand, as the present ones are; none is
added to `tests/media`.

## Decisions made here

- The text bound is 1,000 and 10,000 characters, for files and the API; a file's text is
  cut, the API refuses (owner, 2026-12-28).
- `probe-and-convert` is two slices, `probe-gaps` and `convert-gaps`, and the track holds
  five (owner, 2026-12-28).

- An item's source has the bound of a description, and the keywords in a new video's XMP
  become tags, as a picture's do (owner, 2026-12-28, with the plan).

## State

Approved by the owner, 2026-12-28. Plan steps 1 to 6 are built and tested; the acceptance
checks that the implementer can show pass. "An issue is filed" is the orchestrator's.

Built (494a703d), and reviewed on the large model on 2026-12-28: no serious defect.

## Next step

The implementer fixes these, then the slice closes. The fixes are not reviewed again.

1. server.md's module table: the row of `hoard_server::embedded` still names `of_picture`
   and pictures only; name `of_file`, `quarter_turned`, `vorbis::description` and the part
   `vorbis`. The first lines of `embedded/container.rs` too (GIF, video).
2. `embedded/vorbis.rs`: a file that starts with an ID3v2 tag is read past it (its 10-byte
   header, the syncsafe size, 10 more with the footer flag), then its magic is looked at.
   Unit test.
3. `embedded/container.rs`, `jpeg`: the bound on extended XMP is to be the named packet's,
   not that of every GUID's parts together. Keep where each part is in the file and its
   length, and read the bytes once the GUID is known; the number of segments bounds the
   list. Test: stale parts of another GUID that together pass the bound.
4. The GIF's sub-blocks are walked with a seek and a read each: read them through a
   `BufReader` with `seek_relative`, so that a file of millions of sub-blocks costs reads
   by its size, not by their number.
5. `embedded/mod.rs`: a description a camera writes, in the standard XMP, is dropped before
   the extended packet fills what is lacking, so that a real one there is found. Test.
   (A date that does not parse: the same, if it falls out of the same change; else leave it.)
6. Missing tests: `vorbis.rs`'s bound of a comment block (make it a parameter of an inner
   function, not a file of 64 MiB); `quarter_turned` with several `ipma` boxes and with no
   `iprp`; a GIF's packet over the bound and its bound on sub-blocks.
7. server.md, "Probing": one sentence that a QuickTime file without an `ftyp` box, which
   gives no brand, is `video/mp4` (the orchestrator files an issue).
