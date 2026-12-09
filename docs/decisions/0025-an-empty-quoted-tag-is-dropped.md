# 0025: An empty quoted tag is dropped, not refused

- Date: 2026-12-08
- Status: Accepted

## Context

`""` is a quoted tag with an empty name. It turns up when a user clears the text of a
quoted chip, or types a quote and its pair before the name. The `query-parser` slice
had to say whether it is a syntax error. The session proposed that the parser accept it
and that validation reject it, which would refuse to run the query.

## Decision

`""` is not a syntax error, and the tree keeps it so that chips and the cursor see it.
Running the query drops it as if it were absent: an `or` with one side absent is the
other side, the negation of an absent term is absent, and a query of absent terms
matches everything. Validation may point it out but never refuses the query for it. The
owner chose this over the session's proposal, on the ground that an empty tag should
not stop a search.

Whether an empty quoted value (`title:""`) means "has no title" was left to
`search-execution`.

## Consequences

- `search-execution` implements the dropping, and the core's validation shows at most a
  warning.
- A query that is only `""` matches everything, as the empty query does.
