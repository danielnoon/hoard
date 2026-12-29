# 0129: More files speak for themselves, within a bound

- Date: 2026-12-28
- Status: Accepted

## Context

[Decision 0092](0092-what-a-files-own-metadata-fills.md) said what a file's own metadata
fills. It left an Ogg's and a FLAC's description unread, since `ffprobe` mixes it with the
comments (issue #331), and XMP was read from still pictures only (#332). A text from a file
could be as long as its 4 MiB packet, and the API had no bound either (#334).

## Decision

The owner decided on 2026-12-28, planning the slice `probe-gaps`:

- **An Ogg's or FLAC's `DESCRIPTION`** fills the description, read from the file's own
  Vorbis comments. A `COMMENT` still does not.
- **XMP** is read from animations and from videos of the MP4 family too, and a new one's
  keywords tag it as a picture's do.
- **The bound**: a title, artist or album holds 1,000 characters; a description, a source
  or a custom text field 10,000. A file's longer text is cut; the API refuses a longer
  one. This over bounding files alone, and over 100,000 for the long texts.

## Consequences

- Files already in a library are not probed again, and a longer text already stored stays
  until it is edited.
- ffmpeg writes a file's comment as `DESCRIPTION` into these formats, so a sound it made
  may show a comment as its description.
- A client that does not check a length itself gets a refusal (issue #404).
