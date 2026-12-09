# Slice: database

- Milestone: M1
- Design areas: [server.md](../design/server.md) (Library directory, Database access,
  Building on the server), [dependencies.md](../design/dependencies.md)
- Model: large, set by the pool's concurrency and transaction semantics, which every
  later server slice builds on. Run on: Opus 5.5 (large is Opus under decision 0027, in
  an open pull request on 2026-12-08)

## Goal

`hoard-server` opens its library's SQLite database in WAL mode at start, applies the
numbered migrations, and gives the rest of the server one writer and a pool of readers,
with the conventions every later slice's schema and queries follow written down.

## Acceptance checks

Each is a test in `cargo xtask check` unless it says otherwise.

- [x] Starting a server on a new library creates `hoard.db` in it, migrated to the
  latest version, with one `library` row holding a 32-character hex ID and a creation
  time in milliseconds; the start log line names the library's ID.
- [x] Every connection is in WAL mode with `synchronous` FULL, foreign keys on and a busy
  timeout; readers are `query_only`, so a write on a reader is an error.
- [x] A read runs while a write transaction is open and sees the state before it.
- [x] Concurrent writes never interleave: 50 concurrent read-modify-write increments of
  one counter end at 50.
- [x] A write whose closure returns an error leaves nothing behind; one that returns
  `Ok` is committed.
- [x] A panic inside a read or a write reaches the caller as a panic, and the
  connection is usable afterwards.
- [x] The migration runner applies only pending migrations, in order, each in its own
  transaction with the version bump; a failing migration leaves the database at the
  version before it and its error names the migration; a foreign-key violation left by
  a migration fails it.
- [x] A database whose version is newer than the server knows is refused: the binary
  exits non-zero and says the library was written by a newer Hoard.
- [x] The migration files are numbered 1 to n with no gap or duplicate, and every file
  is in the runner's list and every list entry is a file.
- [x] Every table in the migrated schema is STRICT.
- [x] FTS5 is available in the bundled SQLite.
- [x] After a clean stop no `hoard.db-wal` file remains (every connection was closed
  before the library's lock was released).
- [x] `ApiFailure` can be built from a database error: status 500, code `internal`, a
  message that does not carry the cause, and the cause logged.
- [ ] `cargo xtask check --for-main` passes; `cargo deny` accepts the new crates.

## Out of scope

- Any table but `library`: `jobs`, `blob-store`, `auth-principals` add theirs.
- Exposing the library's ID over HTTP: `pairing` decides what server-info reports.
- A layer that turns a panicking handler into a 500: it needs tower-http, and the first
  handler that can panic inside the server adds it.
- Copying the database before migrating it: export is the backup.
- Down migrations: the database is never moved to an older version.

## Plan

1. Documents first (the pivot, folded into this pull request by the owner's choice):
   decision record 0028 for the own pool and migration runner; `dependencies.md` rows
   and ruled-out entries; `server.md`'s Library directory, Database access and a new
   "Adding to the schema" part of Building on the server.
2. Add `rusqlite` 0.43.0 with `bundled` to `hoard-server`; `cargo deny` passes.
3. `db::migrations`, test-first: `Migration { number, name, sql }`, the runner over
   `PRAGMA user_version`, and `MIGRATIONS` built with `include_str!` from
   `crates/hoard-server/migrations/NNNN-slug.sql`. Tests with test-only lists, plus the
   numbering and STRICT tests over the real list.
4. `0001-library.sql`: the one-row `library` table, filled by the migration with
   `lower(hex(randomblob(16)))` and `unixepoch('subsec')` in milliseconds.
5. `db::Database`, test-first: open the writer, set its pragmas, migrate, open the
   readers (`available_parallelism` clamped to 2..=8) with `query_only`. `read(f)` and
   `write(f)` are async and run `f` on tokio's blocking threads; `write` gives `f` an
   IMMEDIATE transaction, committed on `Ok` and rolled back on `Err`; `f`'s error type
   is the caller's, from `rusqlite::Error`. Panics are resumed in the caller. A write
   that has started finishes even if its caller is dropped.
6. `library::identity(&Connection)` reads the row; `Server::open` opens the database
   between the lock and the socket (`StartError::Database`), logs the ID, and holds the
   database so it closes before the lock is released.
7. `api::router(AppState)`, with `AppState { database }`; `From<db::Error>` for
   `ApiFailure`.
8. Binary test for the too-new database; stop test for the WAL file.
9. `cargo xtask check --for-main`, then `finish-slice`.

## Decisions made here

All the owner's, 2026-12-08, recorded in the files named:

- rusqlite 0.43.0 with SQLite bundled, over sqlx 0.9.1 and the system's SQLite
  (dependencies.md).
- The pool is Hoard's own code, over deadpool-sqlite 0.15.0, r2d2_sqlite 0.38.0 and
  tokio-rusqlite 0.10.0 (dependencies.md, decision 0028).
- The migration runner is Hoard's own, over rusqlite_migration 2.9.0, the earlier
  choice, and refinery 0.10.0 (dependencies.md, decision 0028).
- The pivot from rusqlite_migration lands in this pull request, not a docs-only one
  first. Sweep: the old choice was one row of dependencies.md; no code, branch, open
  pull request or issue used it.
- `synchronous` FULL: a committed write survives power loss (server.md).
- Times are INTEGER milliseconds since the Unix epoch, UTC; every table is STRICT
  (server.md).
- Migration 0001 creates a one-row `library` table with a random ID and the creation
  time, over starting with no table (server.md).
- The router takes an `AppState` holding the database now (server.md).

## State

Steps 1 to 8 done and committed: documents, the runner and migration 0001, `Database`,
the server wiring, `AppState`, the error conversion, the binary tests. All of
`hoard-server`'s tests pass. `Server::open` became async to read the library's
identity through `Database::read` and to migrate on a blocking thread.

## Next step

Run `cargo xtask check --for-main` and use `finish-slice`.
