# 0010: When background running is refused, closing the window quits the app

- Date: 2026-12-06
- Status: Accepted

## Context

[Decision 0002](0002-app-supervises-bundled-server.md) keeps the app alive windowless to
supervise the bundled server, and noted the app must behave sensibly if the user refuses
the background permission. The `spike-flatpak-background` spike, on GNOME 51.1 on
2026-12-06, found:

- GNOME never prompts: the portal grants the permission silently. The user can turn it
  off per app in Settings → Apps.
- With the permission off, the portal kills the whole Flatpak instance soon after its
  window closes. Neither the app nor its child gets a signal it can handle, so the server
  would stop mid-write.
- The permission can change while the app runs.

## Decision

The app asks the Background portal at startup and again each time its window is about to
close. If the answer is no, closing the window stops the server cleanly and quits the
app instead of hiding it, and the app's preferences say that background running is off.

The owner chose this over asking only once at startup, which would still end in a kill
if the permission were turned off while the app ran, and over doing nothing special,
which would require the server to survive being killed at any moment.

## Consequences

- The server is never killed by the portal for running in the background.
- With background running off, the library is unreachable from other devices whenever
  the window is closed. The preferences have to make that visible.
- The server must still tolerate an unexpected kill (crash, power loss); this removes
  one routine cause, not the need.
