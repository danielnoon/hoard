# Slice: server-jobs-and-store

- Track: `backlog-server`, milestone M3
- Design areas: [server.md](../design/server.md): "Command line", "Blob store", "Jobs", "The commit"
- Issues taken: #197, #264, #265
- Model: large; what is left to get right is concurrency: the order of a stop, a write
  being retried and tasks being cut, and what is held across each await

## Goal

A job whose finishing write keeps failing ends for this run, hashing a large file no
longer holds the blob store's gate, and no step a job began is still running when the
database closes.

## Acceptance checks

- [x] #197: a job whose work succeeded and whose finishing write fails is not run again
  while the write is retried; when a later try succeeds, its row, its ending and its
  notice are as if the first had (a test in `jobs::tests`).
- [x] #197: a job whose finishing write fails five times is left marked running, its
  slot is free for the next job of its kind, and a stop queues it again with the attempt
  refunded (a test in `jobs::tests`).
- [x] #197: a stop while a finishing write waits for its next try returns without that
  wait (a test in `jobs::tests`, on a manual clock that never moves).
- [x] #264: with a `Removal` held, a commit of an upload that cannot be hashed is
  answered, so the hashing comes before the pin (a test in `tests/ingest.rs`: a second
  hard link to the upload's file makes hashing refuse it).
- [x] #264: `convert` hashes its staged file before it takes the pin (read in the code).
- [x] #265: a stop whose deadline passes while a job's step waits returns only after the
  step has finished, when it finishes within the grace (a test in `jobs::tests`).
- [x] #265: a step still running after the grace is cut before the stop returns (a test
  in `jobs::tests`, with a short grace).
- [x] `purge`, `reconcile` and `probe` spawn no task of their own: each uses
  `Context::step` (`grep -n 'tokio::spawn'` in the three files finds only tests).
- [x] server.md says all of this.

## Out of scope

- A `blobs/` directory mounted as a filesystem of its own still copies the file under
  the pin: a new issue, filed at the close.
- The bytes a `BlobWriter` stores under a pin (a converted picture, a cover): bounded
  and small.
