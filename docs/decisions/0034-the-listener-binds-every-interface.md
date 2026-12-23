# 0034: The network listener binds every interface; codes carry the Tailscale address first

- Date: 2026-12-09
- Status: Accepted; the one address in a code is superseded by 0080

## Context

Sharing a library opens a TCP listener that serves the API over plain HTTP (issue #7).
The design relied on Tailscale to encrypt it. On the owner's Bazzite the default
firewall zone admits high ports on every interface, the tailnet's included, so whatever
the listener binds is reachable ([gnome.md](../design/gnome.md#observed-on-the-owners-desktop)).

The options put to the owner on 2026-12-09 were: bind only the machine's Tailscale
addresses, which was recommended (no sharing without Tailscale, nothing in the clear);
bind every interface; or let the user choose. Listing interfaces would also have needed
a new dependency (nix, or if-addrs with gethostname) or unsafe code of Hoard's own.

## Decision

The owner chose every interface: `0.0.0.0`, port 4673. Choosing interfaces is left to a
settings option later.

The addresses the server reports, and that a pairing code carries, are found without
listing interfaces: the local address of the route to Tailscale's `100.100.100.100`,
when it is a Tailscale address, and then that of the route to the internet. Tailscale's
comes first (owner's choice, the recommended one).

## Consequences

- Sharing works without Tailscale, and no new dependency was needed.
- A device paired at a local-network address sends its bearer token in the clear on that
  network, and anyone there can reach the listener. The token is 256 random bits, so it
  cannot be guessed, but it can be read off the wire. This is accepted for a handful of
  trusted people on a home network; a client on Tailscale avoids it.
- A machine whose local-network address is itself in 100.64.0.0/10 (carrier-grade NAT)
  has that address reported first, as if it were Tailscale's.
- The listener is IPv4 only.
