//! The library's database: SQLite in WAL mode, one writer and a pool of readers
//! (docs/design/server.md, "Database access").
//!
//! Queries are functions in the module of their area, taking `&Connection` to read or
//! `&Transaction` to write, and run inside [`Database::read`] or [`Database::write`].

pub mod migrations;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as SyncMutex};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};

use migrations::{MIGRATIONS, Migration, MigrationError};

/// An error from SQLite. A read's or write's closure may return its own error type
/// instead, as long as that converts from this one.
pub use rusqlite::Error;

/// The database file's name inside the library directory.
pub const FILE: &str = "hoard.db";

/// How long a connection waits for a lock another process holds before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The open database. Cloning it is cheap and shares the connections, which close when
/// the last clone is dropped.
#[derive(Clone, Debug)]
pub struct Database {
    writer: Arc<Mutex<Connection>>,
    readers: Arc<Readers>,
}

#[derive(Debug)]
struct Readers {
    idle: SyncMutex<Vec<Connection>>,
    available: Arc<Semaphore>,
    count: usize,
}

impl Database {
    /// Opens the database at `path`, creating it if missing, and brings it to the latest
    /// version. Blocks while it migrates.
    pub fn open(path: &Path) -> Result<Database, OpenError> {
        Database::open_with(path, MIGRATIONS)
    }

    /// [`Database::open`] with another list of migrations.
    pub(crate) fn open_with(path: &Path, migrations: &[Migration]) -> Result<Database, OpenError> {
        let sqlite = |source| OpenError::Sqlite {
            path: path.to_owned(),
            source,
        };
        let mut writer = Connection::open(path).map_err(sqlite)?;
        let mode: String = writer
            .pragma_update_and_check(None, "journal_mode", "wal", |row| row.get(0))
            .map_err(sqlite)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(OpenError::NotWal {
                path: path.to_owned(),
                mode,
            });
        }
        configure(&writer, false).map_err(sqlite)?;
        migrations::migrate(&mut writer, migrations).map_err(|source| OpenError::Migration {
            path: path.to_owned(),
            source,
        })?;

        // Readers open after the migrations, onto the schema they will read.
        let count = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 8));
        let readers = (0..count)
            .map(|_| {
                let reader = Connection::open_with_flags(
                    path,
                    OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                )?;
                configure(&reader, true)?;
                Ok(reader)
            })
            .collect::<Result<Vec<_>, Error>>()
            .map_err(sqlite)?;
        Ok(Database {
            writer: Arc::new(Mutex::new(writer)),
            readers: Arc::new(Readers {
                idle: SyncMutex::new(readers),
                available: Arc::new(Semaphore::new(count)),
                count,
            }),
        })
    }

    /// How many reads can run at once.
    pub fn readers(&self) -> usize {
        self.readers.count
    }

    /// Runs `f` on a reader, inside a transaction so that it sees one state of the
    /// database throughout, whatever a write does meanwhile. A write there is an error.
    pub async fn read<T, E, F>(&self, f: F) -> Result<T, E>
    where
        F: FnOnce(&Connection) -> Result<T, E> + Send + 'static,
        T: Send + 'static,
        E: From<Error> + Send + 'static,
    {
        let permit = self
            .readers
            .available
            .clone()
            .acquire_owned()
            .await
            .expect("the readers' semaphore is never closed");
        let mut reader = Reader {
            connection: Some(
                self.readers
                    .idle
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .pop()
                    .expect("a permit always has an idle reader"),
            ),
            readers: self.readers.clone(),
            _permit: permit,
        };
        run_blocking(move || {
            let connection = reader.connection.as_mut().expect("taken only on drop");
            // Dropped without a commit, which ends a read just the same.
            let tx = connection.transaction()?;
            f(&tx)
        })
        .await
    }

    /// Runs `f` on the writer with an immediate transaction, which is committed when `f`
    /// returns `Ok` and rolled back when it returns `Err`. Writes run one at a time, in
    /// the order they were asked for. Once `f` has started, it and the commit finish
    /// even if the caller is dropped.
    pub async fn write<T, E, F>(&self, f: F) -> Result<T, E>
    where
        F: FnOnce(&Transaction) -> Result<T, E> + Send + 'static,
        T: Send + 'static,
        E: From<Error> + Send + 'static,
    {
        // The mutex is fair, so writes take their turns in the order they asked.
        let mut writer = self.writer.clone().lock_owned().await;
        run_blocking(move || {
            // Dropped without a commit when `f` fails or panics, which rolls it back.
            let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let value = f(&tx)?;
            tx.commit()?;
            Ok(value)
        })
        .await
    }
}

/// Sets what every connection has. Journal mode is the database's, set once by the
/// writer.
fn configure(connection: &Connection, query_only: bool) -> Result<(), Error> {
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update(None, "query_only", query_only)?;
    connection.busy_timeout(BUSY_TIMEOUT)
}

