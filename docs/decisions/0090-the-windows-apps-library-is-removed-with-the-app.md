# 0090: The Windows app's library is removed with the app, as the GNOME app's is

- Date: 2026-12-23
- Status: Accepted

## Context

The GNOME app keeps its bundled library in the app's own data, which is removed with
the app's data (owner's choice, 2026-12-09, [gnome.md](../design/gnome.md#the-bundled-servers-lifetime)).
On Windows the question comes back harder
([decision 0086](0086-the-windows-app-comes-from-the-microsoft-store.md)): a packaged
app's own data is deleted by Windows when the app is uninstalled, the people
uninstalling are friends and not the owner, and uninstalling is a common way to try to
fix an app. The design's first draft proposed a folder outside the app's data that an
uninstall would leave.

## Decision

Owner's choice, 2026-12-23, over a library that stays and over leaving it to the
packaging spike:

- **The library is in the app's own data and is removed with the app**, as on GNOME.
  The apps behave alike, here and as much as possible in general.
- **The app warns of it where it can.**
- **The rule is looked at again later**: keeping the library could serve someone who
  changes their mind. Issue #322, for both desktop apps together.

## Consequences

- One rule on both desktops, and the simplest packaging: nothing is written outside
  the package's own places.
- A friend who uninstalls the app loses the library it hosted.
- A packaged app runs no code when it is uninstalled, so it cannot warn at that moment.
  Where it does warn is the Windows design slice's to find.
