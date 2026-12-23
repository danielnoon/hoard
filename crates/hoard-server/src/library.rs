//! The library directory: everything one server holds lives under it
//! (docs/design/server.md).
//!
//! Opening a library takes its lock, so one library has at most one server. The
//! library's identity is the one row of its database's `library` table.

use std::fmt;
use std::fs::{self, DirBuilder, File, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The lock file's name inside the library directory.
const LOCK_FILE: &str = "server.lock";
/// The local socket's name inside the library directory, unless `--socket` moves it.
pub const SOCKET_FILE: &str = "server.sock";

/// An open library directory. The library stays locked until this is dropped.
#[derive(Debug)]
pub struct Library {
    root: PathBuf,
    /// Holds the library's lock, released by [`Library`]'s `Drop`.
    lock: File,
}

impl Library {
    /// Opens the library at `dir`, creating the directory (readable only by this user)
    /// if it does not exist, and takes its lock.
    pub fn open(dir: &Path) -> Result<Library, LibraryError> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|source| LibraryError::Open {
                path: dir.to_owned(),
                source,
            })?;
        // Absolute from here on, so logs and the socket path do not depend on where the
        // server was started.
        let root = fs::canonicalize(dir).map_err(|source| LibraryError::Open {
            path: dir.to_owned(),
            source,
        })?;
        let lock_path = root.join(LOCK_FILE);
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            // Anyone who could open the file could hold its lock and keep the server out.
            .mode(0o600)
            .open(&lock_path)
            .map_err(|source| LibraryError::Open {
                path: lock_path.clone(),
                source,
            })?;
        match lock.try_lock() {
            Ok(()) => Ok(Library { root, lock }),
            Err(TryLockError::WouldBlock) => Err(LibraryError::InUse { path: root }),
            Err(TryLockError::Error(source)) => Err(LibraryError::Open {
                path: lock_path,
                source,
            }),
        }
    }

    /// The library directory, absolute.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The library's database.
    pub fn database(&self) -> PathBuf {
        self.root.join(crate::db::FILE)
    }

    /// Where the local socket is when `--socket` does not say otherwise.
    pub fn default_socket(&self) -> PathBuf {
        self.root.join(SOCKET_FILE)
    }
}

impl Drop for Library {
    /// Unlocks the file rather than leaving that to its close. The lock belongs to the open
    /// file, which a child process being spawned holds a copy of until it runs its program:
    /// closing this copy alone would leave the library locked until then.
    fn drop(&mut self) {
        // Closing the file, which follows, is what is left if this fails.
        let _ = self.lock.unlock();
    }
}

/// Who the library is: the one row of the `library` table, written by migration 0001
/// when the library was created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// A random 128-bit ID as 32 lowercase hex characters.
    pub id: String,
    /// Milliseconds since the Unix epoch, UTC.
    pub created_at: i64,
}

/// Reads the library's identity.
pub fn identity(connection: &rusqlite::Connection) -> rusqlite::Result<Identity> {
    connection.query_row("SELECT id, created_at FROM library", [], |row| {
        Ok(Identity {
            id: row.get(0)?,
            created_at: row.get(1)?,
        })
    })
}

/// The library's name when nothing better is known.
pub const FALLBACK_NAME: &str = "Hoard";

/// The library's name: the host's name, until Library Settings can change it
/// (docs/design/interaction.md).
pub fn name() -> String {
    name_from(fs::read_to_string("/proc/sys/kernel/hostname"))
}

/// The name from the host name file's contents, or [`FALLBACK_NAME`] if it could not be
/// read or is blank.
fn name_from(read: io::Result<String>) -> String {
    match read {
        Ok(text) if !text.trim().is_empty() => text.trim().to_owned(),
        _ => FALLBACK_NAME.to_owned(),
    }
}

