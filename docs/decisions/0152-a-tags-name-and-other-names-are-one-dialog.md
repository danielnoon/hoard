# 0152: A tag's name and its other names are edited in one dialog

- Date: 2026-12-28
- Status: Accepted

## Context

A tag has a name and any number of other names (aliases), and the library changes them in one request.

## Decision

The owner chose the recommended option: one dialog, Edit Tag, with the name, the other names each with a remove button, and a row to add one, saved together. The menu's Rename… and Other Names… both open it. Two small dialogs was the alternative.

## Consequences

- Nothing is saved until Save, so a name can be swapped with one of its other names in one go.
