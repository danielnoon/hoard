# 0146: A merged tag's names become other names of the tag it went into

- Date: 2026-12-28
- Status: Accepted

## Context

Merging two tags was deferred from the `tags` slice (owner, 2026-12-09, issue #67), with what happens to the merged tag's name, aliases and children left open in data-model.md.

## Decision

The owner chose the recommended option: merging is built. Every item that carried the merged tag carries the tag it went into; the merged tag's name and aliases become aliases of that tag; its child tags move under that tag; the merged tag is gone. It is an admin's (`manage_tags`), asks first and has no Undo. The alternatives were dropping the old names, and no merge in v1.

## Consequences

- A typed name and a saved search that named the merged tag still find its items.
- A merge is one write for the library, over every item the tag was on.
- A tag cannot be merged into itself or into a tag beneath it without that tag first moving: the design says which.
