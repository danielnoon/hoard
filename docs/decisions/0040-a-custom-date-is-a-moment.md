# 0040: A custom date field holds a moment, and built-in fields have their keys now

- Date: 2026-12-09
- Status: Accepted

## Context

Planning `custom-fields`, two points needed settling. A custom date field could hold a
calendar day (`YYYY-MM-DD`, no time zone), which was recommended for dates such as
"acquired on", or a moment in milliseconds like every other time in the API. And field
edits name fields by key, the built-in fields' included, so the built-in fields needed
keys before `search-execution`, which the design had left to name them.

## Decision

- A custom date field holds a moment: an integer of milliseconds since the Unix epoch,
  UTC, as the content date and every `*_at` time do; clients show it in local time
  (owner's choice, 2026-12-09, over the recommendation of a calendar day).
- The built-in fields' keys are named here and the query language uses them unchanged:
  `title`, `description`, `artist`, `source`, `rating`, `date`, `added`, `added_by`,
  `changed`, `changed_by`, `kind`, `type` (the media type), `size`, `width`, `height`,
  `duration`, `pages`. `type` is the media type, so the kind is `kind`, not `type` as the
  query language first proposed.

## Consequences

- One representation of time everywhere: no date type with no zone, and sorting and
  comparing dates of every field is the same.
- A date entered as a day is stored as a moment, so which day it reads as depends on
  the zone it is shown in; a query's date reads in the app's zone (`search-execution`).
- A custom field can never take one of these keys, or `is`, `in` or `text`.
