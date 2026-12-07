# 0010: When background running is refused, closing the window quits the app

- Date: 2026-12-06
- Status: Accepted

## Context

[Decision 0002](0002-app-supervises-bundled-server.md) keeps the app alive windowless to
supervise the bundled server, and noted the app must behave sensibly if the user refuses
the background permission.

The `spike-flatpak-background` spike, on GNOME Shell 51.1 on 2026-12-06, observed that:

- With the permission never set, the portal granted it without a prompt.
- With the permission set to "no", the portal answered `background: false`. After the
  window closed, the whole instance, app and child, was gone, and neither had received
  the SIGTERM or SIGINT it handles.

Reading xdg-desktop-portal's `background.c` the same day explains this. The portal
checks windowless instances 5 and 10 seconds after any change, reads the permission
afresh each time, and sends SIGKILL to those whose permission is "no". A user can turn
the permission off at any time, in Settings → Apps.

## Decision

The app asks the Background portal at startup and again each time its window is about to
close. If the answer is no, closing the window stops the server cleanly and quits the
app instead of hiding it, and the app's preferences say that background running is off.

The owner chose this over two alternatives. Asking only once at startup would end in a
kill if the permission were turned off before the window closed. Doing nothing special
would require the server to survive being killed after every window close.

## Consequences

- In the usual case, the server is stopped cleanly rather than killed. If the user turns
  the permission off while the app is already windowless, the portal still kills it, so
  the server must tolerate an unexpected kill (as it must for a crash or power loss).
- With background running off, the library is unreachable from other devices whenever
  the window is closed. The preferences have to make that visible.
- Every request must pass the current "start at login" setting as `autostart`. The
  portal rewrites the autostart entry on each granted request, so a request without it
  silently turns that setting off. Starting at login cannot work while background
  running is refused.
