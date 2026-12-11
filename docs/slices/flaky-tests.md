# Slice: flaky-tests

- Track: backlog-flaky, milestone M2
- Design areas: [core.md](../design/core.md) (Bindings: `sharing()`), [tooling.md](../design/tooling.md) ("Tests and time"), [decision 0056](../decisions/0056-no-test-waits-a-fixed-time.md)
- Issues taken: #90, #97, #125, #138, #160
- Model: large. The hardest decision left to the implementer is the sharing view-model's
  fix: which reads of the switch are stale, across `set_sharing` and the watching task's
  resync, without losing a change the server really made.

## Goal

The five tests that failed under load pass reliably, each waiting for the state it checks
rather than for a time or an order the scheduler picks.

## Acceptance checks

- [x] **#90, #97:** a new test in `crates/hoard-core/tests/sharing.rs`,
  `a_read_of_the_switch_from_before_a_change_does_not_undo_it`, holds the resync's
  `GET /api/sharing` behind a gate until `set_sharing(true)` has returned, then lets it
  go; a code is then shown. It fails on the code before the fix, every run, and passes
  after it.
- [x] **#125, #138:** in `crates/hoard-core/src/events/tests.rs` no test can miss an
  update published before it subscribed: the scripted `Platform` holds its first open
  until the test has subscribed. A test shows it: with the gate left shut the
  subscriber's first update is `Connecting`, and nothing has been opened.
- [x] **#138:** `a_subscriber_that_falls_behind_gets_reset_the_state_then_what_is_held_and_live_events`
  has no `sleep` and no `Read::Pause`: it waits until the scripted body has been read
  through its 300 chunks, and the live event comes after a gate the test opens.
- [x] **#160:** `crates/hoard-server/tests/support/mod.rs`'s `TestServer::open` returns
  only after the start's reconcile job event (succeeded or failed) has been published on
  the hub, watched through a subscription made before the server runs. The row-count poll
  is gone.
- [x] **Holds under load:** each of the three test binaries below runs 50 times in a row,
  pinned to two cores, with no failure; the counts go in **State**:
  - `hoard-core`'s `sharing` test file;
  - `hoard-core`'s lib tests filtered to `events::`;
  - `hoard-server`'s `events` test file.
- [x] No fixed wait is added anywhere this slice touches (decision 0056).
- [x] `docs/design/core.md`'s sharing paragraph says that a read of the switch begun
  before or during a change of the switch does not undo it.
- [ ] CI's full check passes on the track's head.

## Out of scope

- The other fixed waits in these files:
  - `sharing.rs`'s `Tap.delay`, the expiries and the sleeps in the leaving tests;
  - `events/tests.rs` lines 301 (`longest_wait * 2`) and 484 (500 ms);
  - `quiet_for` in the server's events tests.

  They go to `waits-core-models`, `waits-core-runtime` and `waits-server`. The gate this
  slice adds to `sharing.rs`'s `Tap` is local; `waits-core-models` replaces it with the
  shared request gate it builds.
