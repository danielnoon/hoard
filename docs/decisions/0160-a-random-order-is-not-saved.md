# 0160: A random order is not saved with a search

- Date: 2026-12-28
- Status: Accepted

## Context

A search shown in Random order can be saved as a smart collection, whose saved sort the library keeps. The library takes a saved `random:<seed>` and would show the same shuffle every time. The recommended option was a saved random that shuffles anew at each visit.

## Decision

The owner chose that Random is not saved: the collection is saved newest first, and Random is chosen in View Options whenever wanted. A frozen shuffle was the other alternative. The same holds when a saved search is changed.

## Consequences

- Nothing new is asked of the library or of the sort's form.
- A regular collection made of a search's results does take the random order shown: its order is its own.
