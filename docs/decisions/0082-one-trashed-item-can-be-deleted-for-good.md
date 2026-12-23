# 0082: One trashed item can be deleted for good, by an admin, in the request itself

- Date: 2026-12-22
- Status: Accepted

## Context

The Trash had two actions: Restore on an item, and Empty, which an admin asks for and a
`purge` job carries out over everything trashed up to that moment
([decision 0049](0049-the-trash-is-emptied-by-a-job-behind-a-gate.md)). The server's
design said so in as many words: deleting one item for good was not offered.

Pulling the Trash into M2 on GNOME
([decision 0081](0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md)), the owner was
asked on 2026-12-22 what "delete for good" should mean there. With Empty alone, getting
rid of one thing means emptying everything else in the Trash with it, or restoring the
rest first.

## Decision

Owner's choices, 2026-12-22.

- One item in the Trash can be deleted for good, as well as the whole Trash emptied.
  Over Empty alone, which was recommended as needing no server work.
- It needs `empty_trash`, the capability Empty needs, which only an admin has:
  everything that destroys files stays with the admin, and what an editor trashes can
  always be restored. Over `triage`, which editors have.
- Only an item that is in the Trash can be deleted, so deleting for good is always two
  steps. Over deleting from anywhere.
- `DELETE /api/items/{id}` does it in the request: one write, behind the blob store's
  gate, with the files nothing else refers to removed before it answers. Over a `purge`
  job for the one item, which the app would have to follow for a single small delete.

## Consequences

- A second path deletes items and blobs. It shares the `purge` job's code for one
  batch, so the gate, the cascade, the blob rows and the notices are written once; a
  slice that changes one path checks the other.
- The request holds the gate while it removes files, as a batch does, so a commit can
  wait for it. It is one item's files, not 500 items'.
- An item whose file cannot be removed is gone from the database all the same; the
  file is left for `reconcile`, as after a crashed batch.
- The slice is sized large: it deletes files, and races commits and the `purge` job.
- Decision 0049 stands: emptying is still the job it describes.
