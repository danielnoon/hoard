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
pub const MIGRATIONS: &[Migration] = &[
    migration!("0001-library"),
    migration!("0002-jobs"),
    migration!("0003-users-and-devices"),
    migration!("0004-pairing-codes"),
    migration!("0005-uploads"),
    migration!("0006-items"),
    migration!("0007-grid-indexes"),
    migration!("0008-tags"),
    migration!("0009-collections"),
    migration!("0010-fields"),
    migration!("0011-search"),
    migration!("0012-items-processing"),
    migration!("0013-names-normalized"),
    migration!("0014-item-text-key"),
    migration!("0015-uploads-blob"),
    migration!("0016-item-source"),
    migration!("0017-four-kinds"),
    migration!("0018-refused-items"),
    migration!("0019-originals"),
    migration!("0020-item-album"),
    migration!("0021-dates-in-range"),
    migration!("0022-owner-sees-sensitive"),
    migration!("0023-purge-items"),
    migration!("0024-page-thumbnails"),
    migration!("0025-refused-pages"),
    migration!("0026-pending-pages"),
];

/// Applies every migration in `migrations` after the database's version, each in its own
/// transaction together with its new version.
///
/// Foreign keys are not enforced while a migration runs, so that rebuilding a table does
/// not cascade into the tables that refer to it; `PRAGMA foreign_key_check` after each
/// one fails it instead. Enforcement is left as it was found.
pub fn migrate(
    connection: &mut Connection,
    migrations: &[Migration],
) -> Result<(), MigrationError> {
    // Some migrations call them.
    super::add_functions(connection)?;
    let found = version(connection)?;
    let applied = match usize::try_from(found) {
        Ok(applied) if applied <= migrations.len() => applied,
        Ok(_) => {
            return Err(MigrationError::TooNew {
                found,
                known: migrations.len(),
            });
        }
        Err(_) => return Err(MigrationError::Unknown { found }),
    };
    if applied == migrations.len() {
        return Ok(());
    }
    // The pragma has no effect inside a transaction, so it is set around them.
    let enforced: bool = connection.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    connection.pragma_update(None, "foreign_keys", false)?;
    let result = migrations
        .iter()
        .enumerate()
        .skip(applied)
        .try_for_each(|(index, migration)| apply(connection, migration, index + 1));
    let restored = connection.pragma_update(None, "foreign_keys", enforced);
    result?;
    Ok(restored?)
}

