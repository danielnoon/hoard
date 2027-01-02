# 0220: The desktop apps share their supervisor's rules, and no job object ends the server

- Date: 2027-01-02
- Status: Accepted

## Context

The GNOME app keeps its bundled server running by rules written as a state machine that
knows nothing of GTK or processes ([gnome.md](../design/gnome.md#starting-and-watching-the-server)).
The Windows app follows the same rules ([windows.md](../design/windows.md#starting-and-watching-the-server)),
with a process of its own kind around them.

When the GNOME app dies, the system tells its server to stop. Windows has no such signal;
there the server stops, and finishes what it is doing, when its standard input closes,
which a crash of the app does too. A server that hangs just then would stay and hold the
library. A job object can end every child with the app, at once.

## Decision

Owner's choices, 2027-01-02:

- **The rules, and the keeping of the server's last lines, are a crate both apps use**,
  `hoard-supervisor`, over a copy in `hoard-windows`.
- **No job object ends the server with the app.** It would cut off every server whose app
  crashed, in the middle of a write or a conversion, to catch the rare one that hangs. The
  owner would rather have a button that restarts a library another server holds (issue
  #473), which needs its screen designed first.

## Consequences

- A change to a rule reaches both apps, and is tested on both systems.
- `hoard-supervisor` stays plain: no toolkit, no process, no system call.
- Until issue #473 is built, a server that hung as its app crashed is ended by hand: the
  next start says the library is in use.
