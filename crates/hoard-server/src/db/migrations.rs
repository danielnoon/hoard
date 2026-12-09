//! Numbered migrations and the runner that applies them (docs/design/server.md,
//! "Migrations").
//!
//! A migration is an SQL file in `crates/hoard-server/migrations/`, named
//! `NNNN-slug.sql` and listed in [`MIGRATIONS`] in order. The database's
//! `PRAGMA user_version` is the number of the last one applied.

use std::fmt;

use rusqlite::{Connection, TransactionBehavior};

/// One schema change.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    /// The file's name without `.sql`, such as `0001-library`.
    pub name: &'static str,
    pub sql: &'static str,
}

macro_rules! migration {
    ($name:literal) => {
        Migration {
            name: $name,
            sql: include_str!(concat!("../../migrations/", $name, ".sql")),
        }
    };
}

/// Every migration, in order: the one at index `i` takes the database to version `i + 1`.
/// A merged migration is never edited; a change is a new one at the end.
pub const MIGRATIONS: &[Migration] = &[migration!("0001-library")];

/// Applies every migration in `migrations` after the database's version, each in its own
/// transaction together with its new version.
pub fn migrate(
    connection: &mut Connection,
    migrations: &[Migration],
) -> Result<(), MigrationError> {
    let found = version(connection)?;
    let applied = usize::try_from(found)
        .ok()
        .filter(|&applied| applied <= migrations.len())
        .ok_or(MigrationError::TooNew {
            found,
            known: migrations.len(),
        })?;
    for (index, migration) in migrations.iter().enumerate().skip(applied) {
        let failed = |source| MigrationError::Failed {
            migration: migration.name,
            source,
        };
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(migration.sql).map_err(failed)?;
        if let Some(table) = foreign_key_violation(&tx)? {
            return Err(MigrationError::ForeignKeys {
                migration: migration.name,
                table,
            });
        }
        tx.pragma_update(None, "user_version", (index + 1) as i64)
            .map_err(failed)?;
        tx.commit().map_err(failed)?;
    }
    Ok(())
}

/// The first table with a row whose foreign key points at nothing, if any.
fn foreign_key_violation(connection: &Connection) -> rusqlite::Result<Option<String>> {
    let mut check = connection.prepare("PRAGMA foreign_key_check")?;
    let mut rows = check.query([])?;
    rows.next()?.map(|row| row.get(0)).transpose()
}

/// The database's schema version: the number of migrations applied to it.
pub fn version(connection: &Connection) -> rusqlite::Result<i64> {
    connection.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// Why the database could not be brought to the latest version.
#[derive(Debug)]
pub enum MigrationError {
    /// The database's version is one this server does not know: a newer Hoard wrote it.
    TooNew { found: i64, known: usize },
    /// A migration's SQL failed. The database is at the version before it.
    Failed {
        migration: &'static str,
        source: rusqlite::Error,
    },
    /// A migration left rows that break a foreign key. The database is at the version
    /// before it.
    ForeignKeys {
        migration: &'static str,
        table: String,
    },
    /// The database could not be read or written outside any one migration.
    Sqlite(rusqlite::Error),
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MigrationError::TooNew { found, known } => write!(
                f,
                "the database is at schema version {found} and this server knows versions \
                 up to {known}: it was written by a newer Hoard"
            ),
            MigrationError::Failed { migration, source } => {
                write!(f, "migration {migration} failed: {source}")
            }
            MigrationError::ForeignKeys { migration, table } => write!(
                f,
                "migration {migration} left rows in {table} that break a foreign key"
            ),
            MigrationError::Sqlite(source) => {
                write!(f, "could not migrate the database: {source}")
            }
        }
    }
}

impl std::error::Error for MigrationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            MigrationError::Failed { source, .. } | MigrationError::Sqlite(source) => Some(source),
            MigrationError::TooNew { .. } | MigrationError::ForeignKeys { .. } => None,
        }
    }
}

impl From<rusqlite::Error> for MigrationError {
    fn from(source: rusqlite::Error) -> Self {
        MigrationError::Sqlite(source)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    const CREATE_A: Migration = Migration {
        name: "0001-a",
        sql: "CREATE TABLE a (x INTEGER NOT NULL) STRICT;",
    };
    const CREATE_B: Migration = Migration {
        name: "0002-b",
        sql: "CREATE TABLE b (y INTEGER NOT NULL) STRICT; INSERT INTO b VALUES (1);",
    };

    fn tables(connection: &Connection) -> Vec<String> {
        let mut statement = connection
            .prepare(
                "SELECT name FROM pragma_table_list \
                 WHERE schema = 'main' AND name NOT LIKE 'sqlite_%' ORDER BY name",
            )
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_new_database_gets_every_migration_in_order() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &[CREATE_A, CREATE_B]).unwrap();
        assert_eq!(version(&connection).unwrap(), 2);
        assert_eq!(tables(&connection), ["a", "b"]);
    }

