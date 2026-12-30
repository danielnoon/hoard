//! The library's database: SQLite in WAL mode, one writer and a pool of readers
//! (docs/design/server.md, "Database access").
//!
//! Queries are functions in the module of their area, taking `&Connection` to read or
//! `&Transaction` to write, and run inside [`Database::read`] or [`Database::write`].

mod copies;
pub mod migrations;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as SyncMutex, Weak};
use std::time::Duration;

use hoard_api::serve::{UPGRADE_BEGINS, UPGRADE_ENDS};
use rusqlite::hooks::Action;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use tokio::sync::{Mutex, Notify, OwnedSemaphorePermit, Semaphore};

pub use copies::CopyError;
pub(crate) use copies::folder as copies_folder;
use migrations::{MIGRATIONS, Migration, MigrationError};

/// An error from SQLite. A read's or write's closure may return its own error type
/// instead, as long as that converts from this one.
pub use rusqlite::Error;

/// The database file's name inside the library directory.
pub const FILE: &str = "hoard.db";

/// How long a connection waits for a lock another process holds before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The open database. Cloning it is cheap and shares the connections, which close when
/// the last clone is dropped or [`Database::close`] closes them for every clone.
#[derive(Clone, Debug)]
pub struct Database {
    /// `None` once closed.
    writer: Arc<Mutex<Option<Connection>>>,
    readers: Arc<Readers>,
    inserts: Arc<Inserts>,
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
        configure(&writer, false).map_err(sqlite)?;
        // A database that already holds a library is copied before it is migrated. A
        // version outside this range has nothing pending, or is one `migrate` refuses.
        let found = migrations::version(&writer).map_err(sqlite)?;
        let pending =
            usize::try_from(found).is_ok_and(|version| (1..migrations.len()).contains(&version));
        // The app that supervises the server sets no time limit between these two lines.
        if pending {
            tracing::info!("{UPGRADE_BEGINS}");
        }
        let copy = pending
            .then(|| copies::write(&writer, path, found))
            .transpose()
            .map_err(|source| OpenError::Copy {
                path: path.to_owned(),
                source,
            })?;
        migrations::migrate(&mut writer, migrations).map_err(|source| OpenError::Migration {
            path: path.to_owned(),
            source,
        })?;
        if pending {
            tracing::info!("{UPGRADE_ENDS}");
        }
        // Only now: after a migration that failed, every copy stays.
        if let Some(copy) = copy
            && let Err(error) = copies::prune(path, copies::KEPT, &copy)
        {
            tracing::warn!("could not remove old copies of the database: {error}");
        }
        let inserts = Arc::new(Inserts::default());
        let written = inserts.written.clone();
        writer
            .update_hook(Some(move |action, _: &str, table: &str, _| {
                if action == Action::SQLITE_INSERT {
                    let mut written = lock(&written);
                    if !written.contains(table) {
                        written.insert(table.to_owned());
                    }
                }
            }))
            .map_err(sqlite)?;
        // After migrating, so that a database the server refuses is left as it was. The
        // mode is the file's, so the readers find it set.
        let mode: String = writer
            .pragma_update_and_check(None, "journal_mode", "wal", |row| row.get(0))
            .map_err(sqlite)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(OpenError::NotWal {
                path: path.to_owned(),
                mode,
            });
        }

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
            writer: Arc::new(Mutex::new(Some(writer))),
            readers: Arc::new(Readers {
                idle: SyncMutex::new(readers),
                available: Arc::new(Semaphore::new(count)),
                count,
            }),
            inserts,
        })
    }

    /// A notification woken after each write that inserted a row into `table` has
    /// committed: never before the commit, and not for a write that rolled back. An
    /// insert undone by rolling back to a savepoint still counts: a wake may find
    /// nothing new, never the reverse. A wake
    /// that finds nothing waiting is kept for the next wait, so none is missed; several
    /// commits before a wait wake it once. Each call returns a subscription of its own.
    pub fn inserts(&self, table: &str) -> Arc<Notify> {
        self.inserts.subscribe(table)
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
        // The semaphore is closed only when the database is.
        let Ok(permit) = self.readers.available.clone().acquire_owned().await else {
            return Err(closed().into());
        };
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
        let inserts = self.inserts.clone();
        run_blocking(move || {
            let writer = writer.as_mut().ok_or_else(closed)?;
            // What a write that rolled back inserted is forgotten here.
            inserts.forget_written();
            // Dropped without a commit when `f` fails or panics, which rolls it back.
            let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let value = f(&tx)?;
            tx.commit()?;
            inserts.wake_written();
            Ok(value)
        })
        .await
    }
}

