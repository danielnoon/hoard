# 0042: One sort form, beside the query, replaces the grids' order names

- Date: 2026-12-09
- Status: Accepted

## Context

`items-api` named a grid's orders (`added_newest`, `added_oldest`, `trashed_newest`,
`trashed_oldest`, `collection`) and left other orders to `search-execution`, while the
design asked that any field sort a grid. Planning `search-execution`, the owner asked
whether `asc` and `desc` would be magic words, since `added:desc` reads like the filter
`added:<2022`. A sort never travels inside the query text, so the parser never sees it;
a two-part form (`by` and `direction`) and a minus prefix (`-title`) were offered as
spellings that look less like a filter. And `search-execution` had grown past one
implementer's context, so sorting was split from it.

## Decision

- A sort is its own value beside the query, in the API, links and a smart collection,
  written `<key>:asc` or `<key>:desc` for any field, built-in or custom, `random:<seed>`,
  `collection` for a regular collection's own order, and `trashed:asc|desc` in the Trash
  (owner's choice, 2026-12-09, keeping this form over the two others offered).
- The form replaces the order names everywhere: `hoard_api::Order` is gone, and every
  grid takes and answers `sort`.
- Every place offers every field and random; items with no value sort last both ways;
  text sorts ignoring case with digit runs compared as numbers; a single choice sorts in
  its choices' order (owner's choices, 2026-12-09).
- Sorting was built as `sorting`, a fifth slice of the `organising` track, over the
  four-slice norm once (owner's choice, 2026-12-09).

## Consequences

- A sort written in a link or a saved collection looks like a filter to a person; the
  apps' order menus, not typed text, are how most people choose one.
- `random` and `trashed` are the sort's own words, so a custom field with either key
  cannot be sorted by (issue #91).
- A sort other than a place's default takes a temporary B-tree; its cost at full
  library size is unmeasured (issue #85).
