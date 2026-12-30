# 0192: A slideshow's transitions are none, crossfade and slide

- Date: 2026-12-29
- Status: Accepted

## Context

The settings of a slideshow include its transition. The recommendation was the smallest set, None and Crossfade. The other choices put to the owner added a sideways slide, and beyond it a slow pan and zoom over still pictures.

## Decision

The owner chose None, Crossfade and Slide, over the recommended two and over adding the slow zoom. Crossfade is what a new install starts with. Slide moves the new slide in from the end going forward, and from the start going back.

## Consequences

- All three are transitions a `GtkStack` has, so the GNOME app draws none of its own.
- With the desktop's animations turned off every transition is None.
- A transition between a picture and a playing video is the part nobody has seen; the slice that builds it says what it found.
- A slow pan and zoom is not designed.
