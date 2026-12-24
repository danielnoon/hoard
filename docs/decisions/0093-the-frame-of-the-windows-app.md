# 0093: The Windows app asks on a new install, pairs by link, and names its library at the head of the pane

- Date: 2026-12-23
- Status: Accepted

## Context

The Windows app runs its own library and pairs with others
([decision 0084](0084-hoard-gets-a-windows-client.md)), which neither app of M2 does:
the GNOME app has one library and never asks, and the Android app only pairs.
[windows.md](../design/windows.md) left to the `design-windows` slice what a new
install does, what closing the window of an app with no library does, and how a PC
pairs, and said pairing was "by link or by typed code". The slice drew the frame and
put each point to the owner.

## Decision

The owner chose, on 2026-12-23:

- **A new install asks first.** A welcome page offers Start a library on this PC and
  Connect to a library, and nothing runs until one is chosen. Over starting a library
  unasked, as the GNOME app does: a friend who only connects would get a server, a
  tray icon and a start at sign-in they never use.
- **A PC pairs by link only**, pasted or opened. A pairing code is 32 hex characters
  and every address ([auth.md](../design/auth.md#pairing)), so nobody types one, and
  windows.md's "typed code" is corrected. Over scanning with a webcam, and over a
  second, shorter kind of code.
- **The library shown, and the list of libraries, are at the head of the navigation
  pane.** The owner asked to see a button in the title bar drawn as well, compared the
  two, and chose the pane.
- **An app with no library on this PC quits when its window is closed.** It has no
  tray icon and does not start at sign-in.
- **Add files is at the end of the title bar**, not in the row above the grid: the
  owner's own point on seeing the first drawing.
- **The smallest window is 640 × 480 px**, over 480 × 360, which was recommended, and
  over GNOME's 360 px. The navigation pane narrows to icons and never hides.

## Consequences

- The Windows app has no narrow layout: no search button, no sheet for the details, no
  upload button in the title bar. GNOME's sections on a narrow window have no
  counterpart in [windows-screens.md](../design/windows-screens.md).
- The core's list of libraries may hold no bundled library and gain one later
  ([interaction.md](../design/interaction.md#libraries-and-pairing)).
- The welcome page is one of the two places the app warns that its library is removed
  with it ([decision 0090](0090-the-windows-apps-library-is-removed-with-the-app.md));
  the other is beside the library's location in Settings.
- Another PC is paired by a link sent to it, so Share with other devices says so beside
  its code.
