# 0129: A selection is filed into a collection from the action bar, through a chooser

- Date: 2026-12-28
- Status: Accepted

## Context

The selection's design left filing its place among a selection's actions
([decision 0125](0125-edits-over-a-selection-are-designed-in-a-slice-of-their-own.md)).
Two homes were possible without a drag: a Collections section in
[the details of a selection](0120-a-selection-is-edited-in-a-details-pane-beside-the-grid.md),
built like its Tags, or a button of the action bar.

## Decision

The owner chose the button, over the recommended section in the details and over
both: "Add to Collection…" in the action bar opens a chooser over the tree of regular
collections, with search and a way to make a new one.

## Consequences

- The details of a selection keep no Collections section, and the library's summary of
  a selection answers no collections.
- The chooser is one widget for every place a collection is picked as a target: filing
  a selection, and moving a collection (Move To…).
- In a regular collection's own grid the action bar also has Remove From Collection.
