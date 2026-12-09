# 0040: Deleting a collection deletes every collection beneath it

- Date: 2026-12-09
- Status: Accepted

## Context

Planning `collections`, deleting a collection that holds others needed a rule. Three
were offered: move the children up to the deleted collection's parent (recommended, and
what deleting a tag does), delete the whole subtree, or refuse while it has children.

## Decision

Deleting a collection deletes it and every collection beneath it, as deleting a folder
does (owner's choice, 2026-12-09, over the recommendation). Their items stay in the
library and in any other collection they are filed in; only the filing and the
collections' own order are lost. Deleting a tag still moves its children up: tags are
how items are found, collections how they are arranged.

## Consequences

- One request can remove a deep arrangement of collections; the clients' delete is the
  place for a confirmation or an undo (M3's design slice).
- Collections and tags behave differently on delete, which the M3 screens should make
  plain.
- The server deletes the subtree explicitly, deepest first, since SQLite's cascade
  stops at its trigger depth (1000 levels).
