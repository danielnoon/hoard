# 0198: A saved slideshow has a page, and a double-click plays it

- Date: 2026-12-29
- Status: Accepted

## Context

Choosing a slideshow in the sidebar could open a page of that slideshow, with what it plays and its settings, or play it at once and leave changing it to a dialog. The owner was not sure a page earned its place and asked to see it drawn; both were drawn as option mockups.

## Decision

The owner chose the page, and added that a double-click plays. Choosing a slideshow shows its page in the content pane: its source, the first items it plays, its order, its settings and its soundtrack, with Play. A double-click on the row plays it without stopping at the page, and so does F5 on the row.

## Consequences

- The sidebar's rows keep one meaning: choosing one shows it. A slideshow is the only row a double-click does more to.
- The settings of a saved slideshow are changed on its page, with no dialog, and each change saves itself.
- The page is a place: it is remembered at the next launch and in the window's history.
