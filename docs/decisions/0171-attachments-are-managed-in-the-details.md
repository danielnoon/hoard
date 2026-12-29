# 0171: Attachments are managed in the details

- Date: 2026-12-28
- Status: Accepted

## Context

An item can carry files beside its pages: subtitles, a cover, lyrics, notes, anything
([data-model.md](../design/data-model.md#items-and-their-files)). Until now only the
probe made one, a sound's cover, and no screen listed them or took one.

## Decision

The owner chose the recommended option on 2026-12-28: the details gain a section,
Attachments, with a row for each file (its kind, name and size), Add Attachment…, and
on each row Open in Another App, Save a Copy, Rename, a change of kind and Remove. A
file dropped on the details is attached.

Over a dialog of its own opened from the item menu, which keeps the details short and
adds a place to learn.

## Consequences

- The details grow by a section on every item for someone who may edit items; for
  anyone else it shows only when there is something in it.
- Attaching needs the right to edit items, not to reshape: it changes no page.
- A drop on the details attaches and a drop on the media adds items, so the two halves
  of the viewer take a drop differently.
