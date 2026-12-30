# 0190: A slideshow plays on a page of its own, at once and fullscreen

- Date: 2026-12-29
- Status: Accepted

## Context

Decision 0186 made a slideshow a thing of its own and left open whether, in the GNOME app, a playing slideshow is a mode of the viewer or a page of its own. The viewer is built around one item: its header, its details pane, its zoom, its item menu. A slideshow is to show several media at once later (layouts of tiled views and overlay layers), which the viewer was not made for. A second question was what Play Slideshow does first: play, or ask for settings.

## Decision

The owner, 2026-12-29, each as recommended:

- A playing slideshow is a page of its own, pushed over the library or the viewer, with its own few controls. It has no details, no zoom, no item menu and nothing that edits.
- Play Slideshow plays at once, fullscreen, with the settings last used on this computer. The settings are changed while it plays, from Slideshow Options, each change applying at once, and are remembered. No dialog comes first.

## Consequences

- The viewer stays one item's. Nothing in it has to learn a state in which its details, zoom and menus are away.
- The page can take a layout of several views without another change of form.
- A video in a slideshow cannot be sought and a picture cannot be zoomed: leaving the show returns to the item in the viewer, where both can.
- The app enters fullscreen by itself, which it did nowhere before, and must put the window back as it was on leaving.
- A person meets the settings only by looking for them. The defaults carry the first show.
