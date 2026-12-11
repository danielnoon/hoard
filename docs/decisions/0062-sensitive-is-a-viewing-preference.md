# 0062: Sensitive is a viewing preference, not a security boundary

- Date: 2026-12-11
- Status: Accepted

## Context

The reviews of `collections` and `custom-fields` found small channels by which a caller
who does not see sensitive items could learn that some hidden item exists: the gaps in
a regular collection's position numbers, a move to the end that writes only when a
hidden item sits after the last visible one, and `PATCH /api/fields/{id}` answering
`in_use` for values on hidden items (issues #78 and #83). Closing each would cost code
and, for `in_use`, could let a type change orphan hidden values.

## Decision

Owner's choice, 2026-12-11, in slice `server-organising`: sensitive keeps out of sight
what someone may not want to see, such as NSFW items; it is not a security mechanism.
The filter never shows a hidden item, its count or its fields, but a channel that only
says some hidden item exists is accepted. The three above are recorded in
[auth.md](../design/auth.md#sensitive-items).

## Consequences

- Hardening findings of that kind are recorded, not built.
- Ordering that hidden items may nudge without showing them is acceptable: tag
  suggestions break ties by unfiltered own-pair counts (slice `search-cost`).
- A future need to hide items from someone who must not know of them is a new design,
  not a tightening of this filter.
