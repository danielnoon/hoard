//! The Hoard server. The binary in `main.rs` is a thin command line over this library,
//! which the integration tests drive directly.

pub mod accounts;
pub mod api;
pub mod auth;
pub mod blobs;
pub mod collections;
pub mod connections;
pub mod convert;
pub mod db;
pub mod embedded;
pub mod events;
pub mod fields;
pub mod formats;
pub mod ingest;
pub mod invite;
pub mod items;
pub mod jobs;
pub mod library;
pub mod local_endpoint;
pub mod names;
pub mod network;
mod platform;
pub mod probe;
pub mod purge;
pub mod reconcile;
pub mod search;
pub mod tags;
pub mod thumbnails;
pub mod uploads;

/// A scratch directory and a hang bound for tests, here for the integration tests of
/// other crates.
#[doc(hidden)]
pub mod scratch;

use std::fmt;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use api::{AppState, InFlight};
use auth::StrangerKeys;
use blobs::BlobStore;
use connections::Limits;
use db::{CopyError, Database, OpenError};
use events::Events;
use jobs::{Jobs, Runner};
use library::{Identity, Library, LibraryError};
use local_endpoint::{EndpointError, LocalListener};
use network::Sharing;
use thumbnails::Thumbnails;
use uploads::Uploads;

/// What `hoard-server serve` is told.
#[derive(Clone, Debug)]
pub struct ServeOptions {
    /// The library directory, created if missing.
    pub library: PathBuf,
    /// Where the local socket goes, if not in the library directory.
    pub socket: Option<PathBuf>,
    /// Whether to start with the network listener closed.
    pub local_only: bool,
    /// The network listener's port; 0 binds any free port.
    pub port: u16,
    /// Base URLs to advertise in place of probing the host's routes; for tests.
    pub fixed_addresses: Option<Vec<String>>,
}

/// How long requests still in progress when the server is told to stop may take to
/// finish. Any still open after it are dropped.
pub const DRAIN_DEADLINE: Duration = Duration::from_secs(10);

/// How often expired uploads are swept and old pairing codes are pruned while the server
/// runs.
pub const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);

/// How often the blob store is reconciled with the database while the server runs
/// ([`reconcile`]), besides when it opens a library.
pub const RECONCILE_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// A server that holds its library and is listening, but not yet answering.
#[derive(Debug)]
pub struct Server {
    // Fields drop in order: the socket and the database go before the library's lock is
    // released, so a server that takes the lock next never finds this one's socket still
    // answering or its connections still open.
    sharing: Sharing,
    listener: LocalListener,
    blobs: BlobStore,
    thumbnails: Thumbnails,
    events: Events,
    uploads: Uploads,
    in_flight: InFlight,
    jobs: Runner,
    database: Database,
    identity: Identity,
    library_name: Arc<str>,
    strangers: StrangerKeys,
    library: Library,
}

