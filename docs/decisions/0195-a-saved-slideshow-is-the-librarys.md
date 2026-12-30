# 0195: A saved slideshow is the library's

- Date: 2026-12-29
- Status: Accepted

## Context

A slideshow is a thing of its own ([0186](0186-a-slideshow-is-a-thing-of-its-own.md)), and saving one needs an owner for it. It could be the library's, as tags and collections are, each person's own, or the person's with a switch that shares it. A slideshow belongs to no item, so no capability that exists covers changing one.

## Decision

The owner chose the library's: every user sees and plays every saved slideshow. Saving, changing, renaming and deleting one take a new capability, `manage_slideshows`, which editors and admins hold. Viewers play what is saved and save none.

## Consequences

- The list is one list for everybody, and a change reaches every device by a notice.
- A viewer has no place to keep a show of their own. A slideshow of one person's is not designed.
- The capability is its own, apart from the collections' (`create_tags_and_collections`, `arrange_collections`). Saving a selection needs those as well.
