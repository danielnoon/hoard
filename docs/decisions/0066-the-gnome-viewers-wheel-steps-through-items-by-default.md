# 0066: The GNOME viewer's scroll wheel steps through items by default

- Date: 2026-12-15
- Status: Accepted

## Context

As `gnome-viewer` built it, the GNOME viewer's plain scroll wheel did nothing on a
fitted picture and panned a zoomed-in one; Ctrl and the wheel zoomed. GNOME's own image
viewer (Loupe) zooms with the plain wheel. The owner tried the build on 2026-12-15 and
asked for the wheel to go to the previous or next item, with zooming kept as a choice
(issue #250).

## Decision

Preferences gains a Scroll Wheel row: Previous and Next Item, the default in a new
install, or Zoom. Previous and Next Item steps one item per wheel notch on pictures,
videos and sounds, and a touchpad steps one item per deliberate distance. Zoom makes the
plain wheel zoom a picture, fitted or zoomed in. In both modes Ctrl and the wheel zoom,
and a picture zoomed in pans with a two-finger scroll (owner, 2026-12-15).

## Consequences

- The default differs from Loupe's, on purpose: Hoard's viewer is for going through a
  collection, and a person used to Loupe can choose Zoom.
- In Previous and Next Item, the wheel pans a zoomed-in picture rather than stepping, so
  stepping needs the picture fitted first (Ctrl+0, or a double-click).
- The touchpad's distance, `viewer::wheel::TOUCHPAD_STEP`, was set without a real
  touchpad and may need tuning on the owner's.
- Android's viewer is unchanged: it has no wheel.
