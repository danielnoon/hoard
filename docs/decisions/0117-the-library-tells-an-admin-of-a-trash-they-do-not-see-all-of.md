# 0117: The library tells an admin when the Trash holds items they do not see

- Date: 2026-12-28
- Status: Accepted

## Context

Issue #316, found by the review of `design-gnome-trash-inbox` on 2026-12-23: the Empty
Trash… button is absent while the Trash is empty, and the Trash an admin sees can be
empty while the library's still holds sensitive items their device does not show.
Emptying deletes those too ([server.md](../design/server.md#jobs)). Such an admin could
not empty it. Once GNOME can mark items sensitive
([decision 0114](0114-anyone-who-may-triage-marks-items-sensitive.md)) this is met in
ordinary use.

## Decision

The owner chose the recommended option on 2026-12-28, over a button that stays for an
admin whatever the grid holds: the library tells a caller who may empty the Trash
whether it holds anything they do not see. The Trash's row then says so, and keeps
Empty Trash….

## Consequences

- An admin learns that hidden items exist in the Trash, and not which or how many: a
  channel of the kind [decision 0062](0062-sensitive-is-a-viewing-preference.md)
  accepts, and one only an admin has.
- The question before emptying already gives no count for the same reason; it can now
  say that hidden items go too.
- Someone who may triage and not empty is told nothing: their Trash is what they see.
