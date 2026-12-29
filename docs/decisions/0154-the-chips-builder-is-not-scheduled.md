# 0154: The chips builder is not scheduled

- Date: 2026-12-28
- Status: Accepted

## Context

A chips builder, a second view of a query made of chips, was part of v1 in every app: GNOME's in M3, Android's and Windows' in M4 (interaction.md, "Every area of v1"; search-and-viewing.md, "Text and chips"). M3's design slice for it put the question of what it is to the owner.

## Decision

A pivot (owner, 2026-12-28): the chips builder is postponed for every app and not scheduled, "a bonus feature if we get to it", because the text with suggestions works well. Search stays text. M3 improves the text with suggested values (issue #101), saving a search as a collection, and searching the Trash. Issue #400 keeps the idea.

## Consequences

- No design or build slice holds a builder; the roadmap's `design-gnome-search-building` designs the rest.
- The query language keeps what a builder would stand on: canonical text, and a tree built in code that reads back the same.
- Nothing built depended on it: no code, no other track in flight, no open pull request names it.
