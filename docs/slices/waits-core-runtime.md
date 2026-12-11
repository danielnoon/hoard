# Slice: waits-core-runtime

- Track: backlog-flaky, milestone M2
- Design areas: [tooling.md, "Tests and time"](../design/tooling.md#tests-and-time),
  [core.md](../design/core.md) (the runtime, the event stream, the HTTP contract suite)
- Issues taken: the timing point of #71
  (`runtime::tests::dropping_the_future_aborts_the_task`); #71's other points stay with
  `core-libraries`, so the slice does not close it.
- Model: large. The hardest decision left to the implementer is in the contract suite,
  which also runs against the Android app's OkHttp client: each `SETTLE` and each
  "no further request" must become a signal or sentinel that holds for any client that
  meets the contract, without letting a client that breaks it pass.

## Goal

The core's event-stream tests run on a paused clock, the tests of `runtime.rs` and
`http/mod.rs` wait for a signal from the task they watch, and the HTTP contract suite
shows that no further request came with a sentinel request and measures time only in
its cases for a time limit.

## Acceptance checks

- [ ] `runtime.rs` has a `#[cfg(test)] pub(crate) fn paused() -> Core` (Plan step 1)
  with a unit test showing a `tokio::time::sleep` of an hour run through it finishes at
  once.
- [ ] Every test in `src/events/tests.rs` that waits on the stream's backoff or timers
  makes its `Core` with `Core::paused()`; no `tokio::time::sleep` in that file other
  than a poll's, and `Read::`'s scripted reads hold on gates, not times.
- [ ] `grep -nE 'thread::sleep|tokio::time::sleep' crates/hoard-core/src/runtime.rs`
  finds nothing in its tests; the two abort tests wait for a signal that the task
  started and for its future to be dropped.
- [ ] `grep -n 'from_millis(10)' crates/hoard-core/src/http/mod.rs` finds no `timeout`
  around a read: `a_dropped_read_releases_and_reads_no_more` polls the read once.
- [ ] In `src/http/testing/cases.rs`, `GRACE` and `SETTLE` are gone; `expect_exactly`
  shows "no further request" with a sentinel request; the remaining
  `tokio::time::sleep` calls and `Instant` measurements are in cases of a time limit
  (connect, head, idle, exchange, release) only, each with a comment naming the limit.
- [ ] The breakers in `tests/http_contract_breakers.rs` still fail the cases they
  break: `cargo test -p hoard-core --test http_contract_breakers` passes.
- [ ] `cargo test -p hoard-core --lib events runtime http` passes, and
  `cargo test -p hoard-core --test http_contract --test http_contract_outside_tokio --test events`
  passes.
- [ ] `src/events/tests.rs`, the `runtime` tests and `http_contract`, each built once,
  pass 20 runs in a row pinned to two cores (`taskset -c 0,1`, one at a time, stop at
  the first failure), `TMPDIR` under `/var/tmp`, deleted afterwards.
- [ ] `cargo clippy -p hoard-core --all-targets --features reqwest,http-testing` is
  clean; `cargo fmt --all` leaves nothing.
- [ ] `core.md` says how the contract suite shows that no further request came, and
  that the events tests run on a paused `Core`; CI's `android` job, which runs the
  suite against OkHttp, passes.

## Out of scope

- The lint and the `#[allow]` on polls and on production sleeps: `waits-server`.
- `crates/hoard-core/tests/events.rs` and other integration tests outside the files
  named here, unless they share a helper this slice changes.
- #71's other points: `core-libraries`.
- A test `track/android-frame` (#183) adds to `src/events/tests.rs`
  (`retry_now_while_connected_does_not_cut_a_later_backoff_short`): its own slice was
  asked to write it on the paused clock. If #183 merges before this slice closes and
  the test still sleeps, it is moved onto `Core::paused()` here.

## Plan

Line numbers are from the files at the `Plan slice` commit.

1. **`Core::paused()`**, `src/runtime.rs`, `#[cfg(test)]`: builds a current-thread
   runtime with `start_paused(true)` and `enable_time` (and `enable_io` under
   `reqwest`), and drives it on a thread of its own (`std::thread::spawn` running
   `block_on` of a future that ends when the `Core` is dropped, e.g. a oneshot), so
   `spawn`, `run` and `spawn_detached` work as on the multi-thread runtime. Its `Drop`
   stops that thread. Auto-advance means a timer on it fires once every task on it is
   idle, in timer order: a wait run through it, `core.run(tokio::time::sleep(d))`, ends
   only after every timer of the stream due before `d` has fired. That is the sentinel
   for "no further attempt". Unit test: an hour's sleep through it returns at once.
   Production `Core::new` is unchanged.
2. **`src/events/tests.rs`.** The tests that depend on backoff or timers (`started`'s
   callers that see `Retrying`, the `longest_wait * 2` absence at ~365, the backoff
   sequence at ~440) use `Core::paused()`.
   - ~365 (`Ended` then no further request): sentinel
     `core.run(tokio::time::sleep(SETTINGS.longest_wait * 2))`, then assert one request.
     With the stream's task gone after `Ended`, also acceptable: wait for the task to
     drop its client (`Arc::strong_count(&platform) == 1`, a poll). Use the sleep on the
     paused core; say why in a comment.
   - ~545 (`a_subscriber_that_fell_behind_still_learns_the_stream_ended`, 500 ms): the
     wait is for the task to have published every chunk. Wait for the state it checks:
     the second open has been asked for (`platform.requests().len() == 2`, through a
     `Notify` or `watch` the platform signals on each open, or a poll), then drain.
   - Any `Read::` that waits a time becomes `Read::Gate` (flaky-tests built it); a
     `Read::Pause`-like sleep left in the fake runs on the paused core and is commented
     as such.
   - ~672: the 1 s `timeout` is a hang bound; make it `Duration::from_secs(5)` like the
     file's others.
   - Tests that use a real socket (`ScriptedServer`, `ReqwestHttpClient`) stay on
     `Core::new()`: auto-advance would fire their HTTP timeouts while they wait on I/O.
     Say so beside `Core::paused()`.
3. **`src/runtime.rs` tests** `dropping_the_future_aborts_the_task` (#71) and
   `dropping_a_spawned_task_aborts_it`: the task sends on a `started` channel, then
   awaits `std::future::pending()` holding a guard whose `Drop` sends on a `dropped`
   channel and which sets `happened` only if it is ever polled past the pending. The
   test waits for `started`, drops the wait or the `Task`, waits for `dropped` (a std
   channel `recv_timeout` with a generous bound), and asserts `!happened`. No sleeps.
4. **`src/http/mod.rs` ~400** (`a_dropped_read_releases_and_reads_no_more`): poll the
   read once (`futures`-free: `std::future::poll_fn` with a noop waker, or
   `tokio::task::yield_now` plus `FutureExt::now_or_never` if the crate already has it;
   no new dependency), assert it is pending, drop it.
5. **`src/http/testing/cases.rs`.**
   - `expect_exactly(server, count)`: after `wait_for_requests(count)`, send a sentinel
     request through the same client to a route of its own (`/sentinel`, added to each
     case's server by `server()`), wait for the server to record it, and assert that
     exactly `count` requests came before it and that it is the last. Comment: a client
     that retries does so before it answers the call the case made, so its retry is
     recorded before the sentinel is sent. Check each of the 13 callers: the sentinel
     must not change what the case asserts about connections (a case that counts
     connections or closes counts the sentinel's separately).
   - Each `SETTLE` (~918, ~931, ~943, ~972, ~1024): replace it with the event it stands
     for, from the server side (`wait_for_requests`, `wait_for_gate`, the head or a chunk
     the case reads itself). Where the state cannot be observed and the case's check
     holds whichever state the client is in, delete it and say so in a comment.
   - `idle_counts_only_while_reading` (~754, `sleep(idle * 3)`) and the cases at ~634-740
     measure a time limit: they stay, each commented with the limit it measures.
   - `release_quickly` (~220) measures that `release` does not block: a limit, stays.
   - Run the breakers (`tests/http_contract_breakers.rs`) to show each still fails
     the case it breaks.
6. **Docs.** `core.md`, "The contract suite": how a case shows no further request came
   (the sentinel), which cases measure time and why. Where `core.md` describes the
   events tests or the runtime, add that the events tests run on a test-only paused
   `Core`.
7. **Proof.** The 20-run pinned loops (acceptance checks).

## Decisions made here

Owner, 2026-12-11, through the question tool:

- The events tests get a paused clock from a test-only `Core::paused()`: a
  current-thread runtime, started paused, driven on its own thread. Production `Core`
  is unchanged. Chosen over letting `Core` run on the caller's runtime, and over gates
  on the real clock.

## State

Approved by the owner, 2026-12-11. Implemented (fb1097f..aba20fb). Main merged in
(6ea8432). Orchestrator's check: acceptance greps hold; changed files all in the plan.
Independent review (extra-large model) done; one defect went to the owner, who chose
(2026-12-11) to name it as a limit of the suite and file #203 for a hook.

## Next step

Review fixes, to the implementer (each one not reviewed again):

1. `cases.rs` `release_ends_a_waiting_read`, `dropped_read_then_release_closes`,
   `cancelling_send_while_body_arrives_closes`: the read polled once (or nothing after
   `wait_for_gate`) reaches the socket wait for the Rust clients only; OkHttp launches a
   coroutine and release can win. Owner's decision: keep the cases as they are, and say
   so honestly: each case's comment says which state it reaches for which client;
   `core.md`'s "with these limits" list gains the limit (a read blocked at release,
   cancel or drop is reliably reached only by the Rust clients; #203), and the sentences
   that say "polled once, so it waits" (~838-841) and that cancelling is exercised "as it
   happens in the app" (~864) are corrected.
2. `events/tests.rs` ~571 `a_subscriber_that_fell_behind_still_learns_the_stream_ended`:
   `opened(2)` comes before the task has read the 401 and published `Ended`, so which
   path the drain takes is random. Before draining, wait (poll) until
   `events.connection()` is `Ended` (bind `_events`), so the test takes the "stream ended
   meanwhile" path every time.
3. `runtime.rs` ~107-110: the driver thread drops its runtime, which waits for running
   `spawn_blocking` work; call `runtime.shutdown_background()` there, as the comment
   says.
4. `runtime.rs` ~178: a test for dropping a paused `Core` on its own thread (an
   `Arc<Core>` moved into a task on the core and dropped there; a channel signals the
   drop returned).
5. `cases.rs` `expect_exactly` and `core.md` ~833: word "a client retries before it
   answers the call" as the sentinel's limit (a request a client sends after the call
   returned is not caught), not as a fact.
6. `runtime.rs` `watched()` ~326-331: the `happened` flag can never be set; remove it,
   leaving the `dropped` check.

Then run the changed tests, the 20-run pinned loops of `events::tests`, `runtime::tests`
and `http_contract`, clippy and fmt, and report.
