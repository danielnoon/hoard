# 0127: On Windows a client checks whose pipe it reached

- Date: 2026-12-28
- Status: Accepted

## Context

On Unix the library's socket is a file only its owner's user can open, in a folder of
theirs. Windows' named pipes share one space across the machine: any program can make a
pipe of the name the server would use, and wait there for the app. An access list keeps
others out of the server's pipe, but tells a client nothing of a pipe someone else made.
reqwest can speak HTTP over a named pipe, and opens it itself, with no place for a check.

## Decision

The owner's choices, 2026-12-28.

- A client checks the pipe before it sends a byte: that its process is the server the app
  started, or, for a client that started none, that its owner is the client's own user.
- `hoard-core` therefore has a connector of its own, on hyper, over reqwest's pipe with no
  check.
- The pipe's code is one crate, `hoard-pipe`, which the server and the core both use, over
  `windows-sys`. None of windows-rs's focused crates covers pipes or access lists.

## Consequences

- The core has two HTTP clients on Windows, reqwest's for TCP and its own for the pipe, and
  the contract suite must hold both.
- All of the pipe's `unsafe` code is in one small crate, and runs only in CI's `windows` job.
- A program that takes the name first still stops the server from starting.
