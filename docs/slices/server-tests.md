# Slice: server-tests

- Track: `backlog-server`, milestone M3
- Design areas: [server.md](../design/server.md): "Jobs" ("What a job is given", "The clock")
- Issues taken: #219, #273, #304
- Model: medium; the tests follow patterns that exist, and the one piece of production code carries two names from the runner to the probe

## Goal

The server's job, probe and close tests show what they claim without waiting on real
retry delays, and a probe that fails for good is seen from the runner to the API.

## Acceptance checks

- [ ] #273: a real `Probe` run by the server's runner with no `ffprobe` to run fails for
  good: the item is refused, `item_refused` with `not_convertible` and the committing
  device reaches an event stream, and `GET /api/items/{id}` answers 410
  `not_convertible` (a test in `tests/probe.rs`).
- [ ] #273: a sound with an embedded cover, probed with no `ffmpeg` to run, becomes ready
  with its metadata and without a cover (a test in `tests/probe.rs`).
- [ ] #219: in `jobs/tests.rs` every test in which an attempt fails and is retried runs on
  `Clock::manual()`, advanced to the `at` its `Retrying` event names.
- [ ] #219: `closing_waits_for_the_write_in_progress_...` in `db/mod.rs` fails when
  `close` does not queue for the writer: shown once by breaking `close` locally.
- [ ] #219: a commit whose request is dropped once its work has begun still makes its item
  (a test in `tests/ingest.rs`).
- [ ] #304: every paused-clock test in `connections.rs` uses `Transport::Memory`, since
  commit c7ab87d8 (the orchestrator reads it).
- [ ] server.md says where a job gets its programs' names.

## Out of scope

- The same seam for `convert` and `thumbnails`, and for `probe::ffprobe` as they call it.
- Setting the programs from the command line or a file.
- The finishing-write tests of `server-jobs-and-store`: they have no event to read a due
  time from, and those not on the manual clock stay on the 40 ms delays.

## Plan

1. **The programs** (`probe.rs`, `jobs/mod.rs`, `jobs/runner.rs`, `lib.rs`).
   `probe::Programs { pub ffprobe: &'static str, pub ffmpeg: &'static str }`, `Clone,
   Copy, Debug`, whose `Default` is the two names on the `PATH` (today's constants).
   `Runner` holds one, `Runner::with_programs(self, Programs) -> Runner` replaces it as
   `with_events` does the hub, `Context::programs()` gives it to a job.
   `Server::with_programs`, `#[doc(hidden)]`, "For tests", beside `with_events`. The probe
   uses them in `read_file`, `tile_grid` and `save_cover`; `probe::ffprobe(path)`, which
   `convert` and `thumbnails` call, keeps the default.
   `tests/support`: a `TestServer::with_programs(programs)` beside `with_events`.
   A missing program is a name no `PATH` has (`hoard-no-such-program`), as
   `convert/tests.rs` does, so the tests run on Windows too.
2. **The two probe tests** of #273, with `upload`, `commit`, `sound_with_cover` and
   `has_cover` in `tests/probe.rs`; the event read as `refused` there does.
3. **Retries on the manual clock** (`jobs/tests.rs`): a helper beside `events_until` that,
   at each `Retrying { at }` of the job, advances the clock to `at` and goes on. Use it in
   each test whose script has a `Step::Retry`, a panic or a `StoppedAnyway` that is
   retried. `Clock::waiters` (from `server-jobs-and-store`) tells when something waits on it.
4. **The close test** (`db/mod.rs`): the test's write holds the writer until a channel lets
   it go. With it held, poll `database.close()` once (pending: it is in the writer's
   queue, which is fair), then poll a second write once, so that it queues behind the
   close; let the first write go; await all three. The first write's change is there after
   a reopen, and the second write's error says "closed": had the close not queued for the
   writer, the second write would have committed. No flag and no poll loop is left.
5. **The dropped commit** (`tests/ingest.rs`): hold a `Removal`, send the commit in a task
   and wait for `waiting().pins == 1`, abort the task, see `in_flight.count() == 1`, drop
   the removal, wait for `in_flight.wait_empty()`, and find the one item and no upload; as
   `a_delete_whose_request_is_dropped_still_finishes` in `tests/purge.rs` does. In
   `a_commit_whose_request_is_dropped_leaves_no_row_without_its_file` only the comment
   changes, where it says the drain does not wait for these tasks: it does since #218.
6. **server.md**: "What a job is given" names `programs()`; "Adding a job kind" step 5
   names `with_programs`.

## Decisions made here

None beyond the plan.

## State

Approved by the owner, 2026-12-28. Every step of the plan is built and `cargo test -p
hoard-server`, its clippy and `cargo fmt` pass (2026-12-28). The close test was seen to
fail with `close` taking the writer by `try_lock`. Every paused-clock test in
`connections.rs` uses `Transport::Memory`. `a_retry_whose_own_write_fails_...` retries an
attempt and stays on the 40 ms delays, as a finishing-write test ("Out of scope").

Reviewed on the large model, 2026-12-28: four small points, listed below, no defect in
the server's behaviour.

## Next step

The implementer fixes these, then the slice closes. The fixes are not reviewed again.

1. `tests/purge.rs`, `until_done` and the "purge started" loop: panic when the hub ends
   (`None`), as `notices` in the same file does. #219's later comment asks for it and the
   plan missed it.
2. `jobs/tests.rs`, `a_retry_whose_own_write_fails_is_written_down_by_a_later_try`: put it
   on the manual clock (`start_with_clock`, `next_try_waits`, advance by
   `Plain::FIRST_RETRY`, then `events_until_retried`), so that the check's "every test"
   holds.
3. `with_programs` and `programs()` promise more than they do: only `probe` reads them.
   Say so in the comments of `lib.rs`, `jobs/runner.rs`, `jobs/mod.rs` and
   `tests/support/mod.rs`, and in server.md's "Adding a job kind" step 5 (a kind has to
   take its names from `Context::programs()`, which only `probe` does so far).
4. `without_ffprobe_a_new_item_is_refused_as_not_convertible`: also assert the one `probe`
   job is `failed` after one attempt.
