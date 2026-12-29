# 0149: A tag is moved by a drag and by Move To…

- Date: 2026-12-28
- Status: Accepted

## Context

A tag has one parent and is moved with everything beneath it.

## Decision

The owner chose the recommended option: a tag's row in the manager, or its folder tile, is dragged onto another tag, or onto "Tags" for the top level, and Move To… in its menu opens a chooser of tags that does the same without a drag. Move To… alone was the alternative.

## Consequences

- The build confirms a drag inside a tree list with the real widgets first.
- Tags are ordered by name, so nothing is dropped between two of them.
