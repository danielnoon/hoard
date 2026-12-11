# 0057: An item appears once its thumbnails are made

- Date: 2026-12-11
- Status: Accepted

## Context

Until now an item was in every grid, search and count as soon as its commit wrote it,
and its thumbnails followed from the `thumbnails` job. A tile asked for a thumbnail that
might not exist yet, got 404, and asked again when `items_changed` named the item.
[Decision 0048](0048-media-is-addressed-by-item-and-blob.md) says so in two places this
record replaces: a thumbnail "not made yet answers 404", and "`items_changed` says when
to ask again". The rest of 0048 stands: files and thumbnails are addressed by the item
and the blob, served as immutable, a grid item names its thumbnail's blob as `file`, the
grid does not say whether a thumbnail exists, and an item with none answers 404.

In the owner's run of the GNOME grid over 1,000 generated pictures (slice `gnome-grid`,
2026-12-11), most tiles stayed blank until a restart. The job announced each item and
the core's grid read it again, but the grid item was the same before and after the
thumbnail existed, so the app kept its earlier 404. Mending that would have given the
grid a thumbnail state to follow. The owner judged blank tiles appearing and filling in
later to be busy, and wanted the grid to know nothing of thumbnail generation.

Two ways were weighed: make the thumbnails inside the commit request, or keep them in
the jobs and hide the item until they have ended.

## Decision

The owner decided on 2026-12-11, choosing "hidden until ready" over thumbnails in the
commit, and settled the review's points the same day.

- An item is **processing** or **ready**. Every way of making a new item makes it
  processing; a commit that finds an item holding the file changes no item's state.
- It becomes ready when both its `probe` and its `thumbnails` jobs have ended
  (succeeded, found nothing to do, or failed after their attempts): whichever ends
  second sets it ready in the write that ends it. So nothing about a tile changes after
  it appears.
- A processing item is in no grid, search, count or suggestion count, and no
  `items_changed` names it. The first notice about it is the one that makes it ready,
  carrying the device that committed it. `GET /api/items/{id}`, its files and its
  thumbnails still answer it, with its state.
- At server open a sweep makes ready every processing item that has no queued or
  running `probe` or `thumbnails` job.
- The core's upload list keeps a file Processing from its commit until its item is
  ready, a file whose bytes a processing item already holds included. The progress bar
  counts bytes only; while it is full and files are still processing, the GNOME progress
  says "Finishing up…".
- Every item already in a library is ready.

## Consequences

- A grid needs no thumbnail state: every item it shows has its thumbnails, or none can be
  made, so a 404 is final and a tile shows its kind's icon. Nothing asks for a thumbnail
  again on a notice.
- "A new file is never out of sight" holds once it is ready: it appears in every place
  it belongs to at once, a second or so after its upload, and the upload progress covers
  the wait.
- Every list and count carries one more condition, and the places' partial indexes take
  it into theirs, so a grid's range and count stay on an index.
- An item stays out of sight while its jobs wait: behind a long queue, between retries
  (up to about an hour of backoff), or across a stop or a crash. A failed job still ends.
- Each item's own jobs end and announce it, so a second item sharing a blob whose
  thumbnails exist is announced too: issue #108's notice is delivered here.
- The job runner gains a way for a kind to write in the transaction that ends its job.
- Track `items-ready` builds it, server first (`items-ready`), then the core's upload
  list (`upload-waits-ready`). `gnome-grid` was parked for it, and the tracks whose code
  it touches start after it.
