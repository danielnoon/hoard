# 0035: A server listens on the network by default; the desktop app opts out

- Date: 2026-12-09
- Status: Accepted

## Context

A standalone server has no app to turn sharing on, and something has to remember across
restarts that sharing is on. Put to the owner on 2026-12-09: a `--share` flag with the
app remembering its switch (recommended), or a setting kept in the library and changed
by a command over the socket. The owner asked instead that a server run from a shell
serve over the network; telling a shell from a service by whether there is a terminal
would leave a systemd service local-only, so the choice became network on by default.

## Decision

`hoard-server serve` opens the network listener at start. `--local-only` starts it
closed, which is how the desktop app starts its bundled server; an admin opens and
closes it through `PUT /api/sharing` while the server runs. The server keeps no record
of it: the app remembers its switch.

## Consequences

- A standalone server needs no flag and no setting to be reachable.
- Forgetting `--local-only` exposes a library to the network, so the desktop app must
  always pass it, and a port in use stops a server that was not given it.
- Nothing on the server says whether sharing was on before a restart; the GNOME app's
  setting is the only record.
