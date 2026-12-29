# 0174: Subtitles and a cover belong to a page

- Date: 2026-12-28
- Status: Accepted

## Context

The data model gave attachments to the item. In an item of several pages
([0164](0164-an-items-pages-are-a-grid-of-their-own.md)) that offers one video's
subtitles on every video and one cover for every sound.

## Decision

The owner chose the recommended option on 2026-12-28: subtitles and a cover belong to
the page shown when they are attached, and an attachment of those kinds names its
page. Lyrics, notes and other files stay the item's. A page's attachments move with it
when it is split out or moved to the Trash.

Over attachments that are always the item's, which needs no change to the data model
and is wrong for an item of several videos.

## Consequences

- The data model changes: an attachment may name a page.
- A page copied by a combine has its subtitles and cover copied with it, which amends
  [0165](0165-combining-keeps-the-first-item-and-moves-the-others-to-the-trash.md)'s
  "attachments stay with their items" for those two kinds; the item's own attachments
  still stay.
- The probe saves an embedded cover for every page that is a sound.
- The details list the shown page's attachments with the item's.
