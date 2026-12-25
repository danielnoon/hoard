//! The copies of the database made before it is migrated (docs/design/server.md,
//! "Migrations").

use std::fmt;
use std::fs::{self, DirBuilder, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

/// How many copies are kept: the one just made and those of the highest versions.
pub(crate) const KEPT: usize = 3;

/// The folder the copies of the database at `database` go in.
pub(crate) fn folder(database: &Path) -> PathBuf {
    database.with_file_name("backups")
}

/// Writes a copy of the database at `database`, which is at `version` and open as
/// `connection`, and returns the copy's path. The copy is written under a temporary name
/// and renamed once it is on disk, so one under its own name is whole.
pub(crate) fn write(
    connection: &Connection,
    database: &Path,
    version: i64,
) -> Result<PathBuf, CopyError> {
    let folder = folder(database);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)?;
    let copy = folder.join(format!("hoard-{version:04}.db"));
    let temporary = copy.with_extension("db.tmp");
    let mut journal = temporary.clone().into_os_string();
    journal.push("-journal");
    let leftovers = [temporary.as_path(), Path::new(&journal)];
    // `VACUUM INTO` refuses a file that is there, such as one a crash left.
    for leftover in leftovers {
        remove_if_there(leftover)?;
    }
    write_under(connection, &temporary, &copy).inspect_err(|_| {
        // What is half written may hold all the space that was free. The error to
        // report is the copy's, whether or not this works.
        for leftover in leftovers {
            let _ = remove_if_there(leftover);
        }
    })?;
    File::open(&folder)?.sync_all()?;
    // The folder's own entry, when it was just made. An empty parent is the current
    // directory.
    let parent = folder.parent().filter(|parent| *parent != Path::new(""));
    File::open(parent.unwrap_or(Path::new(".")))?.sync_all()?;
    Ok(copy)
}

/// Writes the copy to `temporary`, syncs it and renames it to `copy`.
fn write_under(connection: &Connection, temporary: &Path, copy: &Path) -> Result<(), CopyError> {
    // The cast keeps the bytes of a path that is not UTF-8.
    connection.execute(
        "VACUUM INTO CAST(?1 AS TEXT)",
        [temporary.as_os_str().as_bytes()],
    )?;
    File::open(temporary)?.sync_all()?;
    Ok(fs::rename(temporary, copy)?)
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Removes copies until `kept` remain: `made`, whatever its version, and those of the
/// highest versions. A file whose name is not a copy's is left alone.
pub(crate) fn prune(database: &Path, kept: usize, made: &Path) -> io::Result<()> {
    let mut copies = Vec::new();
    for entry in fs::read_dir(folder(database))? {
        let entry = entry?;
        if entry.path() != made
            && let Some(version) = entry.file_name().to_str().and_then(version_of)
        {
            copies.push((version, entry.path()));
        }
    }
    copies.sort_by(|a, b| b.cmp(a));
    for (_, path) in copies.into_iter().skip(kept.saturating_sub(1)) {
        fs::remove_file(path)?;
    }
    Ok(())
}

/// The version in a copy's name, `hoard-<digits>.db`.
fn version_of(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("hoard-")?.strip_suffix(".db")?;
    // `parse` alone would take a leading `+`.
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Why the copy of the database could not be written.
#[derive(Debug)]
pub enum CopyError {
    Io(io::Error),
    Sqlite(rusqlite::Error),
}

impl From<io::Error> for CopyError {
    fn from(error: io::Error) -> Self {
        CopyError::Io(error)
    }
}

impl From<rusqlite::Error> for CopyError {
    fn from(error: rusqlite::Error) -> Self {
        CopyError::Sqlite(error)
    }
}

impl fmt::Display for CopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason: &dyn fmt::Display = match self {
            CopyError::Io(error) => error,
            CopyError::Sqlite(error) => error,
        };
        write!(
            f,
            "the copy made before migrating could not be written: {reason}"
        )
    }
}

impl std::error::Error for CopyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CopyError::Io(error) => Some(error),
            CopyError::Sqlite(error) => Some(error),
        }
    }
}
