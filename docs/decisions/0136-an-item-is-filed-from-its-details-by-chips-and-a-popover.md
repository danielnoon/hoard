# 0136: An item is filed from its details by chips and the plus popover

- Date: 2026-12-28
- Status: Accepted

## Context

The details' editing form lists an item's collections and M2 left filing from it to
M3. Add With Options already has a way to pick collections: a plus, chips, and a
popover that searches the tree.

## Decision

The owner chose the recommended option, that same widget, over an entry like the tag
entry and over a button to the chooser dialog. A tick files the item at once and an
untick or a chip's × takes it out. There is no Undo, as for a tag in one item's
details.

## Consequences

- Picking a collection has two widgets: this popover where several are ticked for one
  item or one add, and the chooser where one target is picked
  ([decision 0129](0129-a-selection-is-filed-from-the-action-bar-through-a-chooser.md)).
