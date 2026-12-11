# 0057: An item appears once its thumbnails are made

- Date: 2026-12-11
- Status: Accepted

## Context

Until now an item was in every grid, search and count as soon as its commit wrote it,
and its thumbnails followed from the `thumbnails` job. A tile asked for a thumbnail that
might not exist yet, got 404, and asked again when `items_changed` named the item
([decision 0048](0048-media-is-addressed-by-item-and-blob.md)'s consequences).

In the owner's run of the GNOME grid over 1,000 generated pictures (slice `gnome-grid`,
2026-12-11), most tiles stayed blank until a restart. The job announced each item and
the core's grid read it again, but the grid item was the same before and after the
thumbnail existed, so the app kept its earlier 404. Mending that would have given the
grid a thumbnail state to follow. The owner judged blank tiles appearing and filling in
later to be busy, and wanted the grid to know nothing of thumbnail generation.

Two ways were weighed: make the thumbnails inside the commit request, or keep them in
the job and hide the item until the job has ended.

## Decision

The owner decided on 2026-12-11, choosing "hidden until ready" over thumbnails in the
commit.

- An item is **processing** or **ready**. A commit that makes a new item makes it
  processing; a commit that finds an item holding the file changes no item's state.
- The `thumbnails` job is enqueued by the commit as before. When it ends, whether it made
  the thumbnails, found nothing to make or none possible, or failed after its attempts,
  the write that ends it sets the item ready, and `items_changed` announces it with the
  device that committed the item.
- A processing item is in no grid, search, count or suggestion count.
  `GET /api/items/{id}`, its files and its thumbnails still answer it, with its state.
- The core's upload list keeps a new item's file Processing until the item is ready,
  learnt from the event stream; the GNOME upload progress counts a file as done then.
- Every item that was in the library before is ready.

## Consequences

- A grid needs no thumbnail state: every item it shows has its thumbnails, or none can be
  made, so a 404 means none, and a tile shows its kind's icon. Nothing asks for a
  thumbnail again on a notice.
- "A new file is never out of sight" holds once its thumbnail is made: a new file
  appears in every place it belongs to at once, a second or so after its upload, and the
  upload progress covers the wait.
- Every list and count carries one more condition, and the places' partial indexes take
  it into theirs, so a grid's range and count stay on an index.
- An item stays out of sight while its job waits: behind a long queue, between retries
  (up to about an hour of backoff), or across a stop or a crash. A failed job still ends
  it ready.
- Each item's own job ends and announces it, so a second item sharing a blob whose
  thumbnails exist is announced too (issue #108's notice).
- The job runner gains a way for a kind to write in the transaction that ends its job.
- Slice `items-ready` builds it before `gnome-adding`; `gnome-grid` was parked for it.
