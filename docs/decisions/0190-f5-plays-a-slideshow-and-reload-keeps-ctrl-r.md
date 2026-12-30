# 0190: F5 plays a slideshow, and Reload keeps Ctrl+R

- Date: 2026-12-29
- Status: Accepted

## Context

In the GNOME app as built, F5 and Ctrl+R both reload a grid. F5 is also the key GNOME's image viewers give a slideshow, and the owner wanted a key for Play Slideshow from the grid and the viewer.

## Decision

The owner, 2026-12-29, as recommended, over Shift+F5 for the slideshow and over no key at all: F5 plays a slideshow, of the place or the search shown, of the selection while items are being selected, and from the item shown in the viewer. Reload is Ctrl+R alone.

## Consequences

- A key that is built changes its meaning. The slice that builds Play Slideshow takes F5 from Reload in the same change, and Keyboard Shortcuts lists both.
- Someone used to F5 for reloading starts a slideshow instead, which Escape leaves at once; nothing is lost by it.
- In the editor Ctrl+R is Rotate Right, and the grid's Reload does not act there, as before.
- The Windows app's F5 is its own design's to settle, with its slideshow.
