# 0204: An admin sees a sign of failed jobs outside Library Settings

- Date: 2026-12-30
- Status: Accepted

## Context

A job that fails for good stays as a row nobody sees (issue #41). `design-gnome-library-settings` designs a Problems list in Library Settings, where an admin tries a job again or dismisses it. The recommendation was a quiet list: nothing in the main window.

## Decision

The owner chose the list with a sign outside it: while the library holds a problem, an admin sees a dot on the main menu's button and a count on its Library Settings item. The library forgets a problem 30 days after it failed.

## Consequences

- A failure is noticed without being looked for. The sign is the library's, not a person's: it goes for every admin when the last problem is dismissed, tried again or forgotten.
- The shell holds a count of problems for an admin, and the library announces its changes.
- A failure nobody can act on (a refused file whose item is gone) raises the sign too, until dismissed or forgotten.