impl Server {
    /// Opens the library, its database (applying any pending migrations), its blob store,
    /// its local socket and, unless `local_only`, its network listener. Once this returns,
    /// connections to either wait for [`Server::run`].
    pub async fn open(options: &ServeOptions) -> Result<Server, StartError> {
        let library = Library::open(&options.library).map_err(StartError::Library)?;
        let path = library.database();
        let database = tokio::task::spawn_blocking(move || Database::open(&path))
            .await
            .expect("opening the database does not panic")
            .map_err(StartError::Database)?;
        let in_database = |source| {
            StartError::Database(OpenError::Sqlite {
                path: library.database(),
                source,
            })
        };
        let identity = database
            .read(library::identity)
            .await
            .map_err(in_database)?;
        let strangers = StrangerKeys::generate().map_err(StartError::Random)?;
        // After the lock, which is what makes clearing the store's half-written files safe.
        let root = library.root().to_owned();
        let blobs = tokio::task::spawn_blocking(move || BlobStore::open(&root))
            .await
            .expect("opening the blob store does not panic")
            .map_err(StartError::Blobs)?;
        let root = library.root().to_owned();
        let thumbnails = tokio::task::spawn_blocking(move || Thumbnails::open(&root))
            .await
            .expect("opening the thumbnails does not panic")
            .map_err(StartError::Derivatives)?;
        let events = Events::new();
        let jobs = Jobs::recover(
            database.clone(),
            jobs::kinds(),
            blobs.clone(),
            thumbnails.clone(),
            events.clone(),
        )
        .await
        .map_err(in_database)?;
        // After the recovery, which may have failed a job of an item that is processing.
        let swept = database
            .write(items::ready::sweep)
            .await
            .map_err(in_database)?;
        if swept != items::ready::Swept::default() {
            tracing::info!(
                "{} processing items whose jobs had ended were made ready, {} refused, {} given \
                 their thumbnails to go on; {} added pages refused",
                swept.ready,
                swept.refused,
                swept.continued,
                swept.pages_refused
            );
        }
        enqueue_reconcile(&database).await.map_err(in_database)?;
        let uploads = Uploads::open(library.root()).map_err(StartError::Uploads)?;
        sweep_and_prune(&uploads, &database, accounts::now()).await;
        let socket = match &options.socket {
            Some(socket) => socket.clone(),
            None => local_endpoint::default_path(library.root()).map_err(|source| {
                StartError::Endpoint(EndpointError::Io {
                    path: library.root().to_owned(),
                    source,
                })
            })?,
        };
        let listener = LocalListener::bind(&socket)
            .await
            .map_err(StartError::Endpoint)?;
        let sharing = Sharing::new(options.port);
        if let Some(addresses) = &options.fixed_addresses {
            sharing.fix_addresses(addresses.clone());
        }
        if !options.local_only {
            sharing.open().await.map_err(StartError::Network)?;
        }
        Ok(Server {
            sharing,
            listener,
            blobs,
            thumbnails,
            events,
            uploads,
            in_flight: InFlight::new(),
            jobs,
            database,
            identity,
            library_name: library::name().into(),
            strangers,
            library,
        })
    }

    /// The library's identity, from its database.
    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn library(&self) -> &Path {
        self.library.root()
    }

    pub fn socket(&self) -> &Path {
        self.listener.path()
    }

    /// How many connections the socket has accepted so far; for tests that must know the
    /// server has taken a connection they made. For tests.
    #[doc(hidden)]
    pub fn accepted(&self) -> tokio::sync::watch::Receiver<u64> {
        self.listener.accepted()
    }

    /// Replaces the server's event hub; for tests that want another keep-alive.
    pub fn with_events(self, events: Events) -> Server {
        Server {
            jobs: self.jobs.with_events(events.clone()),
            events,
            ..self
        }
    }

    /// Names the programs the server's jobs are given. Only `probe` takes its names from
    /// them; `convert` and `thumbnails` run those on the `PATH` whatever is named. For
    /// tests.
    #[doc(hidden)]
    pub fn with_programs(self, programs: probe::Programs) -> Server {
        Server {
            jobs: self.jobs.with_programs(programs),
            ..self
        }
    }

    /// Whether the network listener is open, and where it can be reached.
    pub fn sharing(&self) -> hoard_api::Sharing {
        self.sharing.state()
    }

    /// What the server's handlers share. For tests, which drive the router in process
    /// and add users and devices directly; nothing else calls it.
    pub fn state(&self) -> AppState {
        AppState {
            database: self.database.clone(),
            blobs: self.blobs.clone(),
            thumbnails: self.thumbnails.clone(),
            events: self.events.clone(),
            uploads: self.uploads.clone(),
            sharing: self.sharing.clone(),
            library_name: self.library_name.clone(),
            library_id: self.identity.id.as_str().into(),
            strangers: self.strangers.clone(),
            in_flight: self.in_flight.clone(),
        }
    }

    /// Answers requests, on the socket and on the network listener while it is open, and
    /// works jobs until `shutdown` completes. Then it gives the requests and jobs in
    /// progress up to [`DRAIN_DEADLINE`] to finish, and a step a job began up to
    /// [`jobs::STEP_GRACE`] more, removes the socket, closes the
    /// network listener and releases the library.
    pub async fn run(self, shutdown: impl Future<Output = ()> + Send + 'static) -> io::Result<()> {
        self.run_draining_for(shutdown, DRAIN_DEADLINE).await
    }

