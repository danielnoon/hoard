# 0002: The desktop app stays alive windowless and supervises the bundled server

- Date: 2026-12-06
- Status: Accepted

## Context

The owner's vision: a non-technical user never thinks about the server. Opening the app
makes sure it is running, it lingers after the window closes, and there is a visible way
to stop it. The owner first pictured the server as a separate lingering service.

The app ships as a Flatpak. Research on 2026-12-06, from the portal, GNOME Shell,
Flatpak and bubblewrap sources, found:

- GNOME's Background Apps list shows Flatpak instances that are running without a
  window. Its close button asks the app to quit and falls back to killing the instance.
- An instance counts as running only while the process Flatpak originally launched is
  alive. A server left behind after that process exits keeps running, but drops out of
  Background Apps and can no longer be stopped from it.

## Decision

Closing the window hides the app but keeps its process alive. That process supervises
`hoard-server` as a child. Quitting the app, from Background Apps or from the app
itself, stops the server. Launching the app again reattaches to the running instance.
An optional setting starts the app windowless at login.

## Consequences

- The stop control comes from the desktop for free, with no tray icon and no extension.
- The app's idle memory stays in use while the server runs.
- The app must request permission to run in the background, and behave sensibly if the
  user refuses.
- This rests on source reading, not a test. A spike must confirm it before the app is
  built on it.
- A server on an always-on machine is a different deployment (a container) and is not
  affected.
