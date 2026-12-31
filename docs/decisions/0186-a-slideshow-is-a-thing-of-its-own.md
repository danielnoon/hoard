# 0186: A slideshow is a thing of its own, saved on purpose

- Date: 2026-12-29
- Status: Accepted

## Context

The design said that any view can be played, that a collection can remember its slideshow settings, and that one global default applies otherwise (data-model.md, "Collections"; search-and-viewing.md, "Slideshows"). Planning M3's design slice for slideshows put the first questions to the owner: what a slideshow is in the GNOME app, and what a collection remembers of it. The owner's answers went past both: a collection may want several different shows, a show may draw on several collections, and a show may lay several views out at once.

## Decision

A pivot (owner, 2026-12-29): a slideshow is a thing of its own.

- A **saved slideshow** is saved on purpose and has its own entry in a list of slideshows in the sidebar. The list is flat: slideshows have no hierarchy. A saved slideshow holds its sources, its layout, its order (as its source has it, shuffled, or sorted), its transition and its soundtrack.
- A **layout** is one view, or any arrangement of tiled views and overlay layers shown at half opacity over what is beneath them, freely combined in the same slideshow. Each view plays a source of its own.
- An **unsaved slideshow** still plays at once from any place, search or selection, and saving it is a deliberate step.
- A collection remembers nothing of a slideshow. What an unsaved slideshow starts with is the design of playing's to say.
- M3 designs all of it. Slideshows of one view, the soundtrack and saving are built first; layouts of several views and overlays are built after them, and may move to a later milestone.

An overlay's opacity is its own since [0203](0203-an-overlays-opacity-is-its-own.md), which changes the half above.

Whether a saved slideshow is the library's or each person's own, and how free a layout is, are left to the design slices, asked of the owner there.

## Consequences

- The design is a track of its own, `design-gnome-slideshows`, of three design slices; the track `design-gnome-items` ends at pages, files and image edits.
- The library gains a kind of thing to store, with its own requests, notices and capability checks, and every app a place in its navigation.
- A slideshow page shows several media at once, which the viewer was not made for: the first design slice settles whether a slideshow is a mode of the viewer or a page of its own with that in view (the owner leans to a page of its own).
- The pivot's documents land with the track `design-gnome-items`, in its pull request of documents alone, and not in one of their own.
- Nothing built depended on the old line: no code, no table and no request holds a collection's slideshow settings, and no open pull request or issue names them.
