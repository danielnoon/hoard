# 0004: Uploads use the tus protocol, implemented in-house

- Date: 2026-12-06
- Status: Accepted

## Context

Large videos uploaded from a phone need to survive a dropped connection. Options were a
small custom offset-based protocol (recommended), the tus protocol, the IETF resumable
upload draft, or no resume.

Checked on 2026-12-06:

- Rust tus server implementations are early-stage or tied to another web framework.
- The Rust tus client crate dates from 2019.
- The IETF draft is in working-group last call and not final.

## Decision

The owner chose tus, as an established open standard. Both the server side and the
core's client are written in this codebase against the tus specification.

## Consequences

- More to build and test than a private protocol, in exchange for a documented wire
  format that third-party tools can speak.
- The implementation needs conformance tests of its own.
- tus covers moving bytes only. Turning finished uploads into items (tags, collections,
  one item or several) is a separate commit step in Hoard's own API.
- If the IETF standard is finalized and tus converges on it, revisit.
