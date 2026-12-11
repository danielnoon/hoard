# 0056: No test waits a fixed time

- Date: 2026-12-10
- Status: Superseded by 0058

## Context

Five tests failed under load (issues #90, #97, #125, #138 and #160). Since
[decision 0054](0054-the-full-check-runs-in-ci.md) the tests run only in CI, so each
such failure costs a pull request a rerun of several minutes.

While their fix was planned (slice `flaky-tests`, 2026-12-10) the owner asked whether
other tests waited hard-coded times, and for a rule against it: "we should have some
other strategy - either buffering connections or having some kind of hook".

An inventory of the test code that day found about 100 fixed waits: 58 in `hoard-core`,
44 in `hoard-server`, 2 in `hoard-gnome`, none in the Android app.

- 10 wait a time, then assert that something happened.
- 40 wait a time, then assert that nothing happened: `quiet_for`, `no_run_within`,
  `is_quiet`, `woken`, `completes`, `expect_exactly`, `notices` and their callers.
- 41 delay one side to force an order, eight of them so that two ids or creation times
  fall in different milliseconds.
- 13 assert on elapsed time.

Beside them stood 43 polls (look at a state, sleep a few milliseconds, look again, fail
at a deadline) and 37 timeouts that only bound a hang. No test used tokio's paused clock.

## Decision

The owner decided on 2026-12-10.

- **No test waits a fixed time.** It waits for the state or event it checks: a gate or
  hook in a fake, the listener's next state, or a sentinel action whose effect must come
  after anything the test rules out.
- **Code driven by time runs on tokio's paused clock or an injected clock.**
- **A time appears only as a generous bound that turns a hang into a failure.**
- **The one exception is a test of a time limit itself** (HTTP timeouts, the shutdown
  deadline, backoff): it may measure elapsed time against that limit.
- **A poll stays where it is**, since it waits for a state, and its sleep is allowed at
  its site. The owner chose this over one polling helper per crate and over replacing
  every poll with a notification.
- **A lint and review enforce it.** clippy's `disallowed-methods` bans
  `tokio::time::sleep` and `std::thread::sleep`; each production sleep and each poll
  carries `#[allow(clippy::disallowed_methods, reason = "…")]`.
- **Track `backlog-flaky` removes the existing waits** in three slices after
  `flaky-tests`. The lint lands in the last, once the sleeps are gone.

## Consequences

- Showing that something did not happen takes a sentinel that provably comes after it,
  which is more thought per test than a quiet period. A sentinel that does not order
  after what it rules out passes while testing nothing; the review looks for that.
- Fakes grow gates and hooks, and some production code takes a clock or an id source so
  a test can drive it: the sharing code's expiry, the jobs' due times, ids made in the
  same millisecond. A hook that only delays, as the upload queue's `set_add_delay` does,
  goes.
- The lint cannot see an absence wait written as a short `timeout()`, and does not read
  Kotlin. Review catches both.
- A fake that sleeps on the paused clock calls a banned function and carries the allow
  with its reason.
- Until the lint lands the rule is held by review alone. The tracks running on
  2026-12-10 were told of it.
- `backlog-events` starts after `backlog-flaky`, so it starts three slices later.
