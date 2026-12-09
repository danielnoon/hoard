# 0036: Pairing links use the app's own scheme, `hoard://pair`

- Date: 2026-12-09
- Status: Accepted

## Context

A pairing code reaches a new device as a QR code or a link, and a link tapped in another
app has to open Hoard ([interaction.md](../design/interaction.md#pairing)). On Android a
verified App Link needs a domain that publishes an asset-links file the project
controls. A self-hosted server has no such domain, and many are reachable only on a
tailnet or a home network. The only way left to open the app from a link is a scheme of
its own. Any installed app can claim that scheme, so another app could receive a link
meant for Hoard.

## Decision

A link is `hoard://pair?at=<base URL, percent-encoded>&code=<32 hex characters>`, with
the server's first reported address as `at` (owner's choice, 2026-12-09, over
`hoard://<host:port>/<code>`, which cannot say whether the server speaks HTTP or
HTTPS). The risk that another app claims the scheme is accepted, because:

- a code works once;
- a code is short-lived: an add-a-device code for 10 minutes, an invite for 24 hours;
- its maker learns the name of the device that used it, and can revoke that device.

## Consequences

- The link carries a full URL, so a server behind HTTPS later needs no new link form.
- An app that catches a link can pair itself before the intended device does. The
  intended device then sees `code_used`, and the maker sees an unexpected device name.
  The defence is noticing that and revoking the device.
- A longer lifetime for invites widens that window; this is the main thing to weigh
  before changing it.
