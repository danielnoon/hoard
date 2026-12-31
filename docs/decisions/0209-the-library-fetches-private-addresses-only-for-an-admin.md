# 0209: The library fetches private addresses only for an admin

- Date: 2026-12-30
- Status: Accepted

## Context

Adding by address has the server fetch a file itself
([server.md](../design/server.md#fetching-from-an-address)). The server sits on the
owner's home network and often on a tailnet, where it can reach things a person who
was only given an account cannot: a router's pages, a NAS, other services. Whoever
may add items could have it fetch those and read the answer as an item. Against
that, the owner's own files are often on exactly such a machine.

## Decision

Owner's choice, 2026-12-30, over fetching no private address at all and over fetching
them for everyone who may add:

**Private, shared and unique-local addresses are fetched only for someone who may
administer. Loopback and link-local addresses are fetched for nobody. Every other
address is fetched for anyone who may add.**

## Consequences

- The server judges the address it connects to, not the name: every address a name
  resolves to, each redirect anew, and it connects only to an address it judged.
- An editor cannot use the library to look around the home network; an admin already
  can reach it.
- An admin can add a file straight from a NAS or another machine at home.
- The library's own computer is never fetched from, so no local service is exposed
  through it, the cloud metadata address included.
- There is no setting for this.