impl Database {
    /// Closes every connection, for every clone, once the reads and the write in progress
    /// have finished. A read or write asked for afterwards fails.
    pub async fn close(&self) {
        let count = u32::try_from(self.readers.count).expect("at most 8 readers");
        // Holding every permit means no read is in progress; closing the semaphore
        // fails every read after this one. A second close finds it closed already.
        if let Ok(_all) = self.readers.available.acquire_many(count).await {
            self.readers.available.close();
        }
        let readers = std::mem::take(
            &mut *self
                .readers
                .idle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        let writer = self.writer.lock().await.take();
        // Closing the last connection checkpoints the log and syncs the file.
        run_blocking(move || {
            drop(readers);
            drop(writer);
        })
        .await;
    }
}

/// The tables the write in progress has inserted into, noted by the writer's update
/// hook, and who to wake when such a write commits.
#[derive(Debug, Default)]
struct Inserts {
    written: Arc<SyncMutex<HashSet<String>>>,
    subscribers: SyncMutex<HashMap<String, Vec<Weak<Notify>>>>,
}

impl Inserts {
    fn subscribe(&self, table: &str) -> Arc<Notify> {
        let notify = Arc::new(Notify::new());
        lock(&self.subscribers)
            .entry(table.to_owned())
            .or_default()
            .push(Arc::downgrade(&notify));
        notify
    }

    fn forget_written(&self) {
        lock(&self.written).clear();
    }

    /// Wakes the subscribers of every table the committed write inserted into, and
    /// forgets those that were dropped.
    fn wake_written(&self) {
        let written = std::mem::take(&mut *lock(&self.written));
        if written.is_empty() {
            return;
        }
        let mut subscribers = lock(&self.subscribers);
        for table in written {
            if let Some(notifies) = subscribers.get_mut(&table) {
                notifies.retain(|notify| match notify.upgrade() {
                    Some(notify) => {
                        notify.notify_one();
                        true
                    }
                    None => false,
                });
                if notifies.is_empty() {
                    subscribers.remove(&table);
                }
            }
        }
    }

    #[cfg(test)]
    fn subscribers(&self, table: &str) -> usize {
        lock(&self.subscribers).get(table).map_or(0, Vec::len)
    }
}

/// Locks a mutex whose data a panic cannot leave inconsistent.
fn lock<T>(mutex: &SyncMutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The error a read or write gets once the database is closed.
pub(crate) fn closed() -> Error {
    Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_MISUSE),
        Some("the database is closed".into()),
    )
}

/// Sets what every connection has. Journal mode is the database file's, set once by the
/// writer.
fn configure(connection: &Connection, query_only: bool) -> Result<(), Error> {
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update(None, "query_only", query_only)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    add_functions(connection)
}