/// A reader taken from the idle ones. Dropping it, after its read or during a panic in
/// one, puts the connection back before its permit lets the next read take it.
struct Reader {
    connection: Option<Connection>,
    readers: Arc<Readers>,
    _permit: OwnedSemaphorePermit,
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take() {
            self.readers
                .idle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(connection);
        }
    }
}

/// Runs `f` on tokio's blocking threads. A panic in `f` resumes in the caller.
async fn run_blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(f).await {
        Ok(value) => value,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // Only a runtime that is shutting down cancels a blocking task, and then
            // nothing is waiting for this.
            Err(error) => panic!("a database task was cancelled: {error}"),
        },
    }
}

/// Why the database could not be opened.
#[derive(Debug)]
pub enum OpenError {
    Sqlite {
        path: PathBuf,
        source: Error,
    },
    /// SQLite would not put the database in WAL mode, as on a file system without
    /// shared memory.
    NotWal {
        path: PathBuf,
        mode: String,
    },
    Migration {
        path: PathBuf,
        source: MigrationError,
    },
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (path, reason): (&Path, &dyn fmt::Display) = match self {
            OpenError::Sqlite { path, source } => (path, source),
            OpenError::NotWal { path, mode } => {
                return write!(
                    f,
                    "could not open the database at {}: it cannot be put in WAL mode \
                     (its journal mode is {mode})",
                    path.display()
                );
            }
            OpenError::Migration { path, source } => (path, source),
        };
        write!(
            f,
            "could not open the database at {}: {reason}",
            path.display()
        )
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OpenError::Sqlite { source, .. } => Some(source),
            OpenError::NotWal { .. } => None,
            OpenError::Migration { source, .. } => Some(source),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::mpsc;

    use super::*;
    use crate::scratch::Scratch;

    const COUNTER: Migration = Migration {
        name: "0001-counter",
        sql: "CREATE TABLE counter (n INTEGER NOT NULL) STRICT; INSERT INTO counter VALUES (0);",
    };

    fn open(scratch: &Scratch) -> Database {
        Database::open_with(&scratch.path().join(FILE), &[COUNTER]).unwrap()
    }

    fn count(connection: &Connection) -> Result<i64, Error> {
        connection.query_row("SELECT n FROM counter", [], |row| row.get(0))
    }

    async fn read_count(database: &Database) -> i64 {
        database.read(count).await.unwrap()
    }

    #[derive(Debug, PartialEq)]
    struct Settings {
        journal_mode: String,
        synchronous: i64,
        foreign_keys: bool,
        busy_timeout: i64,
        query_only: bool,
    }

    fn settings(connection: &Connection) -> Result<Settings, Error> {
        let pragma =
            |name: &str| connection.pragma_query_value(None, name, |row| row.get::<_, i64>(0));
        Ok(Settings {
            journal_mode: connection.pragma_query_value(None, "journal_mode", |row| row.get(0))?,
            synchronous: pragma("synchronous")?,
            foreign_keys: pragma("foreign_keys")? == 1,
            busy_timeout: pragma("busy_timeout")?,
            query_only: pragma("query_only")? == 1,
        })
    }

    fn expected(query_only: bool) -> Settings {
        Settings {
            journal_mode: "wal".into(),
            // FULL.
            synchronous: 2,
            foreign_keys: true,
            busy_timeout: 5000,
            query_only,
        }
    }

