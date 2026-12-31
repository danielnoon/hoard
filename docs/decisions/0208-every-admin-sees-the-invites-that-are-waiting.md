# 0208: Every admin sees the invites that are waiting

- Date: 2026-12-30
- Status: Accepted

## Context

A pairing code's state is read, and an unused code withdrawn, only by the user who made it ([auth.md](../design/auth.md#pairing)). An invite makes a person and lasts 24 hours. With that rule, a second admin does not know an invite is out until its person appears.

## Decision

The owner chose that every admin sees the invites that are waiting (the name, the role, when each runs out, who made it) and may withdraw any of them. The link is shown once, to its maker, when it is made: the library keeps only its hash, so an invite whose link was lost is withdrawn and made again. Add-a-device codes stay their maker's alone.

## Consequences

- The library gains a list of waiting invites and a withdrawal that any admin may make, and tells admins when either changes.
- An invite still works only while its maker may administer, so the list leaves out those of a maker who no longer may.