/// Why a library could not be opened.
#[derive(Debug)]
pub enum LibraryError {
    /// The directory or its lock file could not be created or opened.
    Open { path: PathBuf, source: io::Error },
    /// Another server holds the library's lock.
    InUse { path: PathBuf },
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibraryError::Open { path, source } => {
                write!(
                    f,
                    "could not open the library at {}: {source}",
                    path.display()
                )
            }
            LibraryError::InUse { path } => write!(
                f,
                "the library at {} is in use by another server",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LibraryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LibraryError::Open { source, .. } => Some(source),
            LibraryError::InUse { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::scratch::Scratch;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn creates_a_missing_directory_for_this_user_only() {
        let scratch = Scratch::new();
        let dir = scratch.path().join("new").join("library");
        let library = Library::open(&dir).unwrap();
        assert!(dir.is_dir());
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(library.root(), fs::canonicalize(&dir).unwrap());
    }

    #[test]
    fn opens_an_existing_directory_without_touching_its_mode() {
        let scratch = Scratch::new();
        fs::set_permissions(scratch.path(), fs::Permissions::from_mode(0o750)).unwrap();
        Library::open(scratch.path()).unwrap();
        assert_eq!(mode(scratch.path()), 0o750);
    }

    #[test]
    fn the_lock_file_is_for_this_user_only() {
        // Anyone who can open the lock file can hold its lock and keep the server out.
        let scratch = Scratch::new();
        fs::set_permissions(scratch.path(), fs::Permissions::from_mode(0o755)).unwrap();
        Library::open(scratch.path()).unwrap();
        assert_eq!(mode(&scratch.path().join("server.lock")), 0o600);
    }

    #[test]
    fn the_socket_is_in_the_library_by_default() {
        let scratch = Scratch::new();
        let library = Library::open(scratch.path()).unwrap();
        assert_eq!(library.default_socket(), library.root().join("server.sock"));
    }

    #[test]
    fn a_second_open_fails_while_the_first_is_held() {
        let scratch = Scratch::new();
        let _first = Library::open(scratch.path()).unwrap();
        let second = Library::open(scratch.path()).unwrap_err();
        assert!(matches!(second, LibraryError::InUse { .. }), "{second:?}");
        assert!(second.to_string().contains("in use"));
    }

    #[test]
    fn the_lock_is_released_on_drop() {
        let scratch = Scratch::new();
        drop(Library::open(scratch.path()).unwrap());
        Library::open(scratch.path()).unwrap();
    }

    #[test]
    fn the_lock_is_released_on_drop_though_a_copy_of_its_file_is_open() {
        // As a child process holds one between its fork and its exec.
        let scratch = Scratch::new();
        let library = Library::open(scratch.path()).unwrap();
        let _copy = library.lock.try_clone().unwrap();
        drop(library);
        Library::open(scratch.path()).unwrap();
    }

    fn new_database() -> rusqlite::Connection {
        let mut connection = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrations::migrate(&mut connection, crate::db::migrations::MIGRATIONS).unwrap();
        connection
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    #[test]
    fn a_new_library_gets_a_random_id_and_its_creation_time() {
        let before = now_ms();
        let identity = identity(&new_database()).unwrap();
        let after = now_ms();
        assert_eq!(identity.id.len(), 32, "{identity:?}");
        assert!(
            identity
                .id
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{identity:?}"
        );
        // SQLite's clock is read as a fraction of a second and rounded to a millisecond.
        assert!(
            (before - 1..=after + 1).contains(&identity.created_at),
            "{before} <= {} <= {after}",
            identity.created_at
        );
        assert_ne!(identity.id, super::identity(&new_database()).unwrap().id);
    }

    #[test]
    fn the_library_table_holds_one_row_only() {
        let connection = new_database();
        let error = connection
            .execute(
                "INSERT INTO library (only, id, created_at) \
                 VALUES (2, '0123456789abcdef0123456789abcdef', 0)",
                [],
            )
            .unwrap_err();
        assert!(error.to_string().contains("CHECK"), "{error}");
    }

    #[test]
    fn the_name_is_the_host_name_trimmed() {
        assert_eq!(name_from(Ok("lounge\n".to_owned())), "lounge");
    }

    #[test]
    fn a_blank_or_unreadable_host_name_gives_the_fallback_name() {
        assert_eq!(name_from(Ok(String::new())), FALLBACK_NAME);
        assert_eq!(name_from(Ok(" \n".to_owned())), FALLBACK_NAME);
        assert_eq!(
            name_from(Err(io::Error::from(io::ErrorKind::NotFound))),
            FALLBACK_NAME
        );
    }

    #[test]
    fn a_file_in_the_way_is_an_error() {
        let scratch = Scratch::new();
        let file = scratch.path().join("file");
        fs::write(&file, "").unwrap();
        let error = Library::open(&file).unwrap_err();
        assert!(matches!(error, LibraryError::Open { .. }), "{error:?}");
    }
}
