# 0123: Title and Description are not edited over a selection

- Date: 2026-12-28
- Status: Accepted

## Context

One item's details edit its title, its description, its tags and its fields
([decision 0066](0066-gnome-details-are-edited-in-m2.md)). The details of a selection
could take the same form.

## Decision

The owner chose the recommended option on 2026-12-28: tags and fields are edited
over a selection (Rating, Artist, Album, Source, Created and every custom field), and
the title and the description are not.

Over adding Description, for giving a batch one note; and over the whole of one
item's form.

## Consequences

- One title for many items is almost always a slip, and cannot be made here.
- `PATCH /api/items` refuses `title` and `description` as a field's key.
- The pane has no such rows, with one item selected too: one item's title is edited
  in its own details.
