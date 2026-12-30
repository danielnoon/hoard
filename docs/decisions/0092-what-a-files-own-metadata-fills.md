# 0092: What a file's own metadata fills

- Date: 2026-12-23
- Status: Accepted; what it says of an Ogg's or FLAC's description is superseded by 0161

## Context

The probe read a title, an artist and a date from a sound's or video's tags, and only a
date from a photo's EXIF; the data model said a description, a source and a rating were
never filled from a file. Issue #106 listed what was left unread: XMP, a photo's title
and description, a sound's album and its cover art. A probe runs once, on a new item
([decision 0071](0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)), so what it
does not read then is not read later.

## Decision

The owner decided on 2026-12-23, planning the slice `probe-metadata`:

- **A photo** gives its title, description and artist (from XMP, IPTC and EXIF), its
  rating (from XMP), and a date from XMP or IPTC when EXIF has none. **A sound or video**
  gives its description tag too. Always only where the item's field is empty. The artist
  is taken although a camera set up with its owner's name writes that name into every
  photo.
- **A sound's embedded cover** is saved as the item's `cover` attachment, over leaving it
  in the thumbnail alone: the viewer's sound page shows a cover attachment. No field
  holds a picture.
- **A sound's album** gets a built-in field of its own (slice `album-field`), over
  dropping it. `text:` looks in it, as it does in the artist. A custom text field that already has the
  key `album` is merged into it by the migration; one of another type gets the key
  `album_custom`.
- **An Ogg's or FLAC's description** stays unread for now: `ffprobe` gives it mixed with
  the comments, which are often noise (issue #331).
- **A picture's keywords** (XMP `dc:subject`, IPTC Keywords) tag the item with the tags
  the library already has, by name or alias; a keyword that is no tag is ignored, over
  making a tag of each, which a batch of stock photos would flood the tag tree with
  (slice `file-tags`). A hierarchical keyword counts by its last name. A sound's genre
  gives no tag.

## Consequences

- An embedded cover takes space a second time, once inside the sound and once as a blob;
  sounds with the same cover share that blob.
- A keyword ignored when a file is added does not come back when its tag is made later.
- The GNOME app shows a placeholder on a sound's page until it reads the attachment.