    /// Runs one read on every reader at once, each waiting for all the others before it
    /// returns, so that no reader can serve two of them.
    async fn on_every_reader<T: Send + 'static>(
        database: &Database,
        f: fn(&Connection) -> Result<T, Error>,
    ) -> Vec<T> {
        let barrier = Arc::new(Barrier::new(database.readers()));
        let reads: Vec<_> = (0..database.readers())
            .map(|_| {
                let database = database.clone();
                let barrier = barrier.clone();
                tokio::spawn(async move {
                    database
                        .read(move |connection| {
                            barrier.wait();
                            f(connection)
                        })
                        .await
                        .unwrap()
                })
            })
            .collect();
        let mut results = Vec::new();
        for read in reads {
            results.push(read.await.unwrap());
        }
        results
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_connection_has_the_settings_and_only_the_writer_writes() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        assert!(
            (2..=8).contains(&database.readers()),
            "{}",
            database.readers()
        );
        assert_eq!(
            database.write(|tx| settings(tx)).await.unwrap(),
            expected(false)
        );
        for reader in on_every_reader(&database, settings).await {
            assert_eq!(reader, expected(true));
        }
    }

    #[tokio::test]
    async fn a_write_on_a_reader_is_an_error() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let error = database
            .read(|connection| connection.execute("UPDATE counter SET n = 1", []))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("readonly"), "{error}");
        assert_eq!(read_count(&database).await, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_read_during_a_write_sees_the_state_before_it() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let (started, has_started) = tokio::sync::oneshot::channel();
        let (finish, may_finish) = mpsc::channel::<()>();
        let write = tokio::spawn({
            let database = database.clone();
            async move {
                database
                    .write(move |tx| {
                        tx.execute("UPDATE counter SET n = 1", [])?;
                        started.send(()).unwrap();
                        may_finish.recv().unwrap();
                        Ok::<_, Error>(())
                    })
                    .await
            }
        });
        has_started.await.unwrap();
        assert_eq!(read_count(&database).await, 0);
        finish.send(()).unwrap();
        write.await.unwrap().unwrap();
        assert_eq!(read_count(&database).await, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn writes_run_one_at_a_time() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let writes: Vec<_> = (0..50)
            .map(|_| {
                let database = database.clone();
                tokio::spawn(async move {
                    database
                        .write(|tx| {
                            let n = count(tx)?;
                            std::thread::yield_now();
                            tx.execute("UPDATE counter SET n = ?1", [n + 1])
                        })
                        .await
                        .unwrap()
                })
            })
            .collect();
        for write in writes {
            write.await.unwrap();
        }
        assert_eq!(read_count(&database).await, 50);
    }

    #[derive(Debug)]
    enum Refused {
        // Read only through `Debug`, when a test fails.
        #[allow(dead_code)]
        Database(Error),
        No,
    }

    impl From<Error> for Refused {
        fn from(error: Error) -> Self {
            Refused::Database(error)
        }
    }

    #[tokio::test]
    async fn a_write_that_returns_an_error_leaves_nothing_behind() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let refused = database
            .write(|tx| {
                tx.execute("UPDATE counter SET n = 9", [])?;
                Err::<(), _>(Refused::No)
            })
            .await
            .unwrap_err();
        assert!(matches!(refused, Refused::No), "{refused:?}");
        assert_eq!(read_count(&database).await, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_panic_in_a_write_reaches_the_caller_and_the_writer_survives() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let panicked = tokio::spawn({
            let database = database.clone();
            async move {
                database
                    .write(|tx| {
                        tx.execute("UPDATE counter SET n = 5", [])?;
                        panic!("a bug in a write");
                        #[allow(unreachable_code)]
                        Ok::<_, Error>(())
                    })
                    .await
            }
        })
        .await
        .unwrap_err();
        assert!(panicked.is_panic());
        let message = panicked.into_panic();
        assert_eq!(message.downcast_ref::<&str>(), Some(&"a bug in a write"));
        database
            .write(|tx| tx.execute("UPDATE counter SET n = n + 1", []))
            .await
            .unwrap();
        assert_eq!(read_count(&database).await, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_panic_in_a_read_reaches_the_caller_and_the_reader_survives() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let panicked = tokio::spawn({
            let database = database.clone();
            async move {
                database
                    .read(|_| -> Result<(), Error> { panic!("a bug in a read") })
                    .await
            }
        })
        .await
        .unwrap_err();
        assert!(panicked.is_panic());
        // Every reader is still there to serve a read.
        let counts = on_every_reader(&database, count).await;
        assert_eq!(counts.len(), database.readers());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_write_whose_caller_is_dropped_still_commits() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let (started, has_started) = tokio::sync::oneshot::channel();
        let (finish, may_finish) = mpsc::channel::<()>();
        let caller = tokio::spawn({
            let database = database.clone();
            async move {
                database
                    .write(move |tx| {
                        started.send(()).unwrap();
                        may_finish.recv().unwrap();
                        tx.execute("UPDATE counter SET n = 1", [])
                    })
                    .await
            }
        });
        has_started.await.unwrap();
        caller.abort();
        assert!(caller.await.unwrap_err().is_cancelled());
        finish.send(()).unwrap();
        // The next write waits for the dropped one to finish.
        let n = database.write(|tx| count(tx)).await.unwrap();
        assert_eq!(n, 1);
    }

    #[tokio::test]
    async fn the_write_ahead_log_is_gone_once_the_last_handle_is_dropped() {
        let scratch = Scratch::new();
        let path = scratch.path().join(FILE);
        let wal = scratch.path().join(format!("{FILE}-wal"));
        let database = open(&scratch);
        database
            .write(|tx| tx.execute("UPDATE counter SET n = 3", []))
            .await
            .unwrap();
        assert!(wal.exists());
        let clone = database.clone();
        drop(database);
        assert!(wal.exists(), "a clone still holds the connections");
        drop(clone);
        assert!(!wal.exists());
        let reopened = Database::open_with(&path, &[COUNTER]).unwrap();
        assert_eq!(read_count(&reopened).await, 3);
    }

    #[test]
    fn a_database_from_a_newer_hoard_is_refused() {
        let scratch = Scratch::new();
        let path = scratch.path().join(FILE);
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 2)
            .unwrap();
        let error = Database::open_with(&path, &[COUNTER]).unwrap_err();
        assert!(
            matches!(
                error,
                OpenError::Migration {
                    source: MigrationError::TooNew { found: 2, known: 1 },
                    ..
                }
            ),
            "{error:?}"
        );
        let message = error.to_string();
        assert!(message.contains(&path.display().to_string()), "{message}");
        assert!(message.contains("newer Hoard"), "{message}");
    }
}