    #[test]
    fn an_empty_list_leaves_a_new_database_at_version_0() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &[]).unwrap();
        assert_eq!(version(&connection).unwrap(), 0);
    }

    #[test]
    fn only_the_pending_migrations_are_applied() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &[CREATE_A]).unwrap();
        // Running CREATE_A again would fail: its table exists.
        migrate(&mut connection, &[CREATE_A, CREATE_B]).unwrap();
        assert_eq!(version(&connection).unwrap(), 2);
        migrate(&mut connection, &[CREATE_A, CREATE_B]).unwrap();
        let rows: i64 = connection
            .query_row("SELECT count(*) FROM b", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn a_failing_migration_leaves_the_database_at_the_one_before_and_is_named() {
        let mut connection = Connection::open_in_memory().unwrap();
        let broken = Migration {
            name: "0002-broken",
            // The first statement succeeds; the second does not. Neither may remain.
            sql: "CREATE TABLE half (x INTEGER) STRICT; CREATE TABLE nonsense (",
        };
        let error = migrate(&mut connection, &[CREATE_A, broken]).unwrap_err();
        assert!(
            matches!(
                error,
                MigrationError::Failed {
                    migration: "0002-broken",
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(error.to_string().contains("0002-broken"), "{error}");
        assert_eq!(version(&connection).unwrap(), 1);
        assert_eq!(tables(&connection), ["a"]);
    }

    #[test]
    fn a_migration_that_breaks_a_foreign_key_fails() {
        let mut connection = Connection::open_in_memory().unwrap();
        // With enforcement off, as during a table rebuild, nothing stops the bad row;
        // the runner's check does.
        connection
            .pragma_update(None, "foreign_keys", false)
            .unwrap();
        let parent = Migration {
            name: "0001-parent",
            sql: "CREATE TABLE parent (id INTEGER PRIMARY KEY) STRICT;
                  CREATE TABLE child (
                      parent INTEGER NOT NULL REFERENCES parent (id) ON DELETE CASCADE
                  ) STRICT;",
        };
        let orphan = Migration {
            name: "0002-orphan",
            sql: "INSERT INTO child VALUES (7);",
        };
        let error = migrate(&mut connection, &[parent, orphan]).unwrap_err();
        assert!(
            matches!(
                &error,
                MigrationError::ForeignKeys { migration: "0002-orphan", table } if table == "child"
            ),
            "{error:?}"
        );
        assert_eq!(version(&connection).unwrap(), 1);
        let rows: i64 = connection
            .query_row("SELECT count(*) FROM child", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn a_database_from_a_newer_hoard_is_refused_untouched() {
        let mut connection = Connection::open_in_memory().unwrap();
        connection.pragma_update(None, "user_version", 5).unwrap();
        let error = migrate(&mut connection, &[CREATE_A]).unwrap_err();
        assert!(
            matches!(error, MigrationError::TooNew { found: 5, known: 1 }),
            "{error:?}"
        );
        assert!(error.to_string().contains("newer Hoard"), "{error}");
        assert_eq!(version(&connection).unwrap(), 5);
        assert!(tables(&connection).is_empty());
    }

    /// Two slices that each add the next migration in parallel both take the same
    /// number, in files of different names that git merges without a conflict. This
    /// fails until the second to merge renumbers its own.
    #[test]
    fn the_migration_files_are_numbered_from_1_without_gaps_and_all_listed() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut files: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        let listed: Vec<String> = MIGRATIONS
            .iter()
            .map(|migration| format!("{}.sql", migration.name))
            .collect();
        assert_eq!(
            files,
            listed,
            "the files in {} and MIGRATIONS differ",
            dir.display()
        );
        for (index, migration) in MIGRATIONS.iter().enumerate() {
            let (number, slug) = migration.name.split_at(5);
            assert_eq!(number, format!("{:04}-", index + 1), "{}", migration.name);
            assert!(
                !slug.is_empty()
                    && slug
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{} is not NNNN-slug in lowercase",
                migration.name
            );
        }
    }

    /// Ordinary tables not declared STRICT. Virtual tables, such as full-text search,
    /// and SQLite's own are not counted.
    fn loose_tables(connection: &Connection) -> Vec<String> {
        let mut statement = connection
            .prepare(
                "SELECT name FROM pragma_table_list \
                 WHERE schema = 'main' AND type = 'table' AND NOT strict \
                 AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn every_table_of_the_schema_is_strict() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        assert_eq!(version(&connection).unwrap(), MIGRATIONS.len() as i64);
        let loose = loose_tables(&connection);
        assert!(loose.is_empty(), "tables not declared STRICT: {loose:?}");
    }

    #[test]
    fn a_table_not_declared_strict_is_found() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE loose (x INTEGER);
                 CREATE TABLE tight (x INTEGER) STRICT;
                 CREATE VIRTUAL TABLE words USING fts5(body);",
            )
            .unwrap();
        assert_eq!(loose_tables(&connection), ["loose"]);
    }

    #[test]
    fn full_text_search_is_built_in() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE VIRTUAL TABLE t USING fts5(body);
                 INSERT INTO t VALUES ('a red fox');",
            )
            .unwrap();
        let hits: i64 = connection
            .query_row("SELECT count(*) FROM t WHERE t MATCH 'fox'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(hits, 1);
    }
}
