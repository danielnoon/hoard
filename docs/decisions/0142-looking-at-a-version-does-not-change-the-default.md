# 0142: Looking at a version does not change the default

- Date: 2026-12-28
- Status: Accepted

## Context

Switching versions could mean looking at another rendition, or choosing which one the
library shows.

## Decision

The owner chose the recommended option on 2026-12-28: showing a version lasts while
the viewer stays on that page and changes nothing for anyone. Use as Default is its
own action, with a toast and Undo, for someone who may reshape. Anyone who views may
look.

Over switching setting the default, which makes a look a change to the library and
keeps viewers from switching.

## Consequences

- Which version is shown is the viewer's state and ends with the page.
- Changing the default is reshaping.
- Copy and Open in Another App act on the version shown.
