# 0058: The no-fixed-waits lint is a track of its own, and bans `sleep_until` too

- Date: 2026-12-11
- Status: Accepted

## Context

[Decision 0056](0056-no-test-waits-a-fixed-time.md) put the rule "no test waits a fixed
time" in place, and had track `backlog-flaky` remove the existing waits in three slices,
the last of which, `waits-server`, would also add a clippy lint banning
`tokio::time::sleep` and `std::thread::sleep`.

When `waits-server` was planned (2026-12-11), a fresh inventory found about 70 fixed
waits in `hoard-server`: sentinels for five helpers with about 45 callers, a hook on the
blob pin gate, a clock for the jobs runner's due times, monotonic item ids, connection
hooks and the GNOME barrier. The lint would add about 60 `#[allow]`s across every crate.
That is more than one implementer can land in one context, and the track already held
four slices, the most a track holds (`CLAUDE.md`). The inventory also found
`tokio::time::sleep_until` in the jobs runner, a sleep the planned ban would not see.

## Decision

The owner decided on 2026-12-11.

- **The lint is a slice of its own**, `waits-lint`, in a one-slice track
  `backlog-waits-lint` that starts after `backlog-flaky`. `waits-server` removes the
  server's and GNOME app's waits without the lint. Chosen over a fifth slice in
  `backlog-flaky`, and over one oversized slice.
- **The ban names three functions:** `tokio::time::sleep`, `tokio::time::sleep_until`
  and `std::thread::sleep`. Each production use, each poll's sleep and each fake's sleep
  on a paused clock carries `#[allow(clippy::disallowed_methods, reason = "…")]`.

The rest of decision 0056 stands.

## Consequences

- `backlog-flaky`'s pull request merges without the lint. Until `backlog-waits-lint`
  merges, review alone holds the rule, as it has since 0056.
- A track that merges between the two adds no sleep the lint slice does not then allow
  or remove; the lint slice's inventory is taken from `main` when it is planned.
