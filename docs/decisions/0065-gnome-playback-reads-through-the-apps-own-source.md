# 0065: GNOME playback reads through the app's own GStreamer source

- Date: 2026-12-15
- Status: Accepted

## Context

gnome.md said the GNOME app plays video and sound with GStreamer, its device token sent
as a request header on GStreamer's HTTP source (souphttpsrc). Planning `gnome-playback`
on 2026-12-15 found that this cannot reach the bundled library: the app talks to its own
server only over a Unix socket (the server runs `--local-only`, and whoever connects to
the socket is trusted as the library's owner), and souphttpsrc speaks only TCP. Two
ways around it were weighed and ruled out. A loopback TCP listener on the server would
need a token and reopen the local-only model. A proxy in the app on 127.0.0.1 would let
any local process reach the library as its owner. The GNOME 51 runtime has GStreamer
1.28.6 with `gtk4paintablesink` (checked on the owner's machine on 2026-12-15).

## Decision

The app plays through GStreamer's GstPlay (the gstreamer-play crate), and its media
come from a source element of the app's own, registered in the process for `hoard://`
addresses. The element reads the file through the core's HTTP client, the same one the
thumbnails use, with Range requests that carry the device token when there is one. It
does so over the socket for the bundled library and over TCP for a paired one. The
video sink is the runtime's `gtk4paintablesink`, made by name; no crate is compiled in
for it (owner's choice, 2026-12-15).

## Consequences

- One code path for the bundled and paired libraries, and no new listener or proxy.
- The app owns the reading: following seeks, reading ahead, and timeouts are its code
  to get right and to test, where souphttpsrc would have done them.
- Running under cargo needs GStreamer's development packages and `gstreamer1.0-gtk4` in
  the dev container; CI's check job installs the development packages.
