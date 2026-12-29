# 0142: The chooser of collections can make a new one

- Date: 2026-12-28
- Status: Accepted

## Context

Add to Collection… and Move To… open a chooser over the regular collections
([decision 0129](0129-a-selection-is-filed-from-the-action-bar-through-a-chooser.md)).

## Decision

The owner chose the recommended option: the chooser has New Collection…, which makes
one at the top level or inside the collection picked, and picks it. It is absent for a
role that cannot make collections.

## Consequences

- Filing into a collection that does not exist yet is one flow.