    /// [`Server::run`] with another deadline for the requests in progress.
    pub async fn run_draining_for(
        self,
        shutdown: impl Future<Output = ()> + Send + 'static,
        deadline: Duration,
    ) -> io::Result<()> {
        let Server {
            sharing,
            listener,
            blobs,
            thumbnails,
            events,
            uploads,
            in_flight,
            jobs,
            database,
            identity,
            library_name,
            strangers,
            library,
        } = self;
        // Before the start, so that the hub misses none of the first jobs' events.
        let forwarding = events.forward_jobs(jobs.subscribe());
        let jobs = jobs.start();
        let router = api::router(AppState {
            database: database.clone(),
            blobs,
            thumbnails,
            events: events.clone(),
            uploads: uploads.clone(),
            sharing: sharing.clone(),
            library_name,
            library_id: identity.id.into(),
            strangers,
            in_flight: in_flight.clone(),
        });
        sharing
            .serve(router.clone(), Limits::default(), deadline)
            .await;
        let (stopping, stopped) = tokio::sync::watch::channel(None::<tokio::time::Instant>);
        let stopping = std::sync::Arc::new(stopping);
        let told = {
            let stopping = stopping.clone();
            let events = events.clone();
            async move {
                shutdown.await;
                stopping.send_if_modified(|at| {
                    if at.is_none() {
                        *at = Some(tokio::time::Instant::now());
                        true
                    } else {
                        false
                    }
                });
                // Open event streams served in process end now too.
                events.stop();
            }
        };
        let (open, _) = tokio::sync::watch::channel(0);
        let serve = connections::serve(
            listener,
            router,
            // Every connection to the socket is the library's owner's (docs/design/auth.md).
            auth::Peer::Local,
            Limits::default(),
            told,
            deadline,
            open,
        );
        // The jobs stop alongside the requests, with the same deadline.
        let jobs_stopped = tokio::spawn({
            let mut stopped = stopped.clone();
            async move {
                let _ = stopped.wait_for(|at| at.is_some()).await;
                jobs.stop(deadline).await
            }
        });
        // So does the network listener, with its connections.
        let network_stopped = tokio::spawn({
            let mut stopped = stopped.clone();
            async move {
                let _ = stopped.wait_for(|at| at.is_some()).await;
                sharing.stop().await
            }
        });
        // The expired uploads are swept and old pairing codes pruned every hour, until
        // the server stops.
        let sweeping = tokio::spawn({
            let (uploads, database) = (uploads, database.clone());
            let mut stopped = stopped.clone();
            async move {
                let mut hourly = tokio::time::interval(SWEEP_EVERY);
                // The first tick is at once, and the sweep at open has just run.
                hourly.tick().await;
                loop {
                    tokio::select! {
                        _ = hourly.tick() => {}
                        _ = stopped.wait_for(|at| at.is_some()) => break,
                    }
                    sweep_and_prune(&uploads, &database, accounts::now()).await;
                }
            }
        });
        // The blob store is reconciled every day, until the server stops.
        let reconciling = tokio::spawn({
            let database = database.clone();
            let mut stopped = stopped.clone();
            async move {
                let mut daily = tokio::time::interval(RECONCILE_EVERY);
                // The first tick is at once, and opening has just enqueued one.
                daily.tick().await;
                loop {
                    tokio::select! {
                        _ = daily.tick() => {}
                        _ = stopped.wait_for(|at| at.is_some()) => break,
                    }
                    if let Err(error) = enqueue_reconcile(&database).await {
                        tracing::warn!("could not enqueue reconciling the blob store: {error}");
                    }
                }
            }
        });
        // Returns once told to stop and every connection to the socket has ended, within
        // the deadline.
        serve.await;
        match jobs_stopped.await {
            Ok(Ok(())) => {}
            // They are queued again at the next start.
            Ok(Err(error)) => {
                tracing::error!("the jobs cut off by stopping could not be queued again: {error}")
            }
            Err(error) => std::panic::resume_unwind(error.into_panic()),
        }
        forwarding.abort();
        if let Err(error) = sweeping.await {
            std::panic::resume_unwind(error.into_panic());
        }
        if let Err(error) = reconciling.await {
            std::panic::resume_unwind(error.into_panic());
        }
        if let Err(error) = network_stopped.await {
            std::panic::resume_unwind(error.into_panic());
        }
        // Detached handler tasks (commits, upload writes, deleting an item for good,
        // write-and-publish) are waited for within what is left of the deadline before the
        // database closes.
        in_flight.begin_drain();
        let started_stopping = stopping.borrow().unwrap_or_else(tokio::time::Instant::now);
        let remaining = deadline.saturating_sub(started_stopping.elapsed());
        if tokio::time::timeout(remaining, in_flight.wait_empty())
            .await
            .is_err()
        {
            let still = in_flight.count();
            if still > 0 {
                tracing::warn!(
                    "{still} in-flight task(s) still running {}s after stopping; closing database",
                    deadline.as_secs_f32()
                );
            }
        }
        // The socket, and every connection to it, is gone by here, and the network
        // listener is closed with its connections. Work a request dropped at the deadline
        // started, on either, may still hold the database, so it is closed for every
        // handle before the lock goes.
        database.close().await;
        drop(library);
        Ok(())
    }
}

