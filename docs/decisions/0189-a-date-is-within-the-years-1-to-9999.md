# 0189: A date is within the years 1 to 9999

- Date: 2026-12-29
- Status: Accepted

## Context

A date is an integer of milliseconds, and the server took any. GLib's dates, and the four-digit year the apps read and the query language writes, end at the years 1 and 9999. The GNOME details showed a date outside them as an empty row that a picked day could not replace (#295). Such a value comes from a program using the API, or from a file's tag such as the year 0000.

## Decision

The server refuses a date outside 0001-01-02 to 9999-12-30, UTC, both days whole (owner, 2026-12-29). It is a day inside each end, so that the day exists in every time zone. The other way was for the GNOME app to say that the date is out of range and let a pick replace it.

A file's own date outside the range is no date. A migration empties the ones already stored.

## Consequences

- No client needs a case for a date it cannot show.
- The 1st of January of the year 1 and the 31st of December 9999 are refused.
- A program that stored such a date loses the value at the migration; the copy of the database made before migrating still holds it.
