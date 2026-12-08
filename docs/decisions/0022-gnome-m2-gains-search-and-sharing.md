# 0022: The GNOME app of M2 has text search and a small sharing dialog

- Date: 2026-12-08
- Status: Accepted

## Context

The roadmap gave M2's GNOME app "browse the grid, view images, video and audio, add
files" and M2's Android app "pair with a server, browse, search, view". Search, and
sharing and pairing, were GNOME's in M3.

Designing the interaction model showed two gaps in that cut:

- The owner chose a search entry that is always visible in the GNOME header bar. With
  search in M3, M2 would either ship an entry that does nothing or a header that changes
  shape a milestone later. The server's search and the core's query editing are built
  in M1 either way, for Android.
- The Android app of M2 pairs by scanning a code. Nothing in M2 could show one: the
  only source was the server's command line, and the bundled server's network listener
  could be opened only from its configuration.

## Decision

The owner chose, on 2026-12-08:

- GNOME's M2 has working text search: the query as text, the scope switch and
  suggestions. The chips builder and saving a search stay in M3.
- GNOME's M2 has "Share with Other Devices": a switch that opens and closes the bundled
  server's network listener, and "Add a Device", which shows a single-use code as a QR
  and a link. This was chosen over the command line being M2's only source of a code.
  Invites, the device list and revoking stay in M3.

The model both follow: [interaction.md](../design/interaction.md).

## Consequences

- M2's GNOME app grows by search and by the sharing dialog. `design-gnome` designs both.
- The M2 pair of apps can be used together from a fresh install without a terminal:
  open the desktop app, share, scan.
- The core's pairing state gains the sharing side (the listener's state, making a
  code) in M1, where it was M3's.
- The server's `pairing` slice must let the listener be opened and closed while the
  bundled server runs, and let a code be read before it is consumed, which the phone's
  confirmation step needs.
- The command-line invite remains: it is how a standalone server gets its first admin.
