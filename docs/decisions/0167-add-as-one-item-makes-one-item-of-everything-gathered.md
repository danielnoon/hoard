# 0167: Add as One Item makes one item of everything gathered

- Date: 2026-12-28
- Status: Accepted

## Context

Add With Options gathers files and folders
([gnome-screens.md](../design/gnome-screens.md#add-with-options)). Adding as one item
had to say what one item is when folders are among them.

## Decision

The owner chose the recommended option on 2026-12-28: one switch, and everything
gathered, folders read through, becomes the pages of one item, in the order of the
files' names with numbers as numbers, which the dialog's list can change before
anything is sent.

Over an item for each folder, which adds many sets at once and has two meanings to
explain, and over a choice of three in the dialog.

## Consequences

- A folder of scans is added as one item in two steps; many folders, each as its
  own item, are added one at a time until a later design takes that on.
- The order of pages is settled before the files are sent, so the app lists every
  file of a folder.