/// Sweeps expired uploads and prunes old pairing codes, logging a warning on failure.
async fn sweep_and_prune(uploads: &Uploads, database: &Database, now: i64) {
    if let Err(error) = uploads.sweep(database, now).await {
        tracing::warn!("could not sweep the expired uploads: {error}");
    }
    if let Err(error) = database
        .write(move |tx| accounts::codes::prune(tx, now))
        .await
    {
        tracing::warn!("could not prune the old pairing codes: {error}");
    }
}

/// Enqueues reconciling the blob store, unless it is queued or running already.
async fn enqueue_reconcile(database: &Database) -> Result<(), rusqlite::Error> {
    database
        .write(|tx| jobs::enqueue_unless_pending(tx, &reconcile::Reconcile).map(drop))
        .await
}

/// Why the server could not start.
#[derive(Debug)]
pub enum StartError {
    Library(LibraryError),
    Database(OpenError),
    /// The operating system gave no random bytes.
    Random(getrandom::Error),
    Blobs(blobs::OpenError),
    Derivatives(io::Error),
    Uploads(io::Error),
    Endpoint(EndpointError),
    Network(network::OpenError),
}

impl StartError {
    /// The reason with an exit status of its own, if this is one: the app that
    /// supervises the server puts it into words (docs/design/server.md).
    pub fn failure(&self) -> Option<hoard_api::serve::ServeFailure> {
        use hoard_api::serve::ServeFailure;
        let not_writable = |error: &io::Error| {
            matches!(
                error.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
            )
            .then_some(ServeFailure::NotWritable)
        };
        match self {
            StartError::Library(LibraryError::InUse { .. }) => Some(ServeFailure::InUse),
            StartError::Library(LibraryError::Open { source, .. }) => not_writable(source),
            StartError::Blobs(blobs::OpenError { source, .. }) => not_writable(source),
            StartError::Derivatives(source) | StartError::Uploads(source) => not_writable(source),
            StartError::Database(OpenError::Migration {
                source: db::migrations::MigrationError::TooNew { .. },
                ..
            }) => Some(ServeFailure::NewerLibrary),
            StartError::Database(OpenError::Sqlite { path, source }) => {
                sqlite_cannot_write(source, &[path])
            }
            StartError::Database(OpenError::Copy { path, source }) => match source {
                CopyError::Io(source) => not_writable(source),
                // The copy is written in its own folder, from the database.
                CopyError::Sqlite(source) => {
                    sqlite_cannot_write(source, &[path, &db::copies_folder(path).join(db::FILE)])
                }
            },
            StartError::Database(_)
            | StartError::Random(_)
            | StartError::Endpoint(_)
            | StartError::Network(_) => None,
        }
    }
}

