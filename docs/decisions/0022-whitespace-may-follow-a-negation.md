# 0022: Whitespace may follow a negation

- Date: 2026-12-08
- Status: Accepted

## Context

The query language writes NOT as a leading `-` (`cat -dog`). A `-` inside a word belongs
to it (`sci-fi`, `2026-01`). The `query-parser` slice had to say what a `-` standing
alone means, as in `- dog` or `cat - dog`.

The session proposed that the `-` must touch its operand, so that `- dog` would be a
syntax error: a dash typed as a separator (`cat - dog`) would then be pointed out
instead of quietly meaning NOT dog.

## Decision

A `-` standing alone is negation, and whitespace may follow it: `- dog` and `-dog` are
the same query. The owner chose this over the session's proposal. The canonical text
always writes the `-` touching its operand.

## Consequences

- `cat - dog` finds items tagged `cat` and not `dog`, with no error to say so. A chip
  view of the query shows the negation, which is where a user who meant a dash would see
  it.
- A half-typed `cat -` followed by a space is still one negation waiting for its
  operand, and the cursor query offers what may follow a `-`.
- A tag whose name is `-` or starts with `-` is written in quotes.
