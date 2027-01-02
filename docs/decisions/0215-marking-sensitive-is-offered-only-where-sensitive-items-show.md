# 0215: Marking sensitive is offered only where sensitive items show

- Date: 2027-01-01
- Status: Accepted

## Context

[Decision 0114](0114-anyone-who-may-triage-marks-items-sensitive.md) let anyone who may
triage mark items sensitive from an app, with a question first for someone who would not
see the items again. Built in the GNOME app, that was a second menu entry, a question
with two bodies, and an action with no Undo; its review found a tile left dimmed and
inert when the device's switch changed while such a mark was being sent. Meeting it, the
owner asked that people who cannot see sensitive items not be shown the option.

## Decision

The owner decided on 2027-01-01:

- An app offers marking sensitive, and unmarking, only to someone who may triage **and**
  to whom sensitive items are shown on the device in hand: granted by an admin, and
  turned on there. Nobody hides items from themselves, so nothing is asked first and
  every mark has its Undo.
- When sensitive items stop being shown on a device, by its switch or by an admin, a
  message still standing there whose button would mark items sensitive is taken down.
  So is one whose button would unmark them: the app can no longer name the items, so
  that Undo could not work.
- The library is unchanged: it accepts the request from anyone with `triage`
  ([server.md](../design/server.md#items)).

Over keeping 0114's question, which the owner had chosen on 2026-12-28.

## Consequences

- "Only what destroys asks first" holds again, but for more items than have an Undo.
- Someone who does not see sensitive items and comes across something that should be
  marked has to turn them on first, or ask someone who sees them.
- The core still handles a mark by a device that does not see such items, since the
  library allows it and the switch can change while a command is on its way.
- Android and Windows follow the same rule when they get marking (M4).
