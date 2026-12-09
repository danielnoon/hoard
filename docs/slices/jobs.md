# Slice: jobs

- Milestone: M1
- Design areas: [server.md](../design/server.md#jobs), [dependencies.md](../design/dependencies.md#server)
- Model: large; the hardest decision is the runner's correctness under crashes, stops and concurrent claims. Run on: Opus.

## Goal

The server has a `jobs` table whose rows are enqueued in the caller's transaction and
worked by async tasks, with retries, published progress and recovery after a crash,
behind a seam that later slices add job kinds to.

## Acceptance checks

- [x] Migration `0002-jobs` adds a `STRICT` `jobs` table; the migration tests pass.
- [x] A job enqueued in a write that commits runs with no further call from the caller;
      one enqueued in a write that rolls back leaves no row and never runs (tests).
- [x] A job that succeeds leaves no row, and a subscriber receives its started, progress
      and succeeded events in order (test).
- [x] A retryable failure is retried after 1×, 2×, 4×… the kind's first delay, and the
      job is `failed` with its last error once its attempts are used; a permanent
      failure is `failed` at once; a panic in a job is a retryable failure and the
      runner keeps working (tests).
- [x] No more jobs of a kind run at once than its limit, while another kind's jobs still
      run (test).
- [x] Crash: a job running when the runner is dropped without being stopped runs again
      at the next start with that attempt counted; one interrupted as many times as its
      attempts is `failed` (tests that drop the runner mid-job).
- [x] Clean stop: a running job that finishes within the deadline completes; one still
      running at the deadline, or that gives up with `Failure::stopped`, is back in the
      queue with its attempt refunded (tests). `Server::run` stops the jobs before it
      closes the database.
- [x] A queued job of a kind no one registered is `failed`, not left waiting (test).
- [x] A write that inserts into a table wakes that table's subscribers only after it
      commits, and a rolled-back one wakes nobody (tests in `db`).
- [x] `server.md` describes the jobs as built and how a slice adds a kind;
      `dependencies.md` records rusqlite's `hooks` feature.
- [x] `cargo xtask check` passes.

## Out of scope

- Every job kind. Probe, metadata, derivatives, purge, reconcile, import and export
  arrive with their slices; this one registers none, and tests use kinds of their own.
- Reporting jobs to clients: `event-stream` subscribes to the events this slice
  publishes. No HTTP endpoint lists, retries or dismisses jobs; a later slice that
  shows failed jobs adds them.
- Coalescing a job with one already queued (one reconcile at a time):
  `trash-purge`, the first to need it, adds it.
- Priorities and a cap across kinds: added when two heavy kinds compete.
- Finishing a job and its last write in one transaction: kinds are idempotent instead.

## Plan

1. `db`: turn on rusqlite's `hooks` feature (no new crate). The writer's update hook
   notes the tables a write inserts into; after the commit, `Database::write` wakes the
   subscribers of those tables (`Database::inserts(table) -> Arc<Notify>`). Cleared at
   the start of every write, so a rollback wakes nobody. Tests first.
2. Migration `0002-jobs`:
   `jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT, payload TEXT CHECK
   json_valid, state TEXT CHECK IN ('queued','running','failed'), attempts INTEGER,
   run_at INTEGER, enqueued_at INTEGER, failed_at INTEGER, last_error TEXT) STRICT`,
   with a partial index on `(run_at, id) WHERE state = 'queued'`. `AUTOINCREMENT`, so
   an ID a subscriber has seen is never reused once its row is deleted.
3. `hoard_server::jobs`, test-first:
   - `trait Job: Serialize + DeserializeOwned + Send + 'static` with `KIND`,
     `CONCURRENCY` (1), `MAX_ATTEMPTS` (5), `FIRST_RETRY` (10 s) and
     `run(self, Context) -> impl Future<Output = Result<(), Failure>> + Send`.
   - `jobs::enqueue(tx, &job) -> Result<JobId, db::Error>`, taking the caller's
     `&Transaction`.
   - `Failure::retry(msg)`, `Failure::permanent(msg)`, `Failure::stopped()`.
   - `Context`: the job's ID and attempt, the `Database`, `progress(done, total)`,
     `stopping()` and `is_stopping()`.
   - `Kinds`, the registry, and `jobs::kinds()`, the one list (empty here), like
     `MIGRATIONS` and `api::routes()`.
   - `Jobs::start(database, kinds)`: recovery (a `running` row is from a crash, since
     the library's lock admits one server: requeued with the attempt counted, or
     `failed` when its attempts are used), then one scheduler task that claims due jobs
     per kind up to its limit in one write (`attempts + 1`, `running`), fails queued
     jobs of unregistered kinds, spawns each job, and sleeps until the next due time,
     an insert into `jobs`, a finished job or the stop.
   - A finished job: success deletes the row; a retryable failure or panic requeues at
     now + first × 2^(attempt − 1), capped at one hour, or fails it once attempts are
     used; a permanent failure fails it.
   - `Jobs::subscribe() -> broadcast::Receiver<Event>`: `Started`, `Progress`,
     `Succeeded`, `Retrying`, `Failed`, `Requeued` (stopped), each with ID and kind.
   - `Jobs::stop(deadline)`: no more claims; running jobs see `stopping()`; those not
     done by the deadline are dropped; dropped and `stopped` jobs are requeued with the
     attempt refunded. Dropping `Jobs` without `stop` aborts its tasks and writes
     nothing, as a crash would.
4. `Server`: `open` runs recovery; `run` starts the jobs and, on shutdown, stops them
   within the drain deadline alongside the HTTP drain, before `database.close()`.
5. Docs: `server.md`'s Jobs section as built, "Adding a job kind" under Building on the
   server, the code layout table; `dependencies.md`'s Jobs and SQLite rows.
6. `cargo xtask check`, then `finish-slice`.

## Decisions made here

Owner's choices, 2026-12-08, written into [server.md](../design/server.md#jobs):

- A job that succeeds is deleted; one that runs out of attempts stays as `failed` with
  its last error. Nothing prunes failed jobs yet.
- Progress lives in memory and is published to subscribers; it is not stored.
- A job cut off by a crash is retried and the attempt counts; a clean stop refunds it.
- Retries are exponential per kind: retryable or permanent, 10 s doubling to an hour,
  5 attempts by default; a panic is retryable.
- Each kind has its own concurrency limit (default 1), with no cap across kinds.
- Workers are woken by commits that inserted into `jobs`, through SQLite's update hook
  (rusqlite's `hooks` feature), over every commit and over callers waking them.

## State

Built and documented. `cargo xtask check` passed before the review. The independent
review (Fable) found no high-severity defect; fixed from it: jobs of unregistered kinds
were not failed while every kind was full (now checked on every wake, with a test); jobs
claimed as a stop arrived were started (now left for the drain to requeue); jobs dropped
at the deadline are now dropped through their own task and awaited, so their requeue and
event are written by the job's task; a test of `Failure::stopped` outside a stop; 1 ms
slack in the retry timing test; doc wording.

## Next step

Rerun `cargo xtask check`, then close out (roadmap, delete this file, `--for-main`) and open the pull request.
