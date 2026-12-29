# 0168: A page added to an item joins it once it is ready

- Date: 2026-12-28
- Status: Accepted

## Context

A new item appears only once its file is read, converted and thumbnailed, so that
nothing about it changes by itself afterwards ([decision
0057](0057-an-item-appears-once-its-thumbnails-are-made.md)). What an item that is
already ready shows while a page added to it is still converted, and what a refusal
of that file does, was open
([data-model.md](../design/data-model.md#state)).

## Decision

The owner chose the recommended option on 2026-12-28: the item stays as it is. A
new page is pending and joins the item, at its end, only once its file is read,
converted and thumbnailed; until then only the upload list shows it. A refused file
never joins, and the files added with it that are fine still do.

Over a placeholder page that joins at once and fills in later, and over the files
added together joining together or not at all.

## Consequences

- The viewer and the grid of pages never show a page that is not ready.
- The library holds pending pages that are not yet the item's, and announces a
  refused one by itself.
- The same question for a version added to a page is `design-gnome-files`'.
