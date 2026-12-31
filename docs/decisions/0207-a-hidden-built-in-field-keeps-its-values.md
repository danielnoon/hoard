# 0207: A hidden built-in field keeps its values

- Date: 2026-12-30
- Status: Accepted

## Context

Not every library uses every built-in field (issue #49, raised 2026-12-09 and left to M3). Three meanings of switching one off were put to the owner: out of sight with its values kept; that and no longer filled from files; or off altogether, with queries that name it refused.

## Decision

The owner chose out of sight, values kept. Rating, artist, album, source and the content date can each be hidden for the whole library. A hidden field has no row in the details, is not offered as an order and is not suggested in search, on every device. The library goes on filling it from files, and a query, a saved search or a saved order that names it works as before. Title, description and the fields the library or the file supplies are never hidden.

## Consequences

- Hiding loses nothing and breaks no saved search; showing a field again finds it current.
- The library only keeps the list. Leaving the field out is each client's, done once in the core.
- A hidden field still costs what it cost: it is probed, stored and indexed.
