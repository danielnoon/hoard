# 0074: Reconcile holds what no row names for 30 days instead of deleting it

- Date: 2026-12-17
- Status: Accepted

## Context

The `reconcile` job (`trash-purge`, 2026-12-09) runs when a library opens and daily, and
removed every file in `blobs/` that no `blobs` row named. That is right for what a failed
commit or a cut-off purge leaves behind. But if someone restores `hoard.db` from an older
backup beside a newer `blobs/`, the first start deletes every file added since the
backup, with no confirmation (issue #122). The design says a library moves through
export, not by copying its directory, but restoring only the database is a plausible
mistake.

The options were: keep files with no row for a grace period by their modified time (no
help against an old backup), move them to a holding folder, or refuse to remove more than
a share of the store without an admin's word (which needs an admin action that does not
exist yet, and which leaves a large purge's leftovers in place for good).

## Decision

Reconcile moves a stored file that no row names into `blobs/held/` and stamps its
modified time with the move. Each run deletes held files more than 30 days old
(`blobs::HELD_FOR`). When a row names a blob whose file is missing but held, reconcile
moves it back. Thumbnails with no row are still deleted, since they can be made again
(owner, 2026-12-17, over refusing a mass removal, and over both).

## Consequences

A database restored by mistake loses nothing for 30 days. Putting the newer database back
and starting the server again restores the files without anyone having to act. What a
failed commit or a cut-off purge leaves behind takes disk space for 30 days before it is
gone. Nothing lists or empties `held/` from the API; a later need for that is an issue of
its own.
