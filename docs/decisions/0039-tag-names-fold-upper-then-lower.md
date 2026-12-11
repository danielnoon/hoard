# 0039: Tag names are compared by Unicode case, folded upper then lower

- Date: 2026-12-09
- Status: Superseded by 0060

## Context

Tag names and aliases share one namespace "compared without regard to case". Planning
`tags`, the owner chose Unicode lowercase (Rust's `to_lowercase`) over SQLite's
ASCII-only `NOCASE`, which user names use, so that "Élan" and "élan" are one name. The
review of the slice found that `to_lowercase` alone is not caseless: it applies Unicode's
final-sigma rule, so "ΟΔΟΣ" lowers to "οδος" while "οδοσ" stays "οδοσ", and both could be
made as two tags although their capitals are the same.

## Decision

A name is folded by trimming it, then `to_uppercase()`, then `to_lowercase()`
(`tags::fold`), and the folded text is the unique key of the namespace. Every
comparison of a tag name, including a query's tag terms in `search-execution`, folds
the same way.

## Consequences

- "ΟΔΟΣ", "οδος" and "οδοσ" are one name; so are "Straße" and "STRASSE", as Unicode
  case folding also has it.
- It is not full Unicode case folding or normalization: composed and decomposed accents
  are still two names, and invisible format characters are kept (issue #69).
- Changing the fold later means recomputing the stored keys in a migration, and may
  find names that then collide.
