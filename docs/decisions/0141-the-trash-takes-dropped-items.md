# 0141: The Trash's sidebar row takes dropped items

- Date: 2026-12-28
- Status: Accepted

## Context

While items are dragged, only regular collections were to take the drop.

## Decision

The owner chose that the Trash's row takes it too, over the recommended collections
only: dropping items on the Trash moves them to the Trash, with the toast and Undo of
Move to Trash.

## Consequences

- It is offered to someone who may triage, who is who sees the row.
- All, the Inbox, Tags and a smart collection take no drop. Whether a tag does is
  `design-gnome-tags`'.