- Overlapping `set_sharing` calls, whose answers can land in either order (issue #81). The
  fix here orders a resync against a change of the switch, not two changes.
- `free_port()` in `sharing.rs` binds and drops a port that another process could take
  before the server binds it. Not seen failing; filed as an issue at close.
- Changing `EventStream`'s API so that a subscription exists before its task starts. The
  owner chose a hook in the test platform.

## Plan

### 0. Before any change: measure the flakes

On the branch as it is now, build each test binary once without running it:

- `cargo test -p hoard-core --test sharing --no-run`
- `cargo test -p hoard-core --lib --no-run`
- `cargo test -p hoard-server --test events --no-run`

Take each binary's path from cargo's `Executable` line. Run each 50 times in a row,
pinned to two cores, stopping at the first failure:

```bash
for i in $(seq 50); do taskset -c 0,1 <binary> [events::] -q >/dev/null 2>&1 || { echo "failed on run $i"; break; }; done
```

Add the `events::` filter for the lib binary only. Run one binary at a time, never two
loops at once, and no rebuild inside a loop. Write each binary's result in **State**,
whether it failed or not.

### 1. Sharing: a stale read of the switch does not undo a change (#90, #97)

**Cause.** In `crates/hoard-core/src/sharing/mod.rs`, `Inner::resync` (run at
`Connected` and at `Reset`) sends `GET /api/sharing` and writes `on` and `addresses` from
its answer. When that read was sent before `set_sharing(true)` changed the switch and is
answered after, it puts `on` back to false. `reconcile` then makes no code, and
`Recorder::code` fails with "no state with a ready code".

**Test first.** Add the regression test to `sharing.rs`:

- `Tap` gets an optional gate on `GET /api/sharing`: two `tokio::sync::Notify`s or a
  oneshot pair, "reached" and "release". The gate holds the first such request after its
  answer has come back from the server, so the answer still says off.
- The test, `a_read_of_the_switch_from_before_a_change_does_not_undo_it`:
  1. watches;
  2. waits on "reached" (the resync after `Connected`);
  3. calls `set_sharing(true)` and asserts the state it returns is on;
  4. releases the gate;
  5. waits with `recorder.code(SOON)` for a code, and asserts the last state is still on.

The test must fail before the fix. Check that it does, and say so in **State**.

**Fix.** Add a counter to `Data`, e.g. `switch: u64`. `set_sharing` bumps it under the
lock both when it marks `changing` and when it applies the answer, success or refusal.
`resync` reads the counter before it sends its read, and writes `on`, `addresses` and
`failure` only if the counter is unchanged when the answer arrives. Otherwise it drops
that part of the answer. The code half of `resync` is unchanged.

Put a short comment on the field. Bring `docs/design/core.md`'s sharing paragraph
(around "reads the switch again at each (re)connection") to the new behaviour, in one
clause.

### 2. Events: no update is published before the test subscribes (#125, #138)

**Cause.** `EventStream::start_with` spawns the task on the core's runtime, and the test
subscribes after. Under load the task opens, sets `Connected` and publishes before the
subscription exists. The subscriber's first update is then `Connected`, and events are
missed: #125's eighth update never comes, and #138's first update is `Connected`.

**Gate.**
- In `crates/hoard-core/src/events/tests.rs`, `Platform` gets a gate: `open()` waits on it
  before it records the request and answers.
- One helper does the starting, e.g.
  `fn started(platform: &Arc<Platform>, core: &Core) -> (EventStream, Subscription)`. It
  calls `start_with`, then `subscribe`, then opens the gate.
- Every test in the file that starts a stream on `Platform` uses the helper.
- `dropping_the_stream_closes_the_connection_to_the_server` uses `ScriptedServer` and
  only waits for `Connected`, so it stays as it is.

**Test for the gate.**
`a_subscriber_made_before_the_first_open_gets_every_update`:
- start on `Platform`, subscribe, and leave the gate shut;
- assert the first update is `Connecting` and `platform.requests()` is empty;
- open the gate, and see `Connected`.

**#138's test.**
- `ScriptedBody` gets a read counter or a `Notify` fired when the scripted reads run out
  to a given point.
- Replace `Read::Pause` with `Read::Gate(Arc<Gate>)`. It fires "reached" and waits for
  "release". If no test uses `Read::Pause` afterwards, remove it.
- The test, without the 300 ms sleep:
  1. waits for "reached", which means all 300 chunks have been read and published;
  2. reads `Reset`, `Connected` and the `CHANNEL_CAPACITY` held events;
  3. releases the gate;
  4. reads the live trash change.

The 5 s timeout in `next` stays: it is a failure bound.

### 3. Server: the start's reconcile is over before a test begins (#160)

**Cause.** The job runner deletes a succeeded job's row, then publishes `succeeded`, and
`Events::forward_jobs` then republishes it on the hub. `TestServer::open` polls until the
row is gone, so the event can still land on the stream the test opens next.

**Fix.** In `crates/hoard-server/tests/support/mod.rs`:
1. `serve` subscribes to the hub (`state.events.subscribe(None)`, the hub that
   `TestServer::hub` returns) after `with_events` and before spawning `server.run`. The
   runner and `forward_jobs` start only in `run` (`crates/hoard-server/src/lib.rs:232`),
   so the event cannot be missed.
2. `open` reads that subscription until a `ServerEvent::Job` of kind `reconcile` whose
   `happened` is succeeded or failed, within the existing 20 s bound.
3. The row-count poll goes.

Check whether any other helper of `TestServer` relies on the poll. `start_with`,
`sharing` and `with_events` all go through `open`.

### 4. Holds under load

Run step 0's three loops again on the fixed code: 50 runs each, pinned to two cores, one
loop at a time. Write the counts in **State**.

### 5. Format and lint

`cargo fmt --all`, then `cargo clippy -p hoard-core --tests` and
`cargo clippy -p hoard-server --tests`. No workspace-wide run (decision 0054).

### 6. Review fixes (replan, 2026-12-10)

The Fable review of `bc055c4` found the items below. The owner agreed to item c, which
lies outside the files above, on 2026-12-10.

**a. Defect: a dropped read of the switch is never taken again.**
- `Inner::resync` drops the switch half of its answer when the counter moved, and does
  not read again.
- When the overlapping `set_sharing` fails with anything but `PortInUse` (a transport
  error, say), or its future is dropped, nothing writes `on`. A real server state can then
  be lost until the next reconnection.
- Fix: when the counter moved, `resync` reads the switch again, until it gets an answer
  that no change overlapped, then applies it.
- Test, with gates only:
  1. Start a server whose switch is already on (`Harness::start`, network listener open).
  2. Hold the resync's `GET /api/sharing` at the gate, with its answer (on).
  3. Make `Tap` fail the next `PUT /api/sharing` with `HttpError::Connect`, and call
     `set_sharing(false)`; it returns a `Failed` failure.
  4. Release the gate.
  5. The view comes to on, and a code is shown.

  The test fails before the fix.

**b. Hardening:**
- `resync`'s doc comment says that any overlapped read is dropped. A read begun and
  answered inside one change is applied and then overwritten. Word it as the field's
  comment does.
- Add a test for a read begun during a change and answered after it, if gates alone can
  arrange that order, for instance by holding the `PUT` at a gate. If they cannot,
  say so in **State**.

**c. Replan (owner): the hub can miss a job's first events.**
- In `crates/hoard-server/src/lib.rs:231-232`, `jobs.start()` spawns the scheduler
  before `events.forward_jobs(jobs.subscribe())` subscribes to its broadcast.
- A job that finishes in that gap (the start's reconcile, on a multi-threaded runtime)
  never reaches the hub, and `TestServer::open` would then fail after 20 s.
- Fix in `crates/hoard-server/src/jobs/runner.rs` and `lib.rs`, the smallest change: the
  receiver that `forward_jobs` reads is made before the scheduler is spawned. Possible
  ways: `start` hands back a first receiver, or `forward_jobs` is wired before the spawn.
- Add a test that a job enqueued before the start, which finishes at once, has its
  `Succeeded` forwarded. Say whether it fails before the fix. A race this narrow may not
  show reliably, and that is acceptable if it is stated.
- If `docs/design/server.md` describes this wiring, bring it to the new state.

**Dropped findings:**
- `a_subscriber_made_before_the_first_open_gets_every_update` can pass without the gate,
  whenever the task has not yet run. It shows the gate's behaviour as the plan words it.
- `Tap.read_gate` holds the first `GET /api/sharing` from any caller. Today only
  `resync` sends one, and `waits-core-models` replaces this gate with the shared one.

Then run the three loops of step 4 again: 50 runs each, pinned to two cores. Write the
counts in **State**.

## Decisions made here

Owner, 2026-12-10, through the question tool:
- Sharing (#90, #97): fix the model, not just the tests, with a gated regression test.
- Server (#160): the test support waits for the reconcile's job event on the hub.
- Events (#125, #138): the owner asked for a hook, not a fixed wait, and for a rule
  against fixed waits. The rule became [decision 0056](../decisions/0056-no-test-waits-a-fixed-time.md)
  (pivot, PR #184), and the track grew three slices. The hook here is a gate in the
  scripted platform.
- Proof: a gated red test for each race, then 50 runs of each test binary pinned to two
  cores with `taskset`. The same loops run first on the code before the fix.

## State

Approved by the owner, 2026-12-10.

Built, 2026-12-10, by the implementer: steps 0 to 5 done; CI's full check is the
orchestrator's.

**Before the fix** (step 0, `taskset -c 0,1`, 50 runs, stop at the first failure):
- `hoard-core` `sharing`: failed on run 1, `a_use_of_the_code_being_replaced_is_still_named`
  with "no state with a ready code" (#90/#97's symptom).
- `hoard-core` lib `events::`: failed on run 18,
  `the_stream_resumes_after_the_body_ends_and_after_it_is_lost`, "an update arrives:
  Elapsed" (#125).
- `hoard-server` `events`: 50/50 passed (#160 not reproduced here).

**Red test:** `a_read_of_the_switch_from_before_a_change_does_not_undo_it` failed 3 runs
out of 3 before the fix ("no state with a ready code"), and passes after it.

**After the fix** (step 4, same loops):
- `hoard-core` `sharing`: 50/50 passed.
- `hoard-core` lib `events::`: 50/50 passed.
- `hoard-server` `events`: 50/50 passed.

**Finish (orchestrator, 2026-12-10):**
- Step 1: the checks, read against the diff and the implementer's loop counts. #160's fix is
  shown by reading only: it never failed here.
- Step 3: scope holds. Six files changed, all named by the plan.
- Step 4: the `core.md` sharing paragraph matches the code. No decision record; 0056 covers
  the rule.
- Step 2: CI on `bc055c4` is running.
- Step 5: the Fable review ran on `bc055c4`. Its findings are plan step 6, sent to the
  implementer. Those fixes are not reviewed again.

**Step 6 (implementer, 2026-12-10):** a, b and c built (`815a0e9`).
- a: `resync` reads the switch again until an answer no change overlapped.
  `a_read_of_the_switch_a_failed_change_overlapped_is_taken_again` failed before the fix
  ("no state with a ready code") and passes after it.
- b: the doc comment says a read begun before or during a change does not undo it and is
  read again. `a_read_of_the_switch_begun_during_a_change_does_not_undo_it` holds the
  stream's open and the `PUT` at gates. It passes on the counter of step 1, and fails
  with the counter's check disabled.
- c: `Runner::subscribe` gives a receiver made before the start; `Server::run` subscribes
  the forwarder before `jobs.start()`. `every_event_of_a_job_that_runs_at_the_start_reaches_the_hub`
  in `hoard-server/tests/jobs.rs` passed 200/200 with the old wiring as well: the race
  is too narrow to show. `docs/design/server.md` follows.

**After step 6** (rebuilt on `6cbb35c`, `taskset -c 0,1`, 50 runs, one loop at a time,
`TMPDIR` on `/var/tmp` because `/tmp` hit its disk quota; the disk's fsync makes the
server-backed loops slower than step 4's):
- `hoard-core` `sharing`: 50/50 passed (1255 s).
- `hoard-core` lib `events::`: 50/50 passed (45 s).
- `hoard-server` `events`: 50/50 passed (1049 s).

## Next step

Orchestrator: push, read CI's full check on the head, and close the slice.
