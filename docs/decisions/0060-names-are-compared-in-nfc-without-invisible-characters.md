# 0060: Names are stored and compared in NFC, without invisible characters

- Date: 2026-12-11
- Status: Accepted

## Context

[Decision 0039](0039-tag-names-fold-upper-then-lower.md) folds a name by trimming it,
then uppercase, then lowercase. It left two things open (issue #69): a name typed with a
composed é and one typed with e and a combining accent were two names though they look
the same, and invisible characters such as a zero-width space or a right-to-left
override were kept, so "Cats" and "Cats" with a zero-width space were two names. Tag
suggestions also found word starts inside decomposed names (issue #103).

## Decision

Owner's choices, 2026-12-11, in slice `names-and-values`:

- A name (of a tag, alias, collection, field or choice) and a field's key are stored in
  Unicode NFC with the zero-width spaces (U+200B, U+2060, U+FEFF) and bidi controls
  (U+202A to U+202E, U+2066 to U+2069) removed silently, not refused. The joiners U+200C
  and U+200D stay, as emoji sequences and some scripts need them.
- The fold of decision 0039 works on that form: clean, trim, uppercase, lowercase.
- The library is `icu_normalizer` 2.4.0 (with `icu_properties` for combining marks),
  already in `Cargo.lock` through `url`, over unicode-normalization.
- Migration `0013-names-normalized` rewrites stored names and keys; a row whose new form
  the validators would refuse, or that would collide with another, keeps its old text
  rather than stopping the server.

## Consequences

- Look-alike spellings are one name, and a combining mark counts as part of the word it
  follows in suggestions.
- Accents still matter when matching: `pokemon` does not suggest `Pokémon` (issue #215).
- A library migrated with a collision keeps one row in its old form, reachable by ID and
  renameable, but not by a name typed in the new form.
