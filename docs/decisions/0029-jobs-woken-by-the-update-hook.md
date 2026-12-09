# 0029: The job runner is woken by commits that inserted a job

- Date: 2026-12-08
- Status: Accepted

## Context

A job is enqueued inside the caller's transaction ([server.md](../design/server.md#jobs)),
so the runner cannot be told at the moment of the insert: the job does not exist for
anyone else until the transaction commits, and never does if it rolls back. Something
has to wake the runner after the commit. The `jobs` slice put three ways to the owner on
2026-12-08:

- Every commit wakes the runner, which then reads whether anything is due. Generic, with
  nothing for callers to do; one small read per burst of writes. This was the
  recommendation.
- Only commits that inserted into `jobs` wake it, noted by SQLite's update hook on the
  writer (rusqlite's `hooks` feature, which adds no crate).
- Callers wake it after their write returns, with a poll every few seconds to catch a
  forgotten call.

## Decision

Only commits that inserted into `jobs` wake the runner (owner's choice, over the
recommendation). The database module stays generic: `Database::inserts(table)` returns a
notification woken after each committed write that inserted into that table, and the
runner subscribes to `jobs`.

## Consequences

- Callers do nothing beyond `jobs::enqueue`, and the runner reads the queue only when a
  job may have been added, a job finished, or one is due.
- The writer carries an update hook for every write. The tables a write inserted into
  are noted and forgotten at the start of the next write, so a rollback wakes nobody.
- The hook does not fire for `WITHOUT ROWID` tables, and an `INSERT OR REPLACE` that
  replaces a row reports an insert. An insert undone by rolling back to a savepoint, in
  a write that then commits, still wakes subscribers, who find nothing new. None of
  this matters for `jobs`; another table that subscribes has to keep it in mind.
- `event-stream`, which also needs to hear of changes, can subscribe to the tables it
  cares about the same way.
