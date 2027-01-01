# 0214: Back is kept by the app, not the core

- Date: 2027-01-01
- Status: Accepted

## Context

The design of tags had the core make the tag manager a stop in "the shell's history", with
a `ShellModel::show_tag_manager()` that Back and Forward pass through. The core has no
history: the GNOME app keeps the places and searches visited, with the scroll and the grid
of each. Planning `vm-tag-lists` found it.

## Decision

The owner chose that the history stays the app's. An app adds the tag manager to its own
history, and keeps the top level of Tags as the place last shown. The core has nothing for
either.

## Consequences

- `gnome-tag-manager` adds to the history the app has a stop that is no place.
- Each app writes its own history, and what Back does is kept alike by
  [interaction.md](../design/interaction.md), not by shared code.
