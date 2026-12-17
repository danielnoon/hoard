# 0075: A plural in the strings catalog may be a label

- Date: 2026-12-16
- Status: Accepted

## Context

The GNOME app's adding screens have headings that hold a count: "Drop to Add 12 Files"
over the window during a drag, and the upload list's "Adding 12 Files", "12 Files
Added", "12 Items Added" and "2 Files Couldn't Be Added"
([gnome-screens.md](../design/gnome-screens.md#adding)). A count needs a plural, and the
catalog let only a text of one form carry `label = true`, which raises it to title case
for GNOME ([decision 0055](0055-strings-are-written-in-sentence-case.md)). The first
slice to need one, `gnome-add`, wrote the two forms in title case by hand, which broke
the catalog's sentence-case rule and gave Android title case. Its review found it on
2026-12-16.

The orchestrator offered three ways: let a plural carry `label`; split each heading into
a title without the count and a sentence-case line with it, changing the design's copy;
or show the plurals in sentence case on GNOME, against the HIG. The owner chose the
first.

## Decision

A plural may carry `label = true`. Both its forms are written in sentence case, and
GNOME raises each to title case by the same rule as a text. `dialog`, `gnome` and
`android` still go only with a text.

## Consequences

- Every heading with a count is written once for both apps, as other labels are.
- A plural whose title case the rule gets wrong has no override yet. The first one that
  needs it extends the overrides to plurals.
