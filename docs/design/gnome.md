# GNOME app

Written in Rust with GTK4 and libadwaita, linking `hoard-core` directly. Follows the
GNOME Human Interface Guidelines. Application ID `dev.beaw.Hoard`.

## Packaging

One Flatpak contains the app and the `hoard-server` binary. Nothing is installed on the
host, which matters on an immutable system like Bazzite. The Flatpak needs network
access so the server can listen for other devices. It is built in CI
([tooling.md](tooling.md#build-environment)).

## The bundled server's lifetime

The user never manages the server.

- Opening the app makes sure the server is running.
- Closing the window hides the app. The app process stays alive without a window and
  supervises the server as its child.
- While windowless, the app appears in GNOME's Background Apps list. Its close button
  quits the app, which stops the server.
- Reopening the app reattaches to the running instance.
- An optional setting starts the app windowless at login.
- Server status is also shown in the app's preferences.

The server must remain a child of the process Flatpak launched. A detached server would
keep running but be invisible to Background Apps and unstoppable from it. See
[decision 0002](../decisions/0002-app-supervises-bundled-server.md).

## Connecting

- The app talks to its bundled server over a local socket and is trusted as owner.
- "Share with other devices" opens the server to the network and shows the pairing QR.
- The app can also pair with other servers; the bundled library is the first entry in
  its server list.

## Async

The core owns a tokio runtime off the main thread. Results and state updates cross to
the GLib main loop over channels. Core futures are never spawned on the GLib context.

## Images

- Full-size and animated images are decoded by glycin, the sandboxed loader GNOME's own
  image viewer uses.
- Thumbnails in the grid come from the server already sized and take a cheaper direct
  path into textures.

## Video and audio

GStreamer with the GTK4 paintable sink. The device token is sent as a request header on
the HTTP source. Player controls are built in the app. Codecs come from the GNOME
runtime and its automatically installed codecs extension.

## Grid

A `GtkGridView` over a sparse list model, so only visible tiles exist as widgets and
unloaded ranges are placeholders. Must be measured at 100k items before the design is
relied on.

## Adding media

File chooser, dropping files or folders onto the window, and pasting from the clipboard.
The add dialog allows tags and collections up front and "add as one item".

## Scope

The GNOME app is the first complete client: everything in
[overview.md](overview.md#in-v1), including administration (users, devices, tag tree,
custom fields, Trash, export, wtag import).
