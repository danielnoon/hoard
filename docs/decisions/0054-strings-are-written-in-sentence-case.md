# 0054: Strings are written in sentence case; title case is derived

- Date: 2026-12-10
- Status: Accepted

## Context

The strings catalog held one form of each text, and the GNOME app's labels were written
in it with GNOME's capitals ("Try Again", "About Hoard"). The Android design writes
every label in sentence case, as Material asks
([decision 0043](0043-android-design-settles-three-points.md)), so a text both apps show
needs two forms. `android-foundation`, the first slice to write Android's form of a
text, had to choose how ([strings.md](../design/strings.md)).

The orchestrator offered three shapes: `gnome` and `android` fields in place of `text`;
`text` in GNOME's form with an Android override; or Android's form derived from GNOME's
by rule. The owner asked instead which form would satisfy the most platforms' guidance,
since clients for other platforms may follow, and to make that the catalog's text, with
the others transformed or overridden from it.

Read on 2026-12-10: sentence case is the guidance of Material (Android), Microsoft's
Fluent and most web design systems. Title case for labels is GNOME's (the HIG's "header
capitalization"), Apple's and KDE's. Sentence case can be raised to title case by a
rule; title case cannot be lowered reliably, since a rule cannot tell a name from a
capitalised word.

## Decision

- A text is written in sentence case.
- A key marked `label = true` (a heading, a button, a menu item, a tooltip) is raised to
  title case for GNOME by a rule close to the HIG's: every word is capitalised except
  short function words, unless first or last. `dialog = true` adds GNOME's ellipsis.
- A `gnome` or `android` field overrides that platform's form where the rule is wrong
  (a short word that is part of a verb, as in "Turn On Sharing", or a name).
- The rule lives in the generator, so a platform added later that uses title case takes
  the same marks.

## Consequences

- The existing keys were rewritten in sentence case and marked; GNOME's generated
  module came out unchanged.
- A label is written once for both apps; only an exception is written twice.
- The HIG capitalises verbs and nouns of three letters or fewer and leaves other short
  words alone. The rule cannot tell a part of speech, so it lowers a fixed list of
  short function words and capitalises everything else; a short word it gets wrong
  takes an override.
