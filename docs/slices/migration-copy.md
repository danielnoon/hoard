# Slice: migration-copy

- Track: flatpak-channel, milestone M2
- Design areas: [server.md](../design/server.md#migrations)
- Issues taken: none
- Model: medium. The hardest decision left is where in `Database::open_with` the copy
  and the prune sit so that a failure of either leaves the database as it was.

## Goal

A server that finds pending migrations on a database that already holds a library
writes a complete copy of the database into the library first, and neither migrates nor
starts when it cannot
([decision 0100](../decisions/0100-the-server-copies-the-database-before-it-migrates.md)).

## Acceptance checks

Each is a test in `hoard-server` (`cargo test -p hoard-server db::`, and the named test
in `lib.rs`), unless it says otherwise.

- [ ] Opening a database at version 1 with two migrations known leaves
  `backups/hoard-0001.db` beside it: a SQLite database whose `user_version` is 1, which
  holds the rows the database held and none of what the second migration made.
- [ ] Opening a new library (no database file, version 0) makes no copy and no
  `backups/` folder.
- [ ] Opening a database with nothing pending makes no copy.
- [ ] Opening a database written by a newer Hoard, or one with a negative version,
  makes no copy and fails as it does today.
- [ ] When the copy cannot be written (`backups` exists as a file), the open fails with
  the new error, the database's version is unchanged and no migration ran.
- [ ] A migration that fails leaves the copy made before it, and nothing is pruned.
- [ ] After a successful migration three copies remain: the one just made, whatever its
  version, and the two others of the highest versions; a
  file in `backups/` that is not a copy's name is left alone, and so is a leftover
  temporary file's removal failing.
- [ ] No temporary file is left in `backups/` after a successful copy or a failed one; a copy for the
  same version made by an earlier run is replaced.
- [ ] `StartError::failure` gives the "cannot write the library" failure (exit status
  4) for the new error when its cause is one `not_writable` already recognises, and the
  general failure otherwise.
- [ ] `cargo clippy -p hoard-server --all-targets` and `cargo fmt --all --check` pass.
- [ ] [server.md](../design/server.md#migrations) describes the copy as built, lists
  `backups/` in the library's layout, and gives the steps that put a copy back.

## Out of scope

- Copying the blob store, thumbnails or uploads: decision 0100.
- A command, an API call or a button that puts a copy back: by hand, as server.md says.
- Scheduled backups, or a backup against a lost disk: the owner's own copy.
- Telling a client that a copy was made, or showing copies anywhere.
- Any change to CI or the Flatpak: `flatpak-remote`.

## Plan

1. New module `crates/hoard-server/src/db/copies.rs`, declared in `db/mod.rs`, private
   to the crate:
   - `pub(crate) const KEPT: usize = 3;`
   - `pub(crate) fn folder(database: &Path) -> PathBuf`: `backups` beside the database
     file.
   - `pub(crate) fn write(connection: &Connection, database: &Path, version: i64) ->
     Result<PathBuf, CopyError>`: makes the folder with mode 0700 (as `derivatives/` is
     made in `thumbnails`), removes a leftover `hoard-<NNNN>.db.tmp`, runs `VACUUM INTO`
     that temporary path (bind the path as a parameter), opens the result's file and
     `sync_all`s it, renames it to `hoard-<NNNN>.db` (`NNNN` is the version, zero-padded
     to four digits) and syncs the folder. `VACUUM INTO` refuses an existing target,
     hence the removal.
   - `pub(crate) fn prune(database: &Path, kept: usize) -> io::Result<()>`: lists the
     folder, takes the names that match `hoard-<digits>.db` exactly, sorts by the
     number and removes all but the `kept` highest. Other names are not touched.
   - `pub(crate) enum CopyError { Io(io::Error), Sqlite(rusqlite::Error) }` with
     `Display` and `Error`, written like `MigrationError`.
2. `Database::open_with` (`db/mod.rs`), after `configure` and before
   `migrations::migrate`: read `migrations::version(&writer)`; when it is at least 1
   and less than `migrations.len()`, call `copies::write`. A failure returns the new
   `OpenError::Copy { path, source: CopyError }`. After `migrate` succeeds, and only
   when a copy was written, call `copies::prune`; a prune that fails is logged with the
   crate's logging as other non-fatal failures are and does not fail the open. A
   version outside that range is left to `migrate`, which refuses it as today.
3. `OpenError::Copy` gets its `Display` and `source` arms beside the others.
   `StartError::failure` in `lib.rs` maps it: the cause through `not_writable` as the
   `OpenError::Sqlite` and `blobs::OpenError` arms do. Follow the tests around
   `lib.rs:600-710` for the test.
4. Tests, written first, in `db/mod.rs`'s test module with `open_with` and short
   migration lists of their own, as the existing migration tests there do, and
   `Scratch` for the folder. One test per acceptance check above.
5. `docs/design/server.md`: the Migrations bullet that says "Designed on 2026-12-24 and
   not built" already holds the folder, the names, the count and `VACUUM INTO` (the
   owner's choices below): reword it to the present, name `db::copies`, and add the
   put-back steps: quit the app or stop the server; in the library's folder move
   `hoard.db`, `hoard.db-wal` and `hoard.db-shm` away; copy `backups/hoard-<NNNN>.db` to
   `hoard.db`; start a Hoard that knows version `NNNN` or later, which migrates it
   again after copying it. Add `backups/` to the library's layout list near the top of
   the file and to the row for `hoard_server::db` in the table of modules. In the
   `serve` row of the commands table, add the copy to what opening does.

## Decisions made here

- Copies go to `backups/` in the library, named `hoard-<NNNN>.db` for the version the
  database was at; the three newest are kept; a copy is made with `VACUUM INTO` under a
  temporary name and renamed when complete (owner, 2026-12-24). Written into
  [server.md](../design/server.md#migrations).
- The copy just made is never the one removed; it counts among the three (owner,
  2026-12-24, after the review: a library put back to an old version and used again
  would lose the only copy of that use).

## State

Built: `db::copies`, the call in `Database::open_with`, `OpenError::Copy`, its exit
status, the tests and server.md. `cargo test -p hoard-server` and clippy pass.

Review run once, 2026-12-24 (Opus). Open findings are under Next step. Acceptance
tests seen passing by the orchestrator; scope holds.

## Next step

The implementer fixes, test-first, in the files the slice already changed:

1. `copies::write`: on any failure after the temporary file may exist, remove
   `hoard-<NNNN>.db.tmp` and its `-journal`, best effort, and return the first error. A
   full disk left a partial copy that held all the free space. Also remove a leftover
   `-journal` with the leftover `.tmp` before copying. Test that a failed copy leaves
   neither.
2. `copies::prune` takes the copy just made and never removes it; it counts among
   `KEPT`. Test with three copies of higher versions there: the one just made and the
   two highest stay.
3. server.md, Migrations: the prune rule; that a file whose item was deleted for good
   (the Trash emptied, or one item deleted) after the copy was made is gone at once and
   is not held, so its row comes back without its file; that putting a copy back also
   undoes changes to users and devices, so one removed since has access again. The same
   exception where the Jobs section says "a database restored from an older backup loses
   no file for 30 days".
4. decision 0100: the same exception where it says a database put back "loses no file",
   and the rule for the copy just made.

Then the orchestrator: CI on the pushed head, close out. To file: a copy counts against
the GNOME app's five-minute start limit (`ANSWER_DEADLINE`).
