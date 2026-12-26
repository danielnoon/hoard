# 0104: Android's HTTP client repeats a read once when its kept connection was dead

- Date: 2026-12-25
- Status: Accepted

## Context

[Decision 0021](0021-the-http-contract.md) says the platform sends a request at most once,
except one it knows was never written, and rejected repeating `GET` and `HEAD`. The server
closes a connection idle for 30 seconds. OkHttp does not look whether a kept connection is
still open before it sends a read on it, so on the owner's phone the first read after a
pause failed with "The library did not answer" (2026-12-22). The fix of that day repeats
the read once, and the hygiene pass after M2 found it at odds with 0021.

## Decision

The owner's choice, 2026-12-25: the repeat stays, over having the core do it.

- Android's client sends a `GET` or `HEAD` once more, on a new connection, when a
  connection that an earlier request had opened was lost before an answer's head came.
- Nothing else in 0021 changes. A request that changes something is never repeated by the
  platform, and every other retry is the core's.

## Consequences

- The rule is in [core.md](../design/core.md#the-contract), and how Android meets it in
  [android.md](../design/android.md#the-http-trait-in-kotlin).
- A read may reach the server twice. Reads change nothing there.
