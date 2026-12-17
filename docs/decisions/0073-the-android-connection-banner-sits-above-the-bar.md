# 0073: Android's connection banner sits above the bar, its colour under the status bar

- Date: 2026-12-16
- Status: Accepted

## Context

When the library stops answering with a grid on screen, the Android app shows a banner in
the error container colour. It sat between the search bar (or a place's bar) and the grid,
as `android-screens.md` drew it. Trying the app on their phone, the owner preferred it
above the search bar, "tinting the android status bar red" (2026-12-16), in the error
container colour.

## Decision

The banner is drawn at the very top of each place's page, above the search bar or the
place bar, and its error container colour reaches up under Android's status bar; the bar
under it does not pad for the status bar while it is shown. It slides away with the bar as
the grid scrolls down and returns with it, so the colour leaves the status bar meanwhile
(owner, 2026-12-16).

## Consequences

The status bar's icons sit on the error container colour while the banner shows. Material's
error container follows the theme's lightness, so the icons need no change of their own;
a custom colour scheme would have to keep that true. The grid's top padding is still the
measured height of the banner and bar together.
