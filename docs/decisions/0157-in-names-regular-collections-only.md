# 0157: in: names regular collections only

- Date: 2026-12-28
- Status: Accepted

## Context

Issue #84: a search inside a smart collection runs its saved query and the typed one together ([decision 0052](0052-a-smart-collections-search-combines-its-query.md)), and `in:` naming a smart collection is the mistake `smart_collection`. Letting `in:` name one would let smart collections build on each other, with loops to refuse.

## Decision

The owner chose the recommended option: it stays as built. `in:` names regular collections only, and naming a smart one stays a mistake that says why. Issue #84 closes as decided.

## Consequences

- A smart collection's query never depends on another's, so nothing can loop.
