# 0193: The soundtrack ducks under an item's own sound

- Date: 2026-12-29
- Status: Accepted

## Context

A slideshow may have a soundtrack, a collection of sounds, and may also play the sound of its videos and sound items. The design had said the soundtrack "ducks or pauses" while such an item plays. The recommendation was to pause it, so that two sounds never play together.

## Decision

The owner chose ducking, over the recommended pause and over a setting that offers both: while a slide's own sound is heard, the soundtrack plays on at a fifth of its volume, and comes back up when that slide ends. With item sound turned off nothing ducks, since nothing of the slide's is heard.

## Consequences

- Two players sound at once in each app, which neither app does anywhere else.
- A soundtrack keeps its place in time under a long video, and has moved on by the end of it.
- The level of a fifth is a starting value: it is one number in each app and can be changed when it has been heard.
- An app must learn from its player whether a video has sound at all, since one without does not duck the soundtrack.
