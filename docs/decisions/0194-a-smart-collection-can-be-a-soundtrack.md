# 0194: A smart collection can be a soundtrack

- Date: 2026-12-29
- Status: Accepted

## Context

A slideshow's soundtrack is a collection of sounds. The recommendation was to take regular collections only: the chooser of collections lists those alone, and a regular collection's manual order is a playlist's order. A smart collection is a saved search with a saved sort.

## Decision

The owner chose smart collections too. A soundtrack is one collection, regular or smart; it plays the sounds in it in the order that collection's grid starts with, a regular one's own order and a smart one's saved sort.

## Consequences

- A saved search such as the calm sounds of the library is a soundtrack that keeps itself as sounds are added and tagged.
- The chooser of collections lists smart collections when it chooses a soundtrack, and nowhere else.
- A smart collection has no manual order: its playlist is ordered by its saved sort, which may be random.
- A smart collection whose query has mistakes plays nothing until it is mended.
