# 0135: Keys and menu entries reorder items and collections without a drag

- Date: 2026-12-28
- Status: Accepted

## Context

Everything a drag can do has another way. For a manual order that way could be keys
with menu entries, menu entries alone, or a dialog that asks for a position.

## Decision

The owner chose the recommended option: Ctrl+Shift+Left and Right move the focused
item, or the selection, one place, and Ctrl+Shift+Home and End to the start and the
end; the menu has Move to Start and Move to End. A folder tile takes the same keys, and
a sidebar row takes them with Up and Down.

## Consequences

- The keys work only where the order is the collection's own; under any other sort
  they do nothing, as a drop between tiles does nothing there.
