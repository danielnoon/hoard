# 0139: A drop that reorders has an Undo, and a key that reorders has none

- Date: 2026-12-28
- Status: Accepted

## Context

Reordering destroys nothing, so by
[decision 0112](0112-every-action-of-a-selection-that-destroys-nothing-has-an-undo.md)
it would have an Undo; by keys ([decision 0135](0135-keys-and-menu-entries-reorder-without-a-drag.md))
it is a run of small steps, each of which the opposite key takes back.

## Decision

The owner chose the recommended option, over a toast after every reorder and over
none at all: a drop that reorders items or collections is followed by a toast with
Undo, which puts them back where they were. Ctrl+Shift with a movement key, and the
menu's Move to Start and Move to End, say nothing.

## Consequences

- The library answers a move with where each thing was, and takes those places back
  as an undo.
