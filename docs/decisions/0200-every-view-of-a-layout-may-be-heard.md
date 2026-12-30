# 0200: Every view of a layout may be heard

- Date: 2026-12-29
- Status: Accepted

## Context

With several views a video or a sound may play in more than one at once. The recommendation was that a slideshow marks at most one view as the one that is heard. The other choices were that every view has its own switch and all are mixed, and that a layout plays its soundtrack only.

## Decision

The owner chose, against the recommendation, that every view may be heard: each view has its own Play Item Sound, and all that are on are mixed at the show's one volume. Each view also keeps its own order and time and turns on its own, as recommended, while pause, next and previous act on every view.

## Consequences

- Two videos may sound at once; turning a view's switch off is how that is avoided.
- The soundtrack ducks while any view's own sound is heard.
- A new view copies the switch of the view it was split from.
