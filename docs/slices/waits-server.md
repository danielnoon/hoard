# Slice: waits-server

- Track: backlog-flaky, milestone M2
- Design areas: [tooling.md, "Tests and time"](../design/tooling.md#tests-and-time),
  [server.md](../design/server.md) (jobs runner, blob store, item ids, test support)
- Issues taken: none
- Model: medium (the roadmap's size). The hardest decision left to the implementer is
  the manual clock in the jobs runner (Plan step 4), which changes production code that
  runs concurrently; the plan names its shape, the points it replaces and the order its
  tests rely on.

## Goal

No test of `hoard-server` or `hoard-gnome` waits a fixed time, and items made in a row
get distinct, ordered ids without a sleep, in the core's tests too.

## Acceptance checks

- [ ] `items::create` makes strictly increasing ids within a process; a unit test makes
  100 items back to back and finds their ids ascending; no test in `hoard-server` or
  `hoard-core` sleeps to keep two ids or creation times apart
  (`items/mod.rs` ~791, `ingest.rs` ~605, core `grid.rs` ~201, ~455, ~881, `viewer.rs`
  ~152, ~154).
- [ ] `quiet_for`, `no_change`, `is_quiet`, `woken`, `completes`, `notices` and
  `no_run_within` are gone; each absence check they served waits on a sentinel, named in
  a comment that says why its effect comes after the effect ruled out.
- [ ] `BlobStore` exposes a count of pins and removals waiting at the gate, with a unit
  test; the blob, purge and reconcile tests that slept to let a pin or removal park wait
  on it instead.
- [ ] The jobs runner reads time from a clock it is given; the job tests drive due times
  and backoff with a manual clock, with no sleep and no elapsed-time assert other than the
  stop deadline's.
- [ ] `grep -rnE 'sleep\(|sleep_until\(|timeout\(' crates/hoard-server crates/hoard-gnome`
  in test code shows only polls inside a deadline, hang bounds of 5 s or more, fakes
  (child-process scripts), and tests of a time limit (shutdown deadline, keep-alive,
  stop deadline), each of the last commented with its limit. The implementer's report
  lists every remaining line with its class.
- [ ] `one_core_is_made_at_a_time` (hoard-gnome) holds its maker at a `Barrier` and
  shows the slot is locked meanwhile; no sleep.
- [ ] `cargo test -p hoard-server` (narrowed per file while working; the whole crate's
  tests once at the end) passes; `cargo test -p hoard-core --test grid --test viewer`
  passes; `cargo test -p hoard-gnome --lib application` passes, if it builds here (the
  GNOME crate builds in the Flatpak SDK; if it does not build on the host, CI shows it).
- [ ] Each rewritten server test file, and `jobs::tests`, `blobs::tests`, `events::tests`,
  `db::tests`, built once, passes 20 runs in a row pinned to two cores (`taskset -c 0,1`,
  one at a time), `TMPDIR` under `/var/tmp`, deleted afterwards.
- [ ] `cargo clippy -p hoard-server -p hoard-core --all-targets --features hoard-core/reqwest,hoard-core/http-testing`
  is clean; `cargo fmt --all` leaves nothing.
- [ ] `server.md` describes the monotonic ids, the jobs runner's clock and the gate's
  waiting count; its test-support paragraph names the sentinel helper.

## Out of scope

- The clippy lint and its allows: slice `waits-lint`, track `backlog-waits-lint`
  (decision 0058).
- Polls (look, sleep, look again, inside a deadline): they stay.
- `glib::timeout_future` poll in `server_process.rs` and the child scripts' `sleep`:
  fakes and polls, they stay.
- A `Clock` for the server's other timestamps (`accounts::now()`): not needed (Decisions).

## Plan

Line numbers are from the files at the `Plan slice` commit (from a read-only inventory
of 2026-12-11; check each before changing it).

1. **Monotonic ids.** `items::create` (`src/items/mod.rs` ~251) keeps the last id's
   millisecond in a process-wide `static` (an `AtomicU64` updated by `fetch_max`/CAS)
   and makes the id with `max(now, last + 1)`; `added_at` stays `now()`. Unit test: 100
   `create`s in a row give ascending ids. Then remove the id sleeps (server
   `items/mod.rs` ~791 test may keep `new_v7` with explicit times; `ingest.rs` ~605; core
   `grid.rs` ~201, ~455, ~881 `titled`; `viewer.rs` ~152, ~154), checking each test's
   order assertion now holds by id order. `server.md`: ids of one process strictly
   increase; an id's time can run ahead of `added_at` under bursts.
2. **The event sentinel.** In `tests/support/mod.rs`, `EventStream::quiet_for(wait)`
   (~827) becomes `quiet(&server)`: it publishes an `items_changed` for a fresh `ItemId`
   in `Place::All` (visible to every role) through the server's hub, reads the stream
   until that notice, and panics on any other event before it. The hub delivers in
   publish order, and every API handler publishes before it replies. Callers:
   `tests/events.rs` (13), `collections.rs` ~501, ~523, `tags.rs` ~507, `fields.rs`
   ~660, `purge.rs` ~219. Where the effect ruled out comes from a job (`purge.rs`,
   `ingest.rs`), first wait for that job's ending event, then the sentinel. Check each
   caller whose stream resumes or filters (e.g. `events.rs` ~206) still receives the
   sentinel; if one cannot, find another ordered sentinel and say which.
   - `tests/ingest.rs` `no_change` (~670, 3 callers) and ~511: the same sentinel.
     ~493-495: wait for the probe job's ending event, not a `SETTLE`.
   - `src/events.rs` `is_quiet` (~406, 11 callers): publish a sentinel change and assert
     the subscription's next item is that sentinel (`nothing_before`).
   - `src/purge.rs` `notices` (~636, 3 callers): after the purge returns, publish a
     sentinel and return everything read before it.
   - `src/db/mod.rs` `woken` (~815): a positive wake waits on `notified()` (bounded); an
     absence makes a sentinel commit to the same table and then sees exactly one stored
     wake (`notified()` completes, a second is not ready). Confirm the wake happens before
     `write()` returns; if not, wait for the sentinel's wake first.
3. **The blob gate's waiting count.** `BlobStore` (`src/blobs.rs`, `Inner.gate` ~198)
   gets `pub fn waiting(&self) -> watch::Receiver<Waiting>` with
   `pub struct Waiting { pub pins: usize, pub removals: usize }`: `pin()` and
   `removal()` count themselves waiting before they await the lock and uncount through a
   guard when they get it or are dropped. Unit test of the count. `completes` (~1043)
   goes; `a_removal_waits_for_every_pin_…` (~1061), `a_waiting_removal_is_not_starved_…`
   (~1084, ~1090), `purge.rs` ~796, `reconcile.rs` ~279, ~301, ~317 and `tests/purge.rs`
   ~266 wait for `removals == 1` or `pins == 1`, then assert, stop or abort. A pin queued
   behind a held removal is shown "not finished" only after it is counted waiting.
4. **The jobs runner's clock.** `src/jobs`: a `Clock` the runner is given (an enum or a
   trait object): `System` (today's `now_ms()` and `tokio::time::sleep`) and, for tests,
   `Manual` (an `AtomicI64` of milliseconds and a `watch` the sleeper waits on; it starts
   at the real `now_ms()` and only moves forward by `advance`). Replace the `now_ms()`
   reads in `runner.rs` (~67, ~186, ~226, ~349, ~390, ~509) and `enqueue` (`mod.rs` ~85),
   and `sleep_until(next_due)` (~506-512) with the clock's `until(at)`. `Server` and every
   production caller keep the system clock; how a test gets a `Manual` one (a
   `Jobs::recover_with_clock` or a field on the options) is the implementer's, `pub` only
   as far as the tests in `src/jobs/tests.rs` need. The stop deadline (~91, ~328) stays
   on `Instant`/`sleep_until`: a time limit. Tests:
   - `no_run_within` (~100) goes. ~422 (rolled back): a committed sentinel job enqueued
     after it is the first run. ~510, ~534: the row is `failed`, which cannot be claimed;
     no wait. ~629: `recover` fails the row before `start` returns; assert, plus a
     sentinel job as the next run. ~579, ~580 (concurrency): a job of a third kind as the
     sentinel, then the rows' states.
   - ~452-480 (backoff): with the manual clock, `Retrying { at }` is `now + FIRST_RETRY`,
     then double; advance to `at - 1`, a sentinel job runs first, advance to `at`, the
     retry runs.
   - ~654 (finishes within the stop deadline): a flag the job sets as it returns, read by
     the stop's own future.
   - ~698-701 (gives up when asked): `stop` with an hour's deadline under a 5 s hang
     bound, no elapsed assert. ~671-673 stays: a test of the deadline.
5. **The rest.**
   - `src/api/mod.rs` ~329: the write closure blocks on a std channel the test sends on
     after dropping the request.
   - `src/db/mod.rs` ~649 and `jobs/tests.rs` ~654: a flag set as the held work returns,
     read by the close's or stop's own future, in place of "not finished after 100 ms".
   - `src/events.rs` ~709: the waiter is ended by `stop()` whether parked or not: drop the
     sleep.
   - `src/network.rs` ~656 (`half_a_request`) and `tests/shutdown.rs` ~42: wait until the
     listener has accepted the connection: a count of open connections the listener
     already keeps, or a `watch` of it if none (smallest), exposed for tests. ~704: raise
     `ended`'s 100 ms bound to a hang bound.
   - `tests/events.rs` ~369-374: drop the `elapsed < 2 s` assert (the stream's end is
     already bounded). ~351-359 stays: the keep-alive limit.
   - `tests/uploads.rs` ~429: drop the sleep and its assert; the next PATCH claims the
     upload after the dropped one, and the final hash proves the bytes.
   - `tests/ingest.rs` ~859: wait for the dropped commits through the server's drain
     (`stop`, then read the library) or a serial-writer sentinel; say which and why.
   - `tests/purge.rs` ~152: the test writes the later item's `trashed_at` itself, one
     millisecond after the purge's `until`, as `ItemSpec` does for other items.
   - `tests/shutdown.rs` ~122-131: a test of the drain deadline; comment it.
6. **GNOME.** `src/application.rs` `one_core_is_made_at_a_time` (~975-990): the first
   maker waits at a `Barrier(2)` with the test, which asserts the slot's lock is held
   (`try_lock` is `WouldBlock`), starts the other three threads, releases a second
   barrier, and joins; one make, one `Some`. `server_process.rs`'s `ran_for < 30 s` is a
   hang bound on a killed child: leave it, commented.
7. **Docs.** `server.md` (ids, jobs clock, gate's waiting count, the test support's
   sentinel); `tooling.md` only if its table needs a server example.
8. **Proof.** Named tests, then the 20-run pinned loops.

## Decisions made here

Owner, 2026-12-11, through the question tool:

- The lint leaves this slice for its own track (decision 0058, pivot #209).
- Items get strictly increasing ids within a process from `items::create`, over an id
  source on the server state.
- `tests/purge.rs`'s trash race: the test sets `trashed_at` itself; `accounts::now()`
  stays as it is.

## State

Approved by the owner, 2026-12-11. Pivot #209 merged; `main` merged in (a9323ea).

Implemented 2026-12-11, plan steps 1-7 (commits on the track's branch): monotonic ids,
event sentinels, the gate's waiting count, the jobs runner's `Clock`, the rest of the
test waits, the GNOME barrier test, `server.md` and `data-model.md`. Departures from the
plan: `jobs::enqueue` keeps the system clock, so `Clock::manual()` starts an hour ahead
of it; `EventStream::next` skips sentinels left unread.

## Next step

Review fixes (independent review on the large model, 2026-12-11), to the implementer;
each one is not reviewed again. No new dependency: where a fix wants `poll!` or
`now_or_never`, use what the crate already has (`std::future::poll_fn`, a noop waker,
`tokio::task::yield_now`).

1. `src/events.rs` ~631, `a_stream_that_falls_too_far_behind_gets_a_reset_and_goes_on_live`:
   draining with `try_recv` bypasses `Subscription::next()`'s `sequence <= skip_through`
   arm (~352), which no test now reaches. Read through `next()` again and show nothing
   comes by polling it once, run unconstrained by tokio's coop budget
   (`tokio::task::unconstrained`), so it is Pending only when the queue is empty; put
   the expected id back as it was before the sentinel. Check that deleting that arm
   fails the test.
2. `src/events.rs` ~741, `stopping_ends_open_subscriptions_and_later_ones`: the waiter
   never parks before `stop()`, so the `stopping.wait_for` arm is untested. Poll the
   waiter's `next()` once (pending) before `stop()`, then await it to `None` under a
   hang bound. Check that replacing that arm with `pending()` fails the test.
3. `src/db/mod.rs` ~625, the close-waits test: release nothing from outside; inside the
   write closure, poll (deadline) until the close has begun (the readers' pool is
   closed, or another observable the close sets first), then finish the write and set
   the flag the close's future reads. (Closes the first point of #219.)
4. `src/jobs/tests.rs` ~681, `a_job_that_finishes_within_the_stop_deadline_completes`:
   the job awaits `context.stopping()` and then returns `Ok(())`, so it ends after the
   stop began; the stop's future reads that it finished.
5. Docs: `data-model.md` ~29 (an id's millisecond is when the item was made, "or a
   little later under a burst"); `server.md`'s test-support paragraph (the db wake tests
   read the wake at once, not a sentinel; name `Server::accepted()`); one sentence that
   the gate's count rises just before the waiter queues on the lock.
6. `network.rs` ~88-90, ~303: `Serving.connections` and its clone are `#[cfg(test)]`
   (no `allow(dead_code)`); `Tracked`'s count too if it is used only by tests.
   `Server::accepted` and `LocalListener::accepted` get `#[doc(hidden)]` and a doc line
   saying they are for tests.

Then the changed tests, the 20-run pinned loops for `events::tests`, `db::tests` and
`jobs::tests`, clippy (server and gnome) and fmt; report.
