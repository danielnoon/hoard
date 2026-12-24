# 0100: The server copies the database before it migrates

- Date: 2026-12-24
- Status: Accepted

## Context

Migrations only go forward: a database never returns to an older version, and a server
refuses one written by a newer Hoard. Until now a new build reached a library only when
somebody installed it by hand. With the Flatpak remote
([decision 0099](0099-ci-publishes-the-flatpak-to-a-signed-remote.md)) an install
updates itself, and the next start migrates the library unattended. Nothing in Hoard
kept a copy of a database, and the album migration merged on 2026-12-24 had run on no
real library.

## Decision

Before the server applies pending migrations to a database that already holds a
library, it writes a copy of the database into the library, named for the version the
database was at, and migrates only when the copy is complete. A copy it cannot write
stops the server as a library it cannot write does. It keeps the newest few copies and
removes older ones (owner's choice, 2026-12-24, over recording that nothing protects a
library and over a design slice for backups first). The copy just made is never the one
removed, and counts among those kept whatever its version (owner's choice, 2026-12-24):
a library put back to an old version and used again would otherwise lose the only copy
of that use.

Only the database is copied. The files in the blob store are not: a migration does not
touch them, and reconcile holds a file no row names for 30 days
([decision 0074](0074-reconcile-holds-what-no-row-names.md)), so a database put back
before then loses no file, except the files of items deleted for good (the Trash
emptied, or one item deleted) after the copy was made: those are gone at once and are
not held, so their rows come back without them.

Putting a copy back is done by hand, with the server stopped, and is written down
where the migrations are ([server.md](../design/server.md#migrations)). No app offers
it.

## Consequences

- Every library is covered, on any platform and however it is updated, not only the
  owner's Flatpak.
- A copy is as large as the database, and a library keeps several. The slice that
  builds it settles how many and their names.
- A copy is of the moment before the migration: what was added after it is lost when
  the copy is put back, except the files, for 30 days; what was deleted for good after
  it comes back as rows without files.
- A copy older than the installed Hoard is migrated again when it is put back; going
  back to an older Hoard also needs the older build, which the remote's `stable` branch
  no longer offers once it has moved.
- This is not a backup against a lost disk. That is still the owner's own copy of the
  library's folder.