/// Adds Hoard's SQL functions to a connection:
/// - `hoard_fold(text)`, [`crate::names::fold`], and null for null;
/// - `hoard_fold_value(text)`, [`crate::names::fold_value`], remembering its last text so
///   that a search's terms on one column fold it once: a search's text contains
///   compares the value so folded with a needle folded the same way;
/// - `hoard_name(text)` and `hoard_key(text)`, what [`crate::names::valid_name`] and
///   [`crate::fields::valid_key`] keep, or null where they refuse, for the migration
///   that normalizes names;
/// - `hoard_blank(text)`, 1 when the text trims to nothing;
/// - `hoard_sort_key(text)`, the blob a text sorts by
///   ([`crate::items::order::sort_key`]), and null for null;
/// - `hoard_base(text)`, a folded name without its accents, a final sigma read as `σ`
///   ([`crate::names::base`]), for a tag suggestion;
/// - `hoard_shuffle(seed, id)`, a random sort's key for an item
///   ([`crate::items::order::shuffle`]).
pub(crate) fn add_functions(connection: &Connection) -> Result<(), Error> {
    use crate::items::order::{shuffle, sort_key};
    use rusqlite::functions::FunctionFlags;
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    connection.create_scalar_function("hoard_fold", 1, flags, |context| {
        Ok(context
            .get::<Option<String>>(0)?
            .map(|text| crate::names::fold(&text)))
    })?;
    // A query with many terms on one column asks for the same text folded once per term,
    // item after item; the last answer is kept, so each text is folded once however many
    // terms name its column.
    let last_folded = std::sync::Mutex::new((String::new(), String::new()));
    connection.create_scalar_function("hoard_fold_value", 1, flags, move |context| {
        let Some(text) = context.get::<Option<String>>(0)? else {
            return Ok(None);
        };
        let mut last = last_folded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if last.0 != text {
            let folded = crate::names::fold_value(&text);
            *last = (text, folded);
        }
        Ok(Some(last.1.clone()))
    })?;
    connection.create_scalar_function("hoard_name", 1, flags, |context| {
        Ok(context
            .get::<Option<String>>(0)?
            .and_then(|text| crate::names::valid_name(&text).ok()))
    })?;
    connection.create_scalar_function("hoard_key", 1, flags, |context| {
        Ok(context
            .get::<Option<String>>(0)?
            .and_then(|text| crate::fields::valid_key(&text).ok()))
    })?;
    connection.create_scalar_function("hoard_blank", 1, flags, |context| {
        Ok(context
            .get::<Option<String>>(0)?
            .is_some_and(|text| text.trim().is_empty()))
    })?;
    connection.create_scalar_function("hoard_sort_key", 1, flags, |context| {
        Ok(context
            .get::<Option<String>>(0)?
            .map(|text| sort_key(&text)))
    })?;
    connection.create_scalar_function("hoard_base", 1, flags, |context| {
        Ok(context
            .get::<Option<String>>(0)?
            .map(|text| crate::names::base(&text.replace('ς', "σ")).into_owned()))
    })?;
    connection.create_scalar_function("hoard_shuffle", 2, flags, |context| {
        Ok(shuffle(context.get(0)?, &context.get::<Vec<u8>>(1)?))
    })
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
    /// The copy made before migrating could not be written; nothing was migrated.
    Copy {
        path: PathBuf,
        source: CopyError,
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
            OpenError::Copy { path, source } => (path, source),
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
            OpenError::Copy { source, .. } => Some(source),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::mpsc;

    use hoard_api::serve::Upgrade;

    use super::*;
    use crate::scratch::{HANG, Scratch};

    /// `hoard_fold_value` answers each text its own fold, whatever the texts before it.
    #[test]
    fn fold_value_answers_each_text_its_own_fold_in_any_order() {
        let connection = Connection::open_in_memory().unwrap();
        add_functions(&connection).unwrap();
        let mut statement = connection
            .prepare("SELECT hoard_fold_value(?1), hoard_fold_value(?1), hoard_fold_value(?2)")
            .unwrap();
        for (first, second) in [
            ("ÉCOLE", "Abc"),
            ("Abc", "ÉCOLE"),
            ("Abc", "Abc"),
            ("", "X"),
        ] {
            let found: (Option<String>, Option<String>, Option<String>) = statement
                .query_row([first, second], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .unwrap();
            let fold = |text: &str| Some(crate::names::fold_value(text));
            assert_eq!(found, (fold(first), fold(first), fold(second)));
        }
        let null: Option<String> = connection
            .query_row("SELECT hoard_fold_value(NULL)", [], |row| row.get(0))
            .unwrap();
        assert_eq!(null, None);
    }

    const COUNTER: Migration = Migration {
        name: "0001-counter",
        sql: "CREATE TABLE counter (n INTEGER NOT NULL) STRICT;
              INSERT INTO counter VALUES (0);
              CREATE TABLE parent (id INTEGER PRIMARY KEY) STRICT;
              CREATE TABLE child (parent INTEGER NOT NULL REFERENCES parent (id)) STRICT;",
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
            // A reader that was lost would leave the others waiting at the barrier.
            let read = tokio::time::timeout(HANG, read)
                .await
                .expect("every reader served a read");
            results.push(read.unwrap());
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

    fn folded(connection: &Connection) -> Result<(String, Option<String>), Error> {
        connection.query_row(
            "SELECT hoard_fold('  ÉCOLE Straße '), hoard_fold(NULL)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_connection_folds_text_as_names_are_folded() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let expected = (crate::names::fold("  ÉCOLE Straße "), None);
        assert_eq!(expected.0, "école strasse");
        assert_eq!(database.write(|tx| folded(tx)).await.unwrap(), expected);
        for reader in on_every_reader(&database, folded).await {
            assert_eq!(reader, expected);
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
    async fn a_read_sees_one_state_throughout() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let (started, has_started) = tokio::sync::oneshot::channel();
        let (resume, may_resume) = mpsc::channel::<()>();
        let read = tokio::spawn({
            let database = database.clone();
            async move {
                database
                    .read(move |connection| {
                        let first = count(connection)?;
                        started.send(()).unwrap();
                        may_resume.recv().unwrap();
                        Ok::<_, Error>((first, count(connection)?))
                    })
                    .await
            }
        });
        has_started.await.unwrap();
        database
            .write(|tx| tx.execute("UPDATE counter SET n = 1", []))
            .await
            .unwrap();
        resume.send(()).unwrap();
        assert_eq!(read.await.unwrap().unwrap(), (0, 0));
        assert_eq!(read_count(&database).await, 1);
    }

    #[tokio::test]
    async fn a_write_whose_commit_fails_leaves_nothing_behind() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        // A deferred foreign key is checked only at the commit.
        let error = database
            .write(|tx| {
                tx.execute_batch(
                    "PRAGMA defer_foreign_keys = ON;
                     INSERT INTO child VALUES (7);
                     UPDATE counter SET n = 4;",
                )
            })
            .await
            .unwrap_err();
        assert!(error.to_string().contains("FOREIGN KEY"), "{error}");
        assert_eq!(read_count(&database).await, 0);
        database
            .write(|tx| tx.execute("UPDATE counter SET n = n + 1", []))
            .await
            .unwrap();
        assert_eq!(read_count(&database).await, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closing_waits_for_the_write_in_progress_and_closes_every_connection() {
        let scratch = Scratch::new();
        let wal = scratch.path().join(format!("{FILE}-wal"));
        let database = open(&scratch);
        let (started, has_started) = tokio::sync::oneshot::channel();
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let write = tokio::spawn({
            let database = database.clone();
            async move {
                database
                    .write(move |tx| {
                        started.send(()).unwrap();
                        held.recv_timeout(HANG).expect("the test lets the write go");
                        tx.execute("UPDATE counter SET n = 2", [])
                    })
                    .await
            }
        });
        has_started.await.unwrap();
        // With the writer held, one poll puts the close in its queue, which is fair, and
        // one poll of a second write puts that behind the close.
        let mut close = std::pin::pin!(database.close());
        let mut after =
            std::pin::pin!(database.write(|tx| tx.execute("UPDATE counter SET n = 3", [])));
        tokio::select! {
            biased;
            () = &mut close => panic!("closing did not wait for the write"),
            () = std::future::ready(()) => {}
        }
        tokio::select! {
            biased;
            done = &mut after => panic!("a write did not wait its turn: {done:?}"),
            () = std::future::ready(()) => {}
        }
        let_go.send(()).unwrap();
        let (write, (), after) =
            tokio::time::timeout(HANG, async { tokio::join!(write, close, after) })
                .await
                .expect("all three ended");
        write.unwrap().unwrap();
        // A close that had not queued would have left the second write ahead of it.
        let error = after.expect_err("the write asked for after the close");
        assert!(error.to_string().contains("closed"), "{error}");
        // A clone is still held, and every connection is closed all the same.
        assert!(!wal.exists());
        let error = database.read(count).await.unwrap_err();
        assert!(error.to_string().contains("closed"), "{error}");
        let error = database.write(|tx| count(tx)).await.unwrap_err();
        assert!(error.to_string().contains("closed"), "{error}");
        let reopened = Database::open_with(&scratch.path().join(FILE), &[COUNTER]).unwrap();
        assert_eq!(read_count(&reopened).await, 2);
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

    /// Whether `notify` has been woken, which is asked at once: a write wakes before it
    /// returns, so a wake that is coming has come by the time the test asks, and one
    /// that is not there is not on its way.
    async fn has_been_woken(notify: &Notify) -> bool {
        use futures_util::FutureExt;
        notify.notified().now_or_never().is_some()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_insert_wakes_its_tables_subscribers_once_it_commits() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let parents = database.inserts("parent");
        let also_parents = database.inserts("parent");
        let children = database.inserts("child");
        let (started, has_started) = tokio::sync::oneshot::channel();
        let (finish, may_finish) = mpsc::channel::<()>();
        let write = tokio::spawn({
            let database = database.clone();
            async move {
                database
                    .write(move |tx| {
                        tx.execute("INSERT INTO parent VALUES (1)", [])?;
                        started.send(()).unwrap();
                        may_finish.recv().unwrap();
                        Ok::<_, Error>(())
                    })
                    .await
            }
        });
        has_started.await.unwrap();
        assert!(!has_been_woken(&parents).await, "woken before the commit");
        finish.send(()).unwrap();
        write.await.unwrap().unwrap();
        // Woken even though nothing was waiting at the commit.
        assert!(has_been_woken(&parents).await);
        assert!(has_been_woken(&also_parents).await);
        assert!(
            !has_been_woken(&children).await,
            "another table's subscriber was woken"
        );
        assert!(
            !has_been_woken(&parents).await,
            "woken twice for one commit"
        );
    }

    #[tokio::test]
    async fn a_write_that_rolls_back_wakes_nobody() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        let parents = database.inserts("parent");
        database
            .write(|tx| {
                tx.execute("INSERT INTO parent VALUES (1)", [])?;
                Err::<(), _>(Refused::No)
            })
            .await
            .unwrap_err();
        assert!(!has_been_woken(&parents).await);
        // Nor does the rolled-back insert reach the next write's commit.
        database
            .write(|tx| tx.execute("UPDATE counter SET n = 1", []))
            .await
            .unwrap();
        assert!(!has_been_woken(&parents).await);
    }

    #[tokio::test]
    async fn an_update_or_a_delete_wakes_nobody() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        database
            .write(|tx| tx.execute("INSERT INTO parent VALUES (1)", []))
            .await
            .unwrap();
        let parents = database.inserts("parent");
        database
            .write(|tx| {
                tx.execute("UPDATE parent SET id = 2", [])?;
                tx.execute("DELETE FROM parent", [])
            })
            .await
            .unwrap();
        assert!(!has_been_woken(&parents).await);
    }

    #[tokio::test]
    async fn a_dropped_subscriber_is_forgotten() {
        let scratch = Scratch::new();
        let database = open(&scratch);
        drop(database.inserts("parent"));
        database
            .write(|tx| tx.execute("INSERT INTO parent VALUES (1)", []))
            .await
            .unwrap();
        assert_eq!(database.inserts.subscribers("parent"), 0);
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
        // Refused untouched: not even put in WAL mode.
        let mode: String = Connection::open(&path)
            .unwrap()
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "delete");
    }

    const EXTRA: Migration = Migration {
        name: "0002-extra",
        sql: "CREATE TABLE extra (x INTEGER) STRICT;",
    };

    /// A library's database at version 1, holding 7 in `counter`, and closed.
    fn at_version_1(scratch: &Scratch) -> PathBuf {
        let path = scratch.path().join(FILE);
        drop(open(scratch));
        Connection::open(&path)
            .unwrap()
            .execute("UPDATE counter SET n = 7", [])
            .unwrap();
        path
    }

    /// The names in the database's `backups/`, sorted.
    fn backups(scratch: &Scratch) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(scratch.path().join("backups"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn version_and_extra(path: &Path) -> (i64, bool) {
        let connection = Connection::open(path).unwrap();
        let extra = connection.table_exists(None, "extra").unwrap();
        (migrations::version(&connection).unwrap(), extra)
    }

    #[test]
    fn pending_migrations_copy_the_database_as_it_was_first() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap());

        let copy = scratch.path().join("backups").join("hoard-0001.db");
        assert_eq!(version_and_extra(&copy), (1, false));
        assert_eq!(count(&Connection::open(&copy).unwrap()).unwrap(), 7);
        assert_eq!(version_and_extra(&path), (2, true));
        crate::scratch::assert_mode(&scratch.path().join("backups"), 0o700);
    }

    #[cfg(unix)] // Only Unix has paths of bytes.
    #[test]
    fn a_library_whose_folder_is_not_utf_8_is_copied() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let scratch = Scratch::new();
        let library = scratch.path().join(OsStr::from_bytes(b"\xff"));
        std::fs::create_dir(&library).unwrap();
        let path = library.join(FILE);
        drop(Database::open_with(&path, &[COUNTER]).unwrap());
        drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap());
        let copy = library.join("backups").join("hoard-0001.db");
        assert_eq!(version_and_extra(&copy), (1, false));
    }

    /// What `open` logs, as `serve` writes its log to a pipe.
    fn logged(open: impl FnOnce()) -> Vec<Upgrade> {
        let log = Arc::new(SyncMutex::new(Vec::new()));
        let writer = {
            let log = log.clone();
            move || Log(log.clone())
        };
        let subscriber = tracing_subscriber::fmt()
            .with_writer(writer)
            .with_ansi(false)
            .with_target(false)
            .finish();
        // With one dispatcher alive, tracing asks the thread that first reaches a line
        // whether anyone wants it, and another test's thread has no one; with two, it asks
        // them all.
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        tracing::subscriber::with_default(subscriber, open);
        let log = String::from_utf8(log.lock().unwrap().clone()).unwrap();
        log.lines().filter_map(Upgrade::of_line).collect()
    }

    struct Log(Arc<SyncMutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn an_upgrade_is_logged_as_it_begins_and_as_it_ends() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        let said = logged(|| drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap()));
        assert_eq!(said, [Upgrade::Begins, Upgrade::Ends]);
    }

    #[test]
    fn an_upgrade_that_fails_is_not_logged_as_ended() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        std::fs::write(scratch.path().join("backups"), b"").unwrap();
        let said = logged(|| drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap_err()));
        assert_eq!(said, [Upgrade::Begins]);
    }

    #[test]
    fn a_new_or_an_up_to_date_database_logs_no_upgrade() {
        let scratch = Scratch::new();
        let path = scratch.path().join(FILE);
        let new = logged(|| drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap()));
        assert_eq!(new, []);
        let again = logged(|| drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap()));
        assert_eq!(again, []);
    }

    #[test]
    fn a_new_library_is_not_copied() {
        let scratch = Scratch::new();
        drop(Database::open_with(&scratch.path().join(FILE), &[COUNTER, EXTRA]).unwrap());
        assert!(!scratch.path().join("backups").exists());
    }

    #[test]
    fn a_database_with_nothing_pending_is_not_copied() {
        let scratch = Scratch::new();
        at_version_1(&scratch);
        drop(open(&scratch));
        assert!(!scratch.path().join("backups").exists());
    }

    #[test]
    fn a_database_of_an_unknown_version_is_refused_and_not_copied() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        let refused = |version: i64| {
            Connection::open(&path)
                .unwrap()
                .pragma_update(None, "user_version", version)
                .unwrap();
            let error = Database::open_with(&path, &[COUNTER, EXTRA]).unwrap_err();
            assert!(!scratch.path().join("backups").exists());
            match error {
                OpenError::Migration { source, .. } => source,
                error => panic!("{error}"),
            }
        };
        assert!(matches!(
            refused(3),
            MigrationError::TooNew { found: 3, .. }
        ));
        assert!(matches!(refused(-1), MigrationError::Unknown { found: -1 }));
    }

    #[test]
    fn a_copy_that_cannot_be_written_stops_the_open_before_any_migration() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        std::fs::write(scratch.path().join("backups"), b"").unwrap();
        let error = Database::open_with(&path, &[COUNTER, EXTRA]).unwrap_err();
        assert!(matches!(error, OpenError::Copy { .. }), "{error:?}");
        assert!(error.to_string().contains("copy"), "{error}");
        assert_eq!(version_and_extra(&path), (1, false));
    }

    #[test]
    fn a_copy_that_fails_part_way_leaves_no_temporary_file_or_journal() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        let mut connection = Connection::open(&path).unwrap();
        // More than SQLite's page cache holds, so that the copy is written as it goes.
        connection
            .execute_batch(
                "CREATE TABLE big (b BLOB) STRICT;
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 8)
                 INSERT INTO big SELECT randomblob(1048576) FROM n;",
            )
            .unwrap();
        let folder = scratch.path().join("backups");
        let temporary = folder.join("hoard-0001.db.tmp");
        let journal = folder.join("hoard-0001.db.tmp-journal");
        // Stops the copy once some of it is written, with a journal beside it, as a full
        // disk leaves them.
        connection
            .progress_handler(
                1,
                Some(move || {
                    let there = std::fs::metadata(&temporary).is_ok_and(|file| file.len() > 0);
                    if there {
                        std::fs::write(&journal, b"cut off").unwrap();
                    }
                    there
                }),
            )
            .unwrap();
        let error = copies::write(&connection, &path, 1).unwrap_err();
        assert!(error.to_string().contains("interrupted"), "{error}");
        assert_eq!(backups(&scratch), [""; 0]);
    }

    #[test]
    fn a_copy_that_cannot_take_its_name_leaves_no_temporary_file() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        // A file cannot be renamed onto a directory.
        std::fs::create_dir_all(scratch.path().join("backups").join("hoard-0001.db")).unwrap();
        let error = Database::open_with(&path, &[COUNTER, EXTRA]).unwrap_err();
        assert!(matches!(error, OpenError::Copy { .. }), "{error:?}");
        assert_eq!(backups(&scratch), ["hoard-0001.db"]);
        assert_eq!(version_and_extra(&path), (1, false));
    }

    #[test]
    fn the_copy_just_made_is_kept_though_three_of_higher_versions_are_there() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        let folder = scratch.path().join("backups");
        std::fs::create_dir(&folder).unwrap();
        for name in ["hoard-0002.db", "hoard-0003.db", "hoard-0004.db"] {
            std::fs::write(folder.join(name), b"").unwrap();
        }
        drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap());
        assert_eq!(
            backups(&scratch),
            ["hoard-0001.db", "hoard-0003.db", "hoard-0004.db"]
        );
    }

    #[test]
    fn a_failing_migration_leaves_the_copy_and_nothing_is_pruned() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        let folder = scratch.path().join("backups");
        std::fs::create_dir(&folder).unwrap();
        for name in ["hoard-0002.db", "hoard-0003.db", "hoard-0004.db"] {
            std::fs::write(folder.join(name), b"").unwrap();
        }
        let broken = Migration {
            name: "0002-broken",
            sql: "CREATE TABLE nonsense (",
        };
        let error = Database::open_with(&path, &[COUNTER, broken]).unwrap_err();
        assert!(matches!(error, OpenError::Migration { .. }), "{error:?}");
        assert_eq!(
            backups(&scratch),
            [
                "hoard-0001.db",
                "hoard-0002.db",
                "hoard-0003.db",
                "hoard-0004.db"
            ]
        );
        assert_eq!(version_and_extra(&folder.join("hoard-0001.db")), (1, false));
    }

    #[test]
    fn only_the_three_newest_copies_remain_and_other_files_are_left() {
        let scratch = Scratch::new();
        let path = scratch.path().join(FILE);
        let steps: Vec<_> = [
            "CREATE TABLE a (x INTEGER) STRICT;",
            "CREATE TABLE b (x INTEGER) STRICT;",
            "CREATE TABLE c (x INTEGER) STRICT;",
            "CREATE TABLE d (x INTEGER) STRICT;",
            "CREATE TABLE e (x INTEGER) STRICT;",
        ]
        .map(|sql| Migration { name: "step", sql })
        .into();
        drop(Database::open_with(&path, &steps[..1]).unwrap());
        let folder = scratch.path().join("backups");
        std::fs::create_dir(&folder).unwrap();
        let others = [
            "hoard-.db",
            "hoard-0000.db.bak",
            "hoard-0000.db.tmp",
            "hoard-+1.db",
            "hoard-old.db",
            "notes.txt",
        ];
        for name in others {
            std::fs::write(folder.join(name), b"").unwrap();
        }
        for known in 2..=steps.len() {
            drop(Database::open_with(&path, &steps[..known]).unwrap());
        }
        let mut expected = others.to_vec();
        expected.extend(["hoard-0002.db", "hoard-0003.db", "hoard-0004.db"]);
        expected.sort();
        assert_eq!(backups(&scratch), expected);
    }

    #[test]
    fn copies_are_newest_by_version_number_not_by_name() {
        let scratch = Scratch::new();
        let folder = scratch.path().join("backups");
        std::fs::create_dir(&folder).unwrap();
        for version in ["3", "9999", "10000", "0002", "10"] {
            std::fs::write(folder.join(format!("hoard-{version}.db")), b"").unwrap();
        }
        let made = folder.join("hoard-0002.db");
        copies::prune(&scratch.path().join(FILE), 3, &made).unwrap();
        assert_eq!(
            backups(&scratch),
            ["hoard-0002.db", "hoard-10000.db", "hoard-9999.db"]
        );
    }

    #[test]
    fn a_copy_that_cannot_be_pruned_does_not_stop_the_open() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        let folder = scratch.path().join("backups");
        // A directory under a copy's name cannot be removed as a file, even by root.
        std::fs::create_dir_all(folder.join("hoard-0000.db")).unwrap();
        for name in ["hoard-0002.db", "hoard-0003.db"] {
            std::fs::write(folder.join(name), b"").unwrap();
        }
        drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap());
        assert_eq!(version_and_extra(&path), (2, true));
        assert!(folder.join("hoard-0000.db").exists());
    }

    #[test]
    fn a_copy_replaces_what_an_earlier_run_left_and_leaves_no_temporary_file() {
        let scratch = Scratch::new();
        let path = at_version_1(&scratch);
        let folder = scratch.path().join("backups");
        std::fs::create_dir(&folder).unwrap();
        for name in [
            "hoard-0001.db",
            "hoard-0001.db.tmp",
            "hoard-0001.db.tmp-journal",
        ] {
            std::fs::write(folder.join(name), b"cut off").unwrap();
        }
        drop(Database::open_with(&path, &[COUNTER, EXTRA]).unwrap());
        assert_eq!(backups(&scratch), ["hoard-0001.db"]);
        assert_eq!(version_and_extra(&folder.join("hoard-0001.db")), (1, false));
    }
}