- Moving the existing retry tests to the manual clock: `server-tests` (#219).
- Listing, retrying or pruning failed jobs: #41.
- What recovery does with a job cut off by a crash at its last attempt: unchanged.

## Plan

1. **The finishing write is retried by itself** (`jobs/runner.rs`, `finish`).
   Work out `happened` and `ends` once, as now. Then try the write (`record` and, for an
   ending, `kind.ended`) up to `ENDING_TRIES: u32 = 5` times. After failed try `n`, log a
   warning and wait `retry_delay(kind.first_retry, n)` on the runner's `Clock`, or until
   the server is stopping, whichever is first. Once it is stopping there is one more try
   at once and no wait. When the tries are used, log the error as now and return with the
   row still `running` and nothing published: the drain (`requeue_interrupted`) or the
   next start's recovery queues it. The same loop serves every outcome (a retry's or a
   requeue's write too); it replaces the branch that writes `Retrying` for a failed
   ending. `finish` takes the stop receiver in place of the `stopping` bool.
   The job's kind keeps its slot meanwhile, since the job's task has not ended.
   Update the docs of `finish` and of `Job::ended`.
   Tests: replace
   `an_ending_whose_write_fails_leaves_the_job_to_be_retried_whatever_its_attempts` by
   those of the first three checks, with the existing `Ending` kind and `ENDS` (a freed
   slot is seen by the next `Ending` job running).
2. **A step a job began is tracked** (`jobs/mod.rs`, `jobs/runner.rs`).
   `Context::step<T, F>(&self, step: F) -> Result<T, Failure>` (async) where `F:
   Future<Output = Result<T, Failure>> + Send + 'static`: runs `step` in a task of its
   own, so that a job dropped at the stop deadline still finishes it; a panic resumes in
   the caller; a cut or cancelled step is `Failure::stopped()`. The task holds a guard
   of a count the scheduler can wait on (`api::InFlight` is the pattern) and selects
   between the step and a "cut" signal; the step's future is dropped before the guard.
   `Scheduler::drain`, after its loop and before `requeue_interrupted`, waits for the
   count to be 0 for at most `STEP_GRACE: Duration` = 3 s; past it, it logs a warning,
   sends the cut and waits for 0. A `#[cfg(test)]` `Runner::with_grace` sets another, as
   `with_clock` does the clock. `Context::for_test` gets a count and signal of its own.
   A cut lands at an await: a database write already begun commits (`Database::close`
   waits for it) and one file operation already on a blocking thread finishes.
   `purge`'s batches, `reconcile`'s `in_a_task` (removed) and `probe`'s two spawns use
   it. `Jobs::stop`'s docs name the grace. In `hoard-gnome`'s `supervisor.rs` only the
   comment on `QUIT_DEADLINE` changes: ten seconds, and three more for a job's step.
3. **Hash before the pin** (`blobs.rs`).
   `BlobStore::hash(&self, path: &Path) -> Result<Hashed, Error>`: the checks `adopt`
   makes now (a regular file, one name), then `sync_all`, then the hash; it moves
   nothing and leaves the file's mode alone. `Hashed` holds the path, the `Stored` and
   the file's permissions, all private.
   `BlobStore::place(&self, hashed: Hashed) -> Result<Stored, Error>`: read-only, sync
   (cheap by now), move, sync the folder, falling back to the copy as now; a failure
   restores the mode as now. Its doc: called under the store's `Pin`, which is held
   until the row naming the blob is written. `adopt` stays as the two in a row.
   - `api::items::run`: after the second `verify` and before the pin, hash every upload
     whose row has no `blob_id`, in order; a failure is handled as a failed adopt is now
     (`forget` when the file is gone, `internal`). Under the pin, `place` each, with
     `set_blob` straight after, as now.
   - `convert.rs`: hash a staged file before the pin, place it under it.

   Tests: `tests/blobs.rs` for `hash` moving nothing and `place` storing; the ingest test
   of the acceptance check. The existing adopt and commit tests keep passing unchanged.
4. **Documents**: server.md, the sections above. "Finishing", "Stopping", "Adopting",
   "The commit" steps 3 and 4 and the `purge`, `reconcile`, `probe` and `convert`
   entries; the `serve` row of the command line says up to ten seconds and up to three
   more for a job's step. "Adding a job kind" names `Context::step`.

## Decisions made here

Owner, 2026-12-28, written into server.md, "Jobs":

- A finishing write that fails is retried alone, five tries; then the job ends for this
  run and the next start runs it again. No item is refused for it.
- A step begun has three seconds past the stop deadline, then is cut.

## State

Approved by the owner, 2026-12-28. Built: 49c1c197, 573c7aa3, f4870f8c.
Orchestrator: acceptance checks read against the tests and code, scope and documents
compared (steps 1, 3 and 4 of finish-slice done; no decision record needed). CI on
f4870f8c is run 52406369153. The review is running on that commit.

Not verified: `convert` hashing before the pin has no test; no timing with a large file;
the production grace of 3 s is not exercised.

The review's six points are fixed in the commit that wrote this line.

## Next step

The round of fixes from the review below is built; the orchestrator checks it and closes:

1. The grace is counted from the stop's deadline, not from when the last job was written
   down: `timeout_at(deadline + grace)` in `drain`. Test it if it can be shown without a
   fixed wait; else say so in the report.
2. `Jobs::stop`'s doc and server.md, "Stopping", say what a cut leaves: one database write
   or one call already on a blocking thread, which may be the thumbnails of a whole batch.
   `Jobs::stop` claims this of steps only: a dropped job's own blocking call is not
   waited for.
3. `Job::ended`'s doc and server.md, "Finishing": the job runs again after the next stop
   or start, unless the server crashes first while the job was at its last attempt; then
   recovery fails it and the ready sweep refuses its item (#395).
4. `finish`: the time recorded for the ending is read at each try; `Retrying.at` stays.
5. `not_stored` logs "could not be hashed or moved into the blob store".
6. Tests: on a manual clock, a failed finishing write is not tried again before its delay
   (a sentinel, as the backoff test does); a retry's own write that fails is tried again
   (a trigger on `jobs` can fail it); a panic in a step resumes in the job, which is
   retried; a step begun after a cut is `Failure::stopped`; an upload whose file vanishes
   between hashing and placing is answered `internal` and its row is gone (hold a
   `Removal`, wait for `waiting().pins == 1`, delete the file, drop the removal).
