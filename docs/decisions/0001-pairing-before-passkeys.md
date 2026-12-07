# 0001: Device pairing in v1; passkeys arrive with the web client

- Date: 2026-12-06
- Status: Accepted

## Context

The owner's first preference was passkey-only sign-in, as the most convenient option, if
platform support allowed. Research on 2026-12-06 found:

- Passkeys are bound to a hostname and need HTTPS with a trusted certificate. Bare IP
  addresses and plain HTTP can never be used. Changing the hostname invalidates every
  registered passkey.
- Linux has no usable platform support for passkeys in native apps. The credentials
  portal work is pre-release, needs a patched portal, and is not packaged in Fedora.
  GNOME has no built-in authenticator.
- Android requires each server's domain to publish a file vouching for the app's signing
  certificate and to be reachable by Google. That does not fit arbitrary self-hosted
  hostnames or names that exist only on a private network.
- Comparable self-hosted projects sign native apps in through a browser or by device
  pairing. None runs passkey ceremonies inside native apps against self-hosted domains.
- v1 has no web client, so there would be no browser page to host the ceremony anyway.

## Decision

v1 has no passwords and no sign-in screen. The desktop app on the server's own machine
is trusted through a local socket. Every other device is paired by QR code or one-time
link and holds a revocable token of its own.

Passkeys are added with the web client, as its sign-in, with the ceremony always running
in a real browser on the server's HTTPS hostname. Native apps keep their paired tokens.

## Consequences

- Nothing in v1 depends on a hostname or a certificate, so plain HTTP over Tailscale
  works.
- Recovery when all devices are lost is an invite generated on the server's command line
  or from the desktop app.
- A device token is a long-lived bearer credential. Listing and revoking devices must be
  easy from day one.
- When passkeys arrive, the server's hostname becomes something users must not change
  casually.
