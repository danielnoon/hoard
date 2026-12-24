# 0098: Without the local network permission, its page covers every place and can be dismissed to a banner

- Date: 2026-12-24
- Status: Accepted

## Context

When a library answers at none of its addresses and one was held back because Android's
local network permission is missing, the Android app showed the local network's page only
in a place that had shown nothing. A place with a grid on screen kept it, under the plain
"Can’t reach Home library. Trying again…" banner. The owner tried it on their phone at
home with Tailscale off (2026-12-24): every place they had already opened said only that
the library was out of reach, and one, not opened before, offered the permission that
fixes it. Trying again never helps in this state; only the person can end it.

## Decision

The owner chose, on 2026-12-24, from mockups:

- **The page in every place**, one with a grid on screen included.
- **Not now** dismisses it over a place that has shown something, and stands there in
  place of Try again. The grid is back where it was. One dismissal counts for every place
  until the library is reached again or the app starts anew. A place that has shown nothing
  keeps the page as it was, with Try again: there is nothing under it to go back to.
- **A banner with a button after that**: "Hoard can’t reach your network" and Allow, in
  the plain banner's colour and position. It does what the page's button does. It does not
  slide away as the grid scrolls, unlike the plain banner
  ([decision 0073](0073-the-android-connection-banner-sits-above-the-bar.md)), because it
  waits for the person and not for the library.
- **Over a viewer, the banner alone.** A place opened there never gets the page.

Over the banner with a button in every place and no page, and over the page with no way
past it.

## Consequences

- Someone who has not given the permission, at home on Wi-Fi, sees the page over their
  grid each time Tailscale goes and the library is lost with it, even for a moment.
- On someone else's Wi-Fi the page covers a grid though allowing will not help there. Not
  now is the way past it.
- The app keeps, in memory, which libraries' page was dismissed.
