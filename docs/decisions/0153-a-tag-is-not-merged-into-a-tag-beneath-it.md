# 0153: A tag is not merged into a tag beneath it

- Date: 2026-12-28
- Status: Accepted

## Context

[Decision 0146](0146-a-merged-tags-names-become-other-names.md) left open what merging a tag into one of its own descendants does. The recommended option was to allow it, the inner tag taking the outer one's place.

## Decision

The owner chose to refuse it: the chooser of Merge Into… leaves out every tag beneath a tag being merged, and the library refuses the request. The inner tag is moved out first.

## Consequences

- A merge never moves the tag it goes into.
