# 0148: Several tags are selected in the tag manager's tree

- Date: 2026-12-28
- Status: Accepted

## Context

Collections can be selected as folder tiles ([decision 0138](0138-folder-tiles-of-collections-can-be-selected.md)). The recommended option for tags was one at a time.

## Decision

The owner chose several, in the manager's tree: its rows are selected with Ctrl and Shift, and the menu's Move To…, Merge Into… and Delete… act on them all. A tag's folder tile is still never selected. The alternatives were one at a time, and selecting tag tiles as collections are.

## Consequences

- The library takes several tags in one move, one merge and one deletion.
- Selecting in the tree is the list's own (no selecting mode, no action bar).
- [Decision 0138](0138-folder-tiles-of-collections-can-be-selected.md) stands for tiles: tags' are not selected.