/// The failure for an error of SQLite's that is about not being able to write, asking of
/// `databases`, each a database's path, whether permissions are why it could not be
/// opened.
fn sqlite_cannot_write(
    error: &rusqlite::Error,
    databases: &[&Path],
) -> Option<hoard_api::serve::ServeFailure> {
    use hoard_api::serve::ServeFailure;
    let rusqlite::Error::SqliteFailure(error, _) = error else {
        return None;
    };
    match error.code {
        rusqlite::ErrorCode::ReadOnly | rusqlite::ErrorCode::PermissionDenied => {
            Some(ServeFailure::NotWritable)
        }
        // SQLite gives this for more than permissions, a lack of descriptors among them.
        rusqlite::ErrorCode::CannotOpen => databases
            .iter()
            .any(|path| database_cannot_be_written(path))
            .then_some(ServeFailure::NotWritable),
        _ => None,
    }
}

/// Whether the permissions of the database's directory, or of one of the files SQLite
/// keeps for the database at `path`, stop it being written.
fn database_cannot_be_written(path: &Path) -> bool {
    let files = ["", "-wal", "-shm"].map(|suffix| {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        PathBuf::from(file)
    });
    platform::cannot_write(path.parent(), &files)
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Library(error) => error.fmt(f),
            StartError::Database(error) => error.fmt(f),
            StartError::Random(error) => write!(f, "no random bytes for a secret: {error}"),
            StartError::Blobs(error) => error.fmt(f),
            StartError::Derivatives(error) => {
                write!(f, "could not open the derivatives directory: {error}")
            }
            StartError::Uploads(error) => {
                write!(f, "could not open the uploads directory: {error}")
            }
            StartError::Endpoint(error) => error.fmt(f),
            StartError::Network(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for StartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StartError::Library(error) => error.source(),
            StartError::Database(error) => error.source(),
            StartError::Random(error) => Some(error),
            StartError::Blobs(error) => error.source(),
            StartError::Derivatives(error) => Some(error),
            StartError::Uploads(error) => Some(error),
            StartError::Endpoint(error) => error.source(),
            StartError::Network(error) => error.source(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::PathBuf;

    use hoard_api::serve::ServeFailure;

    use super::*;
    use crate::db::migrations::MigrationError;
    use crate::scratch::{Scratch, Unwritable};

    fn io_error(kind: io::ErrorKind) -> io::Error {
        io::Error::from(kind)
    }

    fn path() -> PathBuf {
        PathBuf::from("/library")
    }

    #[test]
    fn a_library_in_use_is_in_use() {
        let error = StartError::Library(LibraryError::InUse { path: path() });
        assert_eq!(error.failure(), Some(ServeFailure::InUse));
    }

    #[test]
    fn a_directory_that_cannot_be_written_is_not_writable() {
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::ReadOnlyFilesystem,
        ] {
            let errors = [
                StartError::Library(LibraryError::Open {
                    path: path(),
                    source: io_error(kind),
                }),
                StartError::Blobs(blobs::OpenError {
                    path: path(),
                    source: io_error(kind),
                }),
                StartError::Derivatives(io_error(kind)),
                StartError::Uploads(io_error(kind)),
            ];
            for error in errors {
                assert_eq!(error.failure(), Some(ServeFailure::NotWritable), "{error}");
            }
        }
    }

    #[test]
    fn a_database_that_cannot_be_written_is_not_writable() {
        for code in [rusqlite::ffi::SQLITE_READONLY, rusqlite::ffi::SQLITE_PERM] {
            let error = sqlite_error(path(), code);
            assert_eq!(error.failure(), Some(ServeFailure::NotWritable), "{error}");
        }
    }

    fn sqlite_error(path: PathBuf, code: i32) -> StartError {
        StartError::Database(OpenError::Sqlite {
            path,
            source: rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None),
        })
    }

    /// The reason for SQLite being unable to open the database at `path`.
    fn cannot_open(path: &Path) -> Option<ServeFailure> {
        sqlite_error(path.to_owned(), rusqlite::ffi::SQLITE_CANTOPEN).failure()
    }

    #[test]
    fn a_database_that_cannot_be_opened_in_a_directory_that_cannot_be_written_is_not_writable() {
        let scratch = Scratch::new();
        let database = scratch.path().join("hoard.db");
        let Some(_unwritable) = Unwritable::new(scratch.path()) else {
            return;
        };
        let failure = cannot_open(&database);
        assert_eq!(failure, Some(ServeFailure::NotWritable));
    }

    #[test]
    fn a_database_that_cannot_be_opened_for_its_files_modes_is_not_writable() {
        for name in ["hoard.db", "hoard.db-wal", "hoard.db-shm"] {
            let scratch = Scratch::new();
            let file = scratch.path().join(name);
            fs::write(&file, b"").unwrap();
            let Some(_unwritable) = Unwritable::new(&file) else {
                return;
            };
            let failure = cannot_open(&scratch.path().join("hoard.db"));
            assert_eq!(failure, Some(ServeFailure::NotWritable), "{name}");
        }
    }

    #[test]
    fn a_database_that_cannot_be_opened_where_all_can_be_written_names_no_reason() {
        let scratch = Scratch::new();
        let database = scratch.path().join("hoard.db");
        assert_eq!(cannot_open(&database), None);
        fs::create_dir(&database).unwrap();
        assert_eq!(cannot_open(&database), None);
        // A directory that is not there is not one that cannot be written.
        assert_eq!(
            cannot_open(&scratch.path().join("none").join("hoard.db")),
            None
        );
    }

    #[test]
    fn a_database_from_a_newer_hoard_is_a_newer_library() {
        let error = StartError::Database(OpenError::Migration {
            path: path(),
            source: MigrationError::TooNew {
                found: 99,
                known: 1,
            },
        });
        assert_eq!(error.failure(), Some(ServeFailure::NewerLibrary));
    }

    fn copy_error(path: PathBuf, source: CopyError) -> StartError {
        StartError::Database(OpenError::Copy { path, source })
    }

    fn copy_sqlite_error(path: PathBuf, code: i32) -> StartError {
        let error = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        copy_error(path, CopyError::Sqlite(error))
    }

    #[test]
    fn a_copy_that_cannot_be_written_is_not_writable() {
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::ReadOnlyFilesystem,
        ] {
            let error = copy_error(path(), CopyError::Io(io_error(kind)));
            assert_eq!(error.failure(), Some(ServeFailure::NotWritable), "{error}");
        }
        for code in [rusqlite::ffi::SQLITE_READONLY, rusqlite::ffi::SQLITE_PERM] {
            let error = copy_sqlite_error(path(), code);
            assert_eq!(error.failure(), Some(ServeFailure::NotWritable), "{error}");
        }
        for error in [
            copy_error(
                path(),
                CopyError::Io(io_error(io::ErrorKind::AlreadyExists)),
            ),
            copy_sqlite_error(path(), rusqlite::ffi::SQLITE_FULL),
        ] {
            assert_eq!(error.failure(), None, "{error}");
        }
    }

    #[test]
    fn a_copy_that_cannot_be_opened_in_a_folder_that_cannot_be_written_is_not_writable() {
        let scratch = Scratch::new();
        let database = scratch.path().join("hoard.db");
        let error = || copy_sqlite_error(database.clone(), rusqlite::ffi::SQLITE_CANTOPEN);
        let backups = scratch.path().join("backups");
        fs::create_dir(&backups).unwrap();
        assert_eq!(error().failure(), None);
        let Some(_unwritable) = Unwritable::new(&backups) else {
            return;
        };
        let failure = error().failure();
        assert_eq!(failure, Some(ServeFailure::NotWritable));
    }

    #[test]
    fn any_other_failure_names_no_reason() {
        let errors = [
            StartError::Library(LibraryError::Open {
                path: path(),
                source: io_error(io::ErrorKind::NotADirectory),
            }),
            StartError::Derivatives(io_error(io::ErrorKind::StorageFull)),
            StartError::Database(OpenError::Migration {
                path: path(),
                source: MigrationError::Unknown { found: -1 },
            }),
            StartError::Database(OpenError::Sqlite {
                path: path(),
                source: rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
                    None,
                ),
            }),
            StartError::Database(OpenError::NotWal {
                path: path(),
                mode: "delete".to_owned(),
            }),
        ];
        for error in errors {
            assert_eq!(error.failure(), None, "{error}");
        }
    }
}