/// Applies one migration and sets the database's version to `version`, or nothing.
fn apply(
    connection: &mut Connection,
    migration: &Migration,
    version: usize,
) -> Result<(), MigrationError> {
    let failed = |source| MigrationError::Failed {
        migration: migration.name,
        source,
    };
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(failed)?;
    tx.execute_batch(migration.sql).map_err(failed)?;
    if let Some(table) = foreign_key_violation(&tx).map_err(failed)? {
        return Err(MigrationError::ForeignKeys {
            migration: migration.name,
            table,
        });
    }
    tx.pragma_update(None, "user_version", version as i64)
        .map_err(failed)?;
    tx.commit().map_err(failed)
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
    /// The database's version is negative, which no Hoard writes.
    Unknown { found: i64 },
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
            MigrationError::Unknown { found } => write!(
                f,
                "the database is at schema version {found}, which no Hoard writes"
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
            MigrationError::TooNew { .. }
            | MigrationError::Unknown { .. }
            | MigrationError::ForeignKeys { .. } => None,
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

    const PARENT_AND_CHILD: Migration = Migration {
        name: "0001-parent",
        sql: "CREATE TABLE parent (id INTEGER PRIMARY KEY) STRICT;
              CREATE TABLE child (
                  parent INTEGER NOT NULL REFERENCES parent (id) ON DELETE CASCADE
              ) STRICT;
              INSERT INTO parent VALUES (1);
              INSERT INTO child VALUES (1);",
    };

    /// A connection as the server's writer is: foreign keys enforced.
    fn enforcing() -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .pragma_update(None, "foreign_keys", true)
            .unwrap();
        connection
    }

    fn enforced(connection: &Connection) -> bool {
        connection
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))
            .unwrap()
    }

    fn children(connection: &Connection) -> i64 {
        connection
            .query_row("SELECT count(*) FROM child", [], |row| row.get(0))
            .unwrap()
    }

    /// Changing a table's constraints means rebuilding it. With foreign keys enforced,
    /// dropping the old table would delete its children through `ON DELETE CASCADE`,
    /// and no check afterwards could see it.
    #[test]
    fn a_table_rebuild_keeps_the_rows_that_refer_to_it() {
        let mut connection = enforcing();
        let rebuild = Migration {
            name: "0002-rebuild-parent",
            sql: "CREATE TABLE parent_new (id INTEGER PRIMARY KEY CHECK (id > 0)) STRICT;
                  INSERT INTO parent_new SELECT id FROM parent;
                  DROP TABLE parent;
                  ALTER TABLE parent_new RENAME TO parent;",
        };
        migrate(&mut connection, &[PARENT_AND_CHILD, rebuild]).unwrap();
        assert_eq!(children(&connection), 1);
        assert!(enforced(&connection), "foreign keys were left off");
    }

    #[test]
    fn a_migration_that_breaks_a_foreign_key_fails() {
        let mut connection = enforcing();
        let orphan = Migration {
            name: "0002-orphan",
            sql: "INSERT INTO child VALUES (7);",
        };
        let error = migrate(&mut connection, &[PARENT_AND_CHILD, orphan]).unwrap_err();
        assert!(
            matches!(
                &error,
                MigrationError::ForeignKeys { migration: "0002-orphan", table } if table == "child"
            ),
            "{error:?}"
        );
        assert!(error.to_string().contains("0002-orphan"), "{error}");
        assert_eq!(version(&connection).unwrap(), 1);
        assert_eq!(children(&connection), 1);
        assert!(enforced(&connection), "foreign keys were left off");
    }

    #[test]
    fn a_negative_version_is_not_mistaken_for_a_newer_hoard() {
        let mut connection = Connection::open_in_memory().unwrap();
        connection.pragma_update(None, "user_version", -3).unwrap();
        let error = migrate(&mut connection, &[CREATE_A]).unwrap_err();
        assert!(
            matches!(error, MigrationError::Unknown { found: -3 }),
            "{error:?}"
        );
        assert!(!error.to_string().contains("newer"), "{error}");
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

    /// Two tracks that each add the next migration in parallel both take the same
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

    /// Migration 0012 leaves every item already in a library ready.
    #[test]
    fn an_item_made_before_processing_existed_is_ready() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0012-items-processing")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        connection
            .execute(
                "INSERT INTO items (id, added_at, changed_at) VALUES (zeroblob(16), 1, 1)",
                [],
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        let processing: i64 = connection
            .query_row("SELECT processing FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(processing, 0);
    }

    /// Migration 0025 keeps the pages there as they are, and never gives an ID again.
    #[test]
    fn the_pages_already_there_keep_their_ids_and_a_gone_ones_is_never_given_again() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0025-refused-pages")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        let blob = format!("b3:{}", "0".repeat(64));
        connection
            .execute_batch(&format!(
                "INSERT INTO items (id, added_at, changed_at) VALUES (zeroblob(16), 1, 1);
                 INSERT INTO blobs (id, size) VALUES ('{blob}', 1);
                 INSERT INTO pages (id, item_id, position)
                 VALUES (4, zeroblob(16), 1), (9, zeroblob(16), 0);
                 INSERT INTO versions (page_id, blob_id, is_default, kind, added_at)
                 VALUES (4, '{blob}', 1, 'image', 1), (9, '{blob}', 1, 'image', 1);"
            ))
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        connection
            .pragma_update(None, "foreign_keys", true)
            .unwrap();
        let pages = |connection: &Connection| -> Vec<(i64, i64)> {
            connection
                .prepare("SELECT id, position FROM pages ORDER BY id")
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(pages(&connection), [(4, 1), (9, 0)]);
        // The highest goes, its version with it, and the next page gets one above it.
        connection
            .execute("DELETE FROM pages WHERE id = 9", [])
            .unwrap();
        let versions: i64 = connection
            .query_row("SELECT count(*) FROM versions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(versions, 1);
        connection
            .execute(
                "INSERT INTO pages (item_id, position) VALUES (zeroblob(16), 2)",
                [],
            )
            .unwrap();
        assert_eq!(pages(&connection), [(4, 1), (10, 2)]);
    }

    /// Migration 0024 queues the thumbnails of every ready item of more than one page,
    /// in the Trash or out of it, and of no other.
    #[test]
    fn the_items_of_several_pages_already_there_get_their_thumbnails_queued() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0024-page-thumbnails")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        // The ID's first byte, how many pages, whether processing, whether trashed.
        for (n, pages, processing, trashed) in [
            (0xa1_u8, 3, 0, None),
            (0xb2, 2, 0, Some(5)),
            (0xc3, 1, 0, None),
            (0xd4, 2, 1, None),
        ] {
            let mut id = [0_u8; 16];
            id[0] = n;
            id[15] = 0x0f;
            connection
                .execute(
                    "INSERT INTO items (id, added_at, changed_at, processing, trashed_at) \
                     VALUES (?1, 1, 1, ?2, ?3)",
                    rusqlite::params![id, processing, trashed],
                )
                .unwrap();
            for position in 0..pages {
                connection
                    .execute(
                        "INSERT INTO pages (item_id, position) VALUES (?1, ?2)",
                        rusqlite::params![id, position],
                    )
                    .unwrap();
            }
        }
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        migrate(&mut connection, MIGRATIONS).unwrap();

        let mut statement = connection
            .prepare("SELECT kind, payload, state, run_at, enqueued_at FROM jobs ORDER BY payload")
            .unwrap();
        let jobs: Vec<(String, String, String, i64, i64)> = statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut items = Vec::new();
        for (kind, payload, state, run_at, enqueued_at) in jobs {
            assert_eq!(kind, "thumbnails");
            assert_eq!(state, "queued");
            // SQLite's clock and this one may differ by a millisecond.
            assert!(run_at >= started - 1000, "{run_at} {started}");
            assert_eq!(run_at, enqueued_at);
            let job: crate::thumbnails::MakeThumbnails = serde_json::from_str(&payload).unwrap();
            assert_eq!(job.device, None);
            items.push(job.item.to_string());
        }
        assert_eq!(
            items,
            [
                "a1000000-0000-0000-0000-00000000000f",
                "b2000000-0000-0000-0000-00000000000f",
            ]
        );
    }

    /// Migration 0016 renames `source_url` to `source`, keeping each item's value.
    #[test]
    fn an_items_source_url_is_kept_as_its_source() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0016-item-source")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        connection
            .execute(
                "INSERT INTO items (id, source_url, added_at, changed_at) \
                 VALUES (zeroblob(16), 'https://example.org/a', 1, 1)",
                [],
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        let source: String = connection
            .query_row("SELECT source FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(source, "https://example.org/a");
    }

    /// Migration 0017 deletes each item with a version of kind `other`, with the blob
    /// rows only it named, keeps every other item and a blob it shares, and narrows the
    /// kind's `CHECK` to the four media kinds.
    #[test]
    fn items_of_kind_other_are_deleted_with_the_blobs_only_they_name() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0017-four-kinds")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        let blob = |seed: &str| crate::blobs::BlobId::of(seed.as_bytes()).to_string();
        let (only, shared, ordinary, attached) = (
            blob("only"),
            blob("shared"),
            blob("ordinary"),
            blob("attached"),
        );
        for id in [&only, &shared, &ordinary, &attached] {
            connection
                .execute("INSERT INTO blobs (id, size) VALUES (?1, 1)", [id])
                .unwrap();
        }
        // Item 1 has a version of kind `other` beside an image sharing a blob with item 2,
        // an attachment, a tag, a collection membership and a field value.
        connection
            .execute_batch(
                "INSERT INTO items (id, title, added_at, changed_at)
                     VALUES (x'01000000000000000000000000000000', 'odd', 1, 1),
                            (x'02000000000000000000000000000000', 'sharer', 1, 1),
                            (x'03000000000000000000000000000000', 'plain', 1, 1);
                 INSERT INTO pages (id, item_id, position)
                     VALUES (1, x'01000000000000000000000000000000', 0),
                            (2, x'01000000000000000000000000000000', 1),
                            (3, x'02000000000000000000000000000000', 0),
                            (4, x'03000000000000000000000000000000', 0);
                 INSERT INTO tags (id, created_at) VALUES (1, 0);
                 INSERT INTO item_tags (tag_id, item_id, added_at)
                     VALUES (1, x'01000000000000000000000000000000', 0);
                 INSERT INTO collections (id, name, folded, position, smart, created_at)
                     VALUES (1, 'C', 'c', 0, 0, 0);
                 INSERT INTO collection_items (collection_id, item_id, position, added_at)
                     VALUES (1, x'01000000000000000000000000000000', 0, 0);
                 INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                     VALUES (1, 'note', 'note', 'Note', 'note', 'text', 0);
                 INSERT INTO item_fields (item_id, field_id, text_value)
                     VALUES (x'01000000000000000000000000000000', 1, 'odd note');",
            )
            .unwrap();
        for (page, blob, kind) in [
            (1, &only, "other"),
            (2, &shared, "image"),
            (3, &shared, "image"),
            (4, &ordinary, "video"),
        ] {
            connection
                .execute(
                    "INSERT INTO versions (page_id, blob_id, is_default, kind, added_at) \
                     VALUES (?1, ?2, 1, ?3, 1)",
                    rusqlite::params![page, blob, kind],
                )
                .unwrap();
        }
        connection
            .execute(
                "INSERT INTO attachments (item_id, role, blob_id, added_at) \
                 VALUES (x'01000000000000000000000000000000', 'notes', ?1, 1)",
                [&attached],
            )
            .unwrap();

        migrate(&mut connection, MIGRATIONS).unwrap();

        let column = |sql: &str| -> Vec<String> {
            connection
                .prepare(sql)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            column("SELECT title FROM items ORDER BY title"),
            ["plain", "sharer"]
        );
        let mut blobs = vec![shared.clone(), ordinary.clone()];
        blobs.sort();
        assert_eq!(column("SELECT id FROM blobs ORDER BY id"), blobs);
        for table in [
            "attachments",
            "item_tags",
            "collection_items",
            "item_fields",
        ] {
            let left: i64 = connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(left, 0, "{table}");
        }
        let pages: i64 = connection
            .query_row("SELECT count(*) FROM pages", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pages, 2);
        assert_eq!(found_by_text(&connection, "odd"), Vec::<String>::new());
        assert_eq!(found_by_text(&connection, "plain"), ["plain"]);
        assert!(
            connection
                .execute(
                    "INSERT INTO versions (page_id, blob_id, is_default, kind, added_at) \
                     VALUES (4, ?1, 0, 'other', 1)",
                    [&ordinary],
                )
                .is_err()
        );
        let indexes = column(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'versions' \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        );
        assert_eq!(
            indexes,
            [
                "versions_by_blob",
                "versions_by_page",
                "versions_one_default"
            ]
        );
    }

    /// The items whose `text:` search finds `word`, as their titles, sorted.
    fn found_by_text(connection: &Connection, word: &str) -> Vec<String> {
        let mut statement = connection
            .prepare(
                "SELECT title FROM items WHERE items.text_key IN \
                 (SELECT rowid FROM item_text WHERE item_text MATCH ?1) ORDER BY title",
            )
            .unwrap();
        statement
            .query_map([word], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// Migration 0014 keys the full-text table of the items already in a library, and a
    /// new item takes the greatest key plus one, which is not cleared.
    #[test]
    fn items_made_before_the_text_key_are_found_and_new_ones_get_keys() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0014-item-text-key")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        connection
            .execute_batch(
                "INSERT INTO items (id, title, added_at, changed_at)
                 VALUES (zeroblob(16), 'old cat', 1, 1);",
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        connection
            .execute_batch(
                "INSERT INTO items (id, title, added_at, changed_at)
                 VALUES (x'01000000000000000000000000000000', 'new cat', 1, 1);",
            )
            .unwrap();
        assert_eq!(found_by_text(&connection, "cat"), ["new cat", "old cat"]);
        let keys: Vec<i64> = connection
            .prepare("SELECT text_key FROM items ORDER BY text_key")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(keys, [1, 2]);
        assert!(
            connection
                .execute("UPDATE items SET text_key = NULL", [])
                .is_err()
        );
    }

    /// An item's key never changes once set, and the triggers that read it exist.
    #[test]
    fn the_text_key_never_changes_and_its_triggers_exist() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        connection
            .execute(
                "INSERT INTO items (id, title, added_at, changed_at) \
                 VALUES (zeroblob(16), 'cat', 1, 1)",
                [],
            )
            .unwrap();
        for change in ["NULL", "text_key + 1", "5"] {
            assert!(
                connection
                    .execute(&format!("UPDATE items SET text_key = {change}"), [])
                    .is_err(),
                "{change}"
            );
        }
        // Setting it to what it is changes nothing.
        connection
            .execute("UPDATE items SET text_key = text_key", [])
            .unwrap();
        let mut found: Vec<String> = connection
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'trigger' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        found
            .retain(|name| name.starts_with("item_text_on_") || name.starts_with("items_text_key"));
        assert_eq!(
            found,
            [
                "item_text_on_delete",
                "item_text_on_field_delete",
                "item_text_on_field_insert",
                "item_text_on_field_update",
                "item_text_on_insert",
                "item_text_on_update",
                "items_text_key_on_update",
            ]
        );
    }

    /// Migration 0014 keeps the custom text values of the items already in a library
    /// findable by `text:`.
    #[test]
    fn custom_text_values_made_before_the_text_key_are_found_after_it() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0014-item-text-key")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        connection
            .execute_batch(
                "INSERT INTO items (id, title, added_at, changed_at)
                 VALUES (x'01000000000000000000000000000000', 'first', 1, 1),
                        (x'02000000000000000000000000000000', 'second', 1, 1);
                 DELETE FROM items WHERE title = 'first';
                 INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                 VALUES (1, 'note', 'note', 'Note', 'note', 'text', 1);
                 INSERT INTO item_fields (item_id, field_id, text_value)
                 VALUES (x'02000000000000000000000000000000', 1, 'zebra crossing');",
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        assert_eq!(searched(&connection, "zebra"), ["second"]);
        // The trigger on the field keeps working through the key.
        connection
            .execute("UPDATE item_fields SET text_value = 'okapi'", [])
            .unwrap();
        assert!(searched(&connection, "zebra").is_empty());
        assert_eq!(searched(&connection, "okapi"), ["second"]);
    }

    /// A database at version 19, the one before `album` was built in.
    fn before_the_album() -> Connection {
        let mut connection = Connection::open_in_memory().unwrap();
        assert_eq!(MIGRATIONS[19].name, "0020-item-album");
        migrate(&mut connection, &MIGRATIONS[..19]).unwrap();
        connection
    }

    #[test]
    fn dates_stored_outside_the_years_1_to_9999_are_emptied_and_no_changed_date_moves() {
        let mut connection = Connection::open_in_memory().unwrap();
        assert_eq!(MIGRATIONS[20].name, "0021-dates-in-range");
        migrate(&mut connection, &MIGRATIONS[..20]).unwrap();
        // The first and last moments there can be, and one past each.
        connection
            .execute_batch(
                "INSERT INTO items (id, title, content_at, added_at, changed_at)
                 VALUES (x'01000000000000000000000000000000', 'first', -62135510400000, 1, 7),
                        (x'02000000000000000000000000000000', 'last', 253402214399999, 1, 8),
                        (x'03000000000000000000000000000000', 'early', -62135510400001, 1, 9),
                        (x'04000000000000000000000000000000', 'late', 253402214400000, 1, 10);
                 INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                 VALUES (1, 'taken', 'taken', 'Taken', 'taken', 'date', 1),
                        (2, 'flag', 'flag', 'Flag', 'flag', 'yes_no', 1);
                 INSERT INTO item_fields (item_id, field_id, integer_value)
                 VALUES (x'01000000000000000000000000000000', 1, -62135510400000),
                        (x'02000000000000000000000000000000', 1, 253402214399999),
                        (x'03000000000000000000000000000000', 1, -62135510400001),
                        (x'04000000000000000000000000000000', 1, 253402214400000),
                        (x'04000000000000000000000000000000', 2, 1);",
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        assert_eq!(
            rows(
                &connection,
                "SELECT title || ' ' || coalesce(content_at, 'none') || ' ' || changed_at
                 FROM items ORDER BY id",
            ),
            [
                "first -62135510400000 7",
                "last 253402214399999 8",
                "early none 9",
                "late none 10",
            ]
        );
        assert_eq!(
            rows(
                &connection,
                "SELECT items.title || ' ' || item_fields.field_id FROM item_fields
                 JOIN items ON items.id = item_fields.item_id
                 ORDER BY items.id, item_fields.field_id",
            ),
            ["first 1", "last 1", "late 2"]
        );
    }

    #[test]
    fn the_owner_alone_is_granted_sensitive_items_and_only_once() {
        let mut connection = Connection::open_in_memory().unwrap();
        assert_eq!(MIGRATIONS[21].name, "0022-owner-sees-sensitive");
        migrate(&mut connection, &MIGRATIONS[..21]).unwrap();
        connection
            .execute_batch("INSERT INTO users (name, role, created_at) VALUES ('Sam', 'admin', 1);")
            .unwrap();
        let granted = |connection: &Connection| {
            rows(
                connection,
                "SELECT name FROM users WHERE sensitive_granted = 1",
            )
        };
        assert!(granted(&connection).is_empty());
        migrate(&mut connection, MIGRATIONS).unwrap();
        assert_eq!(granted(&connection), ["Owner"]);
        // Withdrawn, it stays so when the library is opened again.
        connection
            .execute("UPDATE users SET sensitive_granted = 0", [])
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        assert!(granted(&connection).is_empty());
    }

    #[test]
    fn words_found_before_the_album_are_found_after_it() {
        let mut connection = before_the_album();
        connection
            .execute_batch(
                "INSERT INTO items (id, title, description, artist, added_at, changed_at)
                 VALUES (x'01000000000000000000000000000000', 'first', 'heron', 'egret', 1, 1),
                        (x'02000000000000000000000000000000', 'second', NULL, NULL, 1, 1);
                 INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                 VALUES (1, 'note', 'note', 'Note', 'note', 'text', 1);
                 INSERT INTO item_fields (item_id, field_id, text_value)
                 VALUES (x'02000000000000000000000000000000', 1, 'zebra');",
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        for (word, title) in [("heron", "first"), ("egret", "first"), ("zebra", "second")] {
            assert_eq!(searched(&connection, word), [title], "{word}");
        }

        connection
            .execute_batch(
                "INSERT INTO items (id, title, album, added_at, changed_at)
                 VALUES (x'03000000000000000000000000000000', 'third', 'ibis', 1, 1);
                 UPDATE items SET album = 'stork' WHERE title = 'first';
                 UPDATE item_fields SET text_value = 'okapi';",
            )
            .unwrap();
        assert_eq!(searched(&connection, "ibis"), ["third"]);
        assert_eq!(searched(&connection, "stork"), ["first"]);
        assert_eq!(searched(&connection, "heron"), ["first"]);
        assert_eq!(searched(&connection, "okapi"), ["second"]);
        connection.execute("DELETE FROM item_fields", []).unwrap();
        assert!(searched(&connection, "okapi").is_empty());
    }

    #[test]
    fn a_custom_text_field_of_the_key_album_becomes_the_built_in_album() {
        let mut connection = before_the_album();
        connection
            .execute_batch(
                "INSERT INTO items (id, title, added_at, changed_at)
                 VALUES (x'01000000000000000000000000000000', 'first', 1, 7),
                        (x'02000000000000000000000000000000', 'second', 1, 8);
                 INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                 VALUES (1, 'Album', 'album', 'Record', 'record', 'text', 1),
                        (2, 'note', 'note', 'Note', 'note', 'text', 1);
                 INSERT INTO item_fields (item_id, field_id, text_value)
                 VALUES (x'01000000000000000000000000000000', 1, 'Tides'),
                        (x'01000000000000000000000000000000', 2, 'zebra');",
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();

        assert_eq!(
            rows(
                &connection,
                "SELECT title || ' ' || coalesce(album, '-') || ' ' || changed_at
                 FROM items ORDER BY title"
            ),
            ["first Tides 7", "second - 8"]
        );
        assert_eq!(rows(&connection, "SELECT key FROM fields"), ["note"]);
        assert_eq!(
            rows(&connection, "SELECT text_value FROM item_fields"),
            ["zebra"]
        );
        assert_eq!(searched(&connection, "tides"), ["first"]);
        assert_eq!(searched(&connection, "zebra"), ["first"]);
    }

    #[test]
    fn a_custom_field_album_of_another_type_is_renamed() {
        for (taken, renamed) in [
            (&[][..], "album_custom"),
            (&["Album_Custom"][..], "album_custom_2"),
            (&["album_custom", "ALBUM_CUSTOM_2"][..], "album_custom_3"),
        ] {
            let mut connection = before_the_album();
            connection
                .execute_batch(
                    "INSERT INTO items (id, title, added_at, changed_at)
                     VALUES (x'01000000000000000000000000000000', 'first', 1, 7);
                     INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                     VALUES (1, 'ALBUM', 'album', 'Album', 'album', 'choice', 1);
                     INSERT INTO field_choices (id, field_id, name, folded, position)
                     VALUES (1, 1, 'Blue', 'blue', 0);
                     INSERT INTO item_fields (item_id, field_id, choice_id)
                     VALUES (x'01000000000000000000000000000000', 1, 1);",
                )
                .unwrap();
            for key in taken {
                connection
                    .execute(
                        "INSERT INTO fields (key, key_folded, name, name_folded, type, \
                                             created_at) \
                         VALUES (?1, hoard_fold(?1), ?1, hoard_fold(?1), 'number', 1)",
                        [key],
                    )
                    .unwrap();
            }
            migrate(&mut connection, MIGRATIONS).unwrap();

            assert_eq!(
                rows(
                    &connection,
                    "SELECT key || ' ' || key_folded || ' ' || name FROM fields WHERE id = 1"
                ),
                [format!("{renamed} {renamed} Album")]
            );
            assert_eq!(
                rows(
                    &connection,
                    "SELECT field_choices.name FROM item_fields
                     JOIN field_choices ON field_choices.id = item_fields.choice_id"
                ),
                ["Blue"]
            );
            assert_eq!(
                rows(
                    &connection,
                    "SELECT coalesce(album, '-') || ' ' || changed_at FROM items"
                ),
                ["- 7"]
            );
        }
    }

    #[test]
    fn a_saved_sort_follows_the_renamed_album_field_and_not_the_merged_one() {
        for (field_type, sorts) in [
            ("number", ["album_custom:asc", "album_custom:desc"]),
            ("text", ["Album:asc", "album:desc"]),
        ] {
            let mut connection = before_the_album();
            connection
                .execute_batch(&format!(
                    "INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                     VALUES (1, 'Album', 'album', 'Album', 'album', '{field_type}', 1);
                     INSERT INTO collections (id, name, folded, position, smart, query, sort, created_at)
                     VALUES (1, 'a', 'a', 0, 1, '', 'Album:asc', 1),
                            (2, 'b', 'b', 1, 1, '', 'album:desc', 1),
                            (3, 'c', 'c', 2, 1, '', 'title:asc', 1),
                            (4, 'd', 'd', 3, 1, '', 'random:7', 1),
                            (5, 'e', 'e', 4, 1, '', NULL, 1);"
                ))
                .unwrap();
            migrate(&mut connection, MIGRATIONS).unwrap();
            assert_eq!(
                rows(
                    &connection,
                    "SELECT coalesce(sort, '-') FROM collections ORDER BY id"
                ),
                [sorts[0], sorts[1], "title:asc", "random:7", "-"],
                "{field_type}"
            );
        }
    }

    /// The one text column of `sql`'s rows.
    fn rows(connection: &Connection, sql: &str) -> Vec<String> {
        connection
            .prepare(sql)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// The titles `text:word` finds through the search, sorted.
    fn searched(connection: &Connection, word: &str) -> Vec<String> {
        use crate::items::Actor;
        use crate::search::{SearchRequest, search};
        use hoard_api::{GridAnswer, SearchScope};
        let request = SearchRequest {
            query: format!("text:{word}"),
            scope: SearchScope::All,
            utc_offset: 0,
            sort: None,
            saved_sort: None,
            offset: 0,
            limit: Some(200),
            until: None,
            only: None,
        };
        let actor = Actor {
            user: 1,
            sees_sensitive: true,
        };
        let GridAnswer::Range(range) = search(connection, &request, actor).unwrap() else {
            panic!("IDs answered");
        };
        let mut titles: Vec<String> = range
            .items
            .into_iter()
            .map(|item| item.title.unwrap_or_default())
            .collect();
        titles.sort();
        titles
    }

    /// `text:` finds the right items by their `text_key`, not their rowid: with the rowids
    /// moved off the keys, and after a `VACUUM` (issue #86).
    #[test]
    fn text_matches_the_right_items_by_key_not_rowid_and_after_a_vacuum() {
        let directory = crate::scratch::Scratch::new();
        let mut connection = Connection::open(directory.path().join("library.db")).unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        for number in 0..40_u32 {
            let word = if number % 2 == 0 { "even" } else { "odd" };
            connection
                .execute(
                    "INSERT INTO items (id, title, added_at, changed_at) VALUES (?1, ?2, 1, 1)",
                    rusqlite::params![
                        [&[0_u8; 12][..], &number.to_be_bytes()[..]].concat(),
                        format!("{word} {number:02}")
                    ],
                )
                .unwrap();
        }
        connection
            .execute(
                "DELETE FROM items WHERE title LIKE '% 0%' OR title LIKE '% 1_'",
                [],
            )
            .unwrap();
        let before = (searched(&connection, "even"), searched(&connection, "odd"));
        assert!(!before.0.is_empty() && !before.1.is_empty());
        // Rowids that are not the keys.
        connection
            .execute("UPDATE items SET rowid = rowid + 1000", [])
            .unwrap();
        let differing: i64 = connection
            .query_row(
                "SELECT count(*) FROM items WHERE rowid != text_key",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(differing, before.0.len() as i64 + before.1.len() as i64);
        connection.execute_batch("VACUUM").unwrap();
        let after = (searched(&connection, "even"), searched(&connection, "odd"));
        assert_eq!(before, after);
        assert!(after.0.iter().all(|title| title.starts_with("even")));
        assert!(after.1.iter().all(|title| title.starts_with("odd")));
    }

    /// Migration 0013 rewrites names and keys to the form the validators store, leaves a
    /// row they would refuse or whose new form would collide, and clears blank text
    /// values.
    #[test]
    fn names_are_normalized_and_blank_values_cleared() {
        use crate::items::Actor;
        use hoard_api::{TagChange, TagId};

        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0013-names-normalized")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        let old_fold = |text: &str| text.to_lowercase();
        connection
            .execute_batch(
                "INSERT INTO tags (id, created_at) VALUES (1, 1), (2, 1), (3, 1), (4, 1),
                                                           (5, 1), (6, 1), (7, 1);
                 INSERT INTO items (id, title, description, artist, added_at, changed_at)
                 VALUES (zeroblob(16), '   ', 'kept', char(8195), 1, 1);
                 INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                 VALUES (1, 'note', 'note', 'Note', 'note', 'text', 1);
                 INSERT INTO item_fields (item_id, field_id, text_value)
                 VALUES (zeroblob(16), 1, ' ');",
            )
            .unwrap();
        let tag_names = [
            (1, "Poke\u{301}mon", 0),
            (2, "Ame\u{301}lie", 0),
            (3, "Am\u{e9}lie", 0),
            (4, "Cafe\u{301}", 0),
            (5, "Cafe\u{301}\u{200b}", 0),
            (6, "Cats \u{200b}", 0),
            (7, "\u{200b}\u{200b}", 0),
            (1, "Pi\u{301}ka", 1),
        ];
        for (id, name, alias) in tag_names {
            connection
                .execute(
                    "INSERT INTO tag_names (folded, name, tag_id, alias) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![old_fold(name), name, id, alias],
                )
                .unwrap();
        }
        let spaced = "Cats\u{200b}";
        connection
            .execute(
                "INSERT INTO collections (name, folded, position, smart, created_at) \
                 VALUES (?1, ?2, 0, 0, 1)",
                rusqlite::params![spaced, old_fold(spaced)],
            )
            .unwrap();
        for (id, key, name) in [
            (2, "Mo\u{301}od", "Name\u{301}"),
            (3, "title\u{200b}", "Second"),
            (4, "\u{200b}-x", "Third"),
        ] {
            connection
                .execute(
                    "INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, 'choice', 1)",
                    rusqlite::params![id, key, old_fold(key), name, old_fold(name)],
                )
                .unwrap();
        }
        let choice = "Ca\u{301}lm";
        connection
            .execute(
                "INSERT INTO field_choices (field_id, name, folded, position) VALUES (2, ?1, ?2, 0)",
                rusqlite::params![choice, old_fold(choice)],
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();

        let tag_names: Vec<(i64, String, String)> = connection
            .prepare("SELECT tag_id, name, folded FROM tag_names ORDER BY tag_id, alias, name")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let name = |id: i64, alias: &str| {
            tag_names
                .iter()
                .filter(|row| row.0 == id)
                .map(|row| row.1.as_str())
                .find(|name| *name == alias)
                .is_some()
        };
        assert!(name(1, "Pok\u{e9}mon"));
        assert!(name(1, "P\u{ed}ka"));
        assert!(name(3, "Am\u{e9}lie"));
        // The old text stays where the new form collides.
        assert!(name(2, "Ame\u{301}lie"));
        let cafe: Vec<&str> = [4, 5]
            .iter()
            .flat_map(|id| tag_names.iter().filter(move |row| row.0 == *id))
            .map(|row| row.1.as_str())
            .collect();
        assert_eq!(cafe.iter().filter(|name| **name == "Caf\u{e9}").count(), 1);
        assert_eq!(cafe.len(), 2);
        // Trimmed once the invisible character is gone; blank, left as it was.
        assert!(name(6, "Cats"));
        assert!(name(7, "\u{200b}\u{200b}"));
        let folded = tag_names
            .iter()
            .find(|row| row.0 == 1 && row.1 == "Pok\u{e9}mon");
        assert_eq!(folded.unwrap().2, "pok\u{e9}mon");

        let collection: (String, String) = connection
            .query_row("SELECT name, folded FROM collections", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(collection, ("Cats".to_owned(), "cats".to_owned()));
        let fields: Vec<(i64, String, String, String)> = connection
            .prepare("SELECT id, key, key_folded, name FROM fields WHERE id > 1 ORDER BY id")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            fields,
            [
                (
                    2,
                    "M\u{f3}od".into(),
                    "m\u{f3}od".into(),
                    "Nam\u{e9}".into()
                ),
                (
                    3,
                    "title\u{200b}".into(),
                    "title\u{200b}".into(),
                    "Second".into()
                ),
                (4, "\u{200b}-x".into(), "\u{200b}-x".into(), "Third".into()),
            ]
        );
        let choice: String = connection
            .query_row("SELECT name FROM field_choices", [], |row| row.get(0))
            .unwrap();
        assert_eq!(choice, "C\u{e1}lm");

        let (title, description, artist): (Option<String>, Option<String>, Option<String>) =
            connection
                .query_row("SELECT title, description, artist FROM items", [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .unwrap();
        assert_eq!(
            (title, description.as_deref(), artist),
            (None, Some("kept"), None)
        );
        let values: i64 = connection
            .query_row("SELECT count(*) FROM item_fields", [], |row| row.get(0))
            .unwrap();
        assert_eq!(values, 0);

        // A tag left as it was still answers by ID and can be renamed.
        let actor = Actor {
            user: 1,
            sees_sensitive: true,
        };
        let left = [4, 5]
            .into_iter()
            .find(|id| {
                !tag_names
                    .iter()
                    .any(|row| row.0 == *id && row.1 == "Caf\u{e9}")
            })
            .unwrap();
        let found = crate::tags::find(&connection, TagId(left), actor)
            .unwrap()
            .unwrap();
        assert_eq!(found.id, TagId(left));
        let tx = connection.transaction().unwrap();
        crate::tags::change(
            &tx,
            TagId(left),
            &TagChange {
                name: Some("Espresso".into()),
                ..TagChange::default()
            },
        )
        .unwrap();
        tx.commit().unwrap();
        let renamed = crate::tags::find(&connection, TagId(left), actor)
            .unwrap()
            .unwrap();
        assert_eq!(renamed.name, "Espresso");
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

    /// Migration 0015 leaves existing upload rows with `blob_id = NULL`, enforces the
    /// `b3:` format on non-null values, and indexes them via `uploads_by_blob`.
    #[test]
    fn uploads_made_before_blob_id_keep_null_and_valid_ids_are_enforced() {
        let mut connection = Connection::open_in_memory().unwrap();
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0015-uploads-blob")
            .unwrap();
        migrate(&mut connection, &MIGRATIONS[..before]).unwrap();
        connection
            .execute(
                "INSERT INTO uploads (id, user_id, length, metadata, created_at, expires_at) \
                 VALUES ('0123456789abcdef0123456789abcdef', 1, 10, '', 1, 2)",
                [],
            )
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();

        let existing: Option<String> = connection
            .query_row(
                "SELECT blob_id FROM uploads WHERE id = '0123456789abcdef0123456789abcdef'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(existing, None);

        let valid = crate::blobs::BlobId::of(b"adopted").to_string();
        connection
            .execute(
                "UPDATE uploads SET blob_id = ?1 WHERE id = '0123456789abcdef0123456789abcdef'",
                [&valid],
            )
            .unwrap();
        for bad in ["not-a-blob", "b3:1234", &valid.to_uppercase()] {
            assert!(
                connection
                    .execute(
                        "UPDATE uploads SET blob_id = ?1 WHERE id = '0123456789abcdef0123456789abcdef'",
                        [bad],
                    )
                    .is_err(),
                "{bad}"
            );
        }
        let plan: Vec<String> = connection
            .prepare(
                "EXPLAIN QUERY PLAN SELECT blob_id FROM uploads \
                 WHERE blob_id IS NOT NULL AND blob_id >= 'b3:00' AND blob_id < 'b3:00g'",
            )
            .unwrap()
            .query_map([], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let plan = plan.join("; ");
        assert!(plan.contains("uploads_by_blob"), "{plan}");
    }
}
