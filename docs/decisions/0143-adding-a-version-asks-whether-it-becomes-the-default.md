# 0143: Adding a version asks whether it becomes the default

- Date: 2026-12-28
- Status: Accepted

## Context

A version added by hand is sometimes a replacement (a better scan) and sometimes an
extra (another format). [0134](0134-a-page-joins-its-item-once-it-is-ready.md) settled
that a page added later shows only once it is ready.

## Decision

The owner chose on 2026-12-28 that Add Version asks: its dialog has a switch, Use as
the Default, off to start. Either way the version joins only once the library has read
it, converted it if need be and made its thumbnail, and a refused file never joins.

The recommendation was that a new version always joins as an alternate; the other
option was that it always becomes the default.

## Consequences

- Adding a version is a dialog, not a bare file chooser.
- The choice travels with the upload and is applied when the version joins, which may
  be long after.
- A file outside the set joins as its conversion alone: a page keeps one original.
- A file of another kind than the page is refused.
