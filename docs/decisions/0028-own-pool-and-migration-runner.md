# 0028: The database's pool and migration runner are Hoard's own code

- Date: 2026-12-08
- Status: Accepted

## Context

On 2026-12-06 `dependencies.md` named rusqlite for SQLite and rusqlite_migration 2.9.0
for migrations, and named no pool. The `database` slice, the first to use either, looked
again on 2026-12-08.

- rusqlite_migration, deadpool-sqlite (0.15.0), r2d2_sqlite (0.38.0) and tokio-rusqlite
  (0.10.0) each require one rusqlite minor version (`^0.43`). A rusqlite upgrade waits
  until every one of them has released for it; rusqlite released 0.41, 0.42 and 0.43
  between 2026-10-28 and 2026-11-15.
- rusqlite_migration refuses an empty list (`NoMigrationsDefined`), applies every
  pending migration in one transaction, brings the `log` crate and offers down
  migrations, which Hoard would not use. What Hoard needs of a runner is small: read
  `PRAGMA user_version`, apply each pending migration in a transaction with the bump,
  refuse a database newer than the binary, check foreign keys after each.
- The pool Hoard needs is narrower than a general pool: one writer whose closure gets an
  immediate transaction, and a fixed set of `query_only` readers, all run on tokio's
  blocking threads. deadpool-sqlite would be two pools, one of them sized 1, with the
  transaction and read-only handling still Hoard's own; r2d2 was last released in 2022.

## Decision

The writer, the readers and the migration runner are Hoard's own code in
`hoard_server::db`, on rusqlite with SQLite bundled (owner's choice, over
rusqlite_migration, refinery, deadpool-sqlite, r2d2_sqlite and tokio-rusqlite). Migrations
are numbered SQL files listed in order in the code. The change was folded into the
`database` slice's pull request rather than a documentation-only one first, since no
code, branch or issue used the earlier choice.

## Consequences

- Upgrading rusqlite waits for no other crate.
- A few hundred lines of concurrency and migration code are Hoard's to test and keep: a
  panic in a closure, a dropped caller, a failed commit, closing while work is in
  progress, and a table rebuild under foreign keys are its cases, not a library's.
- A migration that needs Rust as well as SQL needs the runner extended; none does yet.
