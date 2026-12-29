# 0145: The tag manager is a page of the window

- Date: 2026-12-28
- Status: Accepted

## Context

Manage Tags could be a dialog over the window or a page that replaces the content.

## Decision

The owner chose the recommended option: a page of the window, as the Collections page is ([decision 0134](0134-the-top-level-collections-have-a-page.md)). The sidebar stays and Back leaves it. A dialog was not taken: a wide tree and a drag are cramped in one, and Show Items would have to close it.

## Consequences

- The core's shell gains a place for it, with no items and no search of items.
- At a narrow width it is a page like any other, not a sheet.
