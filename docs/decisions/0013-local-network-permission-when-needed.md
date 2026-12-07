# 0013: The Android app asks for the local-network permission only for a local server

- Date: 2026-12-07
- Status: Accepted

## Context

Android 17 enforces a runtime permission, `ACCESS_LOCAL_NETWORK`, for apps that target
API 37 or later. Android's definition of the local network lists the private ranges,
link-local addresses and, by range, 100.64.0.0/10, which is where Tailscale addresses
live; it also excludes VPN connections. Nothing published said which rule wins for a
tailnet peer.

The `spike-android-bindings` spike observed, on a Pixel 11 Pro on Android 17 (API 37.0)
on 2026-12-07, with an app targeting 37, Tailscale connected and Wi-Fi on the server's
LAN:

| Server address | Permission | Result |
|---|---|---|
| Tailscale, `100.86.205.45` | not declared | answered |
| LAN, `192.168.0.141` | not declared | connect timed out |
| Tailscale | declared, not granted | answered |
| LAN | declared, not granted | connect timed out |
| LAN | granted from the system prompt | answered |

The same LAN address answered from the phone's adb shell throughout, so the path was
open and the timeouts were the restriction. A blocked connection is not refused or
reported: it times out.

## Decision

The app declares `ACCESS_LOCAL_NETWORK`. It shows Android's prompt only when the server
address the user gives is on the local network: a private or link-local address, or a
`.local` name. The owner chose this over asking every user at pairing, and over not
declaring the permission.

## Consequences

- Someone who reaches their server only over Tailscale, or at a public address, never
  sees the prompt.
- The app needs a rule for "is this address local" that matches Android's. An address
  that resolves from a name is only known after resolving it.
- A refused permission and an unreachable server look the same from the socket: a
  timeout. The app checks the permission itself when a local address times out, so it
  can say which it is.
- Not observed: a MagicDNS name in place of the 100.x address; a tailnet subnet router
  in front of a LAN address; Android 16, where the restriction is opt-in.
- Android's documentation puts the permission in the nearby-devices group. Whether Play
  or F-Droid want a justification for it was not checked.
