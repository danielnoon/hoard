# 0217: The details of a selection name the tags only some items carry

- Date: 2027-01-02
- Status: Accepted

## Context

[Decision 0121](0121-the-details-of-a-selection-show-only-what-every-item-has-in-common.md)
showed only the tags every selected item carries, so that a large selection's list could
not grow without bound. A tag only some carry was removed by its name, in an entry of its
own. The owner tried it on 2027-01-02: "It is difficult to know what tags can be removed
at a glance".

## Decision

The owner chose the recommended of three concepts, seen as a clickable mockup: the tags
on every item are chips, and under them the tags on only some are rows, each with how
many items carry it ("4 of 6"), a button that gives it to the rest and one that takes it
off those that have it. One entry, for adding, is below.

Over two groups of chips, with their buttons in the chips, which are small to hit and in
the pane's width mostly come one to a line; and over one checklist, where taking off a
tag that some carry takes two presses, the first of which gives it to all.

What 0121 says of fields stands: one the items differ in says "Mixed" and no value.

## Consequences

- The list stays bounded: the pane shows the tags most of the items carry first and the
  rest on request, and the library names no more than a limit, which the slice that
  builds it sets.
- The library counts every tag of the selection, where it now checks only the tags of
  one item. What that costs over 100,000 items is not known and is that slice's to
  measure.
- Until that slice is built, the GNOME app shows what 0121 describes.
