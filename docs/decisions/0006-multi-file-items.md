# 0006: An item is pages, versions and attachments

- Date: 2026-12-06
- Status: Accepted

## Context

The recommendation was one file per item in v1, leaving room for more later. The owner
chose multi-file items from the start, with all three roles: attachments (subtitles,
cover art), alternate versions (an edit, a higher resolution), and ordered pages (an
image set viewed as one unit).

Three independent roles on a flat list of files would need rules for every combination.

## Decision

One structure covers all three:

- An item's content is an ordered list of pages.
- Each page has one or more versions, one of them the default.
- Attachments hang off the item.

Pages are not items: they carry no tags or fields and are not found individually. Things
that need separate tags stay separate items in an ordered collection.

The owner confirmed the three roles and that pages are not items. The page-and-version
structure is the design's way of expressing them and should be confirmed when the data
model slice is planned.

## Consequences

- An ordinary item is one page with one version; the common case stays simple.
- Rotate and crop need no new concept: they add a version.
- Viewers, upload, duplicate detection and export must all understand the structure
  from the first release.
- Combining items and splitting them apart are real features, not edge cases.
- An item's identity cannot be its content hash.
