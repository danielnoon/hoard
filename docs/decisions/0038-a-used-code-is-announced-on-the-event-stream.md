# 0038: A used pairing code is announced on the event stream

- Date: 2026-12-09
- Status: Accepted

## Context

GNOME's Share With Other Devices dialog shows an add-a-device code and, when a device
uses it, names that device and shows a new code
([gnome-screens.md](../design/gnome-screens.md#share-with-other-devices)). `pairing`
gave the code's maker `GET /api/codes/{id}`, its state and the name of the device that
used it, "until the event stream can say so" ([auth.md](../design/auth.md#pairing)).
The event stream carried item and job notices only.

Planning `vm-sharing` offered three ways for the core to learn of a use: ask
`GET /api/codes/{id}` every 2 seconds while a code is shown (recommended: no server
change, over the local socket), the same every 5 seconds, or a new server event. The
`organising` track, running in parallel, also adds to the events code.

## Decision

The server announces a used code on the event stream: `code_used`, carrying the code's
id and the new device's name, published once the use commits, and sent only to the
streams of the user who made the code. A code running out is not announced: the core
renews it at its `expires_at`. The owner chose the event on 2026-12-09, over the
recommended polling; who hears it and leaving expiry to the core were the recommended
options.

## Consequences

- The dialog learns of a use at once, with no request every few seconds, and the event
  stream gains its first event addressed to one user, carried in the hub's ring with its
  audience so that a resumed stream is filtered the same way.
- `vm-sharing` changes the server (`hoard-api`, the OpenAPI document, the events hub,
  the code-use handler), and so meets `organising` in those files; whichever merges
  second takes the other in.
- A client that misses the event (the stream reset or reconnected) still asks
  `GET /api/codes/{id}`, which stays.
