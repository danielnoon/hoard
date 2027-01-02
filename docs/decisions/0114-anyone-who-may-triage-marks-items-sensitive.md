# 0114: Anyone who may triage marks items sensitive, and is asked first when they will not see them again

- Date: 2026-12-28
- Status: Superseded by 0215

## Context

Marking an item sensitive needs `triage` ([auth.md](../design/auth.md)), and the library
lets a caller who does not see sensitive items mark one: they no longer see it
afterwards ([server.md](../design/server.md#items)). Such a caller cannot name the item
again, so an Undo of theirs cannot work. No app could mark an item before M3.

## Decision

The owner chose the recommended option on 2026-12-28.

- Anyone who may triage can mark items sensitive.
- Someone who sees sensitive items on this device gets a toast with Undo, and the tiles
  stay where they are.
- Someone who does not is asked first, and told that the items will no longer be seen
  on this device. There is no Undo.
- Unmarking is offered only to those who see sensitive items.

Over offering both only on a device that shows sensitive items; and over the library
accepting an undo of one's own recent mark from someone who does not see the item.

## Consequences

- "Only what destroys asks first"
  ([interaction.md](../design/interaction.md#acting-on-an-items-state)) gains one
  exception: an action the person cannot take back themselves.
- Someone who hides sensitive items on this device can still put what they come across
  out of sight, which is what the marker is for
  ([decision 0062](0062-sensitive-is-a-viewing-preference.md)).
- What such a person marked by mistake comes back only through a device that shows
  sensitive items, or someone who sees them.
