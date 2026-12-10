# 0049: The Trash is emptied by a job, and removals wait at a gate that commits hold

- Date: 2026-12-09
- Status: Accepted

## Context

Planning `trash-purge`, three things needed deciding. A Trash of tens of thousands of
items deleted in one write would hold every other write (uploads, tagging) for seconds.
A blob found "already stored" by a commit, which will write the row naming it a moment
later, could be removed in between, leaving a row with no file
([server.md](../design/server.md#what-the-code-around-the-store-must-hold-to)). And the
reconcile job that finds leftovers was named in the design without saying what it checks
or when it runs.

## Decision

Owner's choices, 2026-12-09, each as recommended:

- `POST /api/trash/empty` enqueues a `purge` job and answers 202 with its ID. The job
  deletes the items trashed at or before the request's time, in batches of at most 500,
  each one write that also deletes the blob rows nothing refers to any more; their files
  and thumbnails are removed after it. Over deleting every trashed item in the request.
- An in-process gate on the blob store: a commit holds it shared from its first adopt
  until its write has committed; `purge` and `reconcile` hold it exclusively for each
  batch or folder, and `BlobStore::remove` takes the exclusive guard. Over checking in the
  commit's write that each file is still there, which would fail the commit and lose an
  upload whose file had already been dropped as a duplicate.
- `reconcile` removes files and thumbnails no row names and logs rows whose file is
  missing; it does not hash files. It runs when a server opens a library and every 24
  hours, never beside one queued or running, and has no endpoint.

## Consequences

- An emptied Trash drains over seconds, batch by batch, each announced; an item restored
  before its batch is reached is kept, and one trashed after the request is not purged.
- A commit can wait for one batch's removals; a batch waits for the commits that hold
  the gate. The gate lives in memory, which is enough only because one server has a
  library; a second process writing blobs would need another mechanism.
- A crash between a batch's write and its file removals leaves files no row names, which
  the next reconcile removes; nothing is left with a row and no file.
- Stored files are not verified against their hashes yet; that is its own job, later.
