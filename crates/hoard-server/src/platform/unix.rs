//! The operating system's calls on Unix.

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt as _};
use std::path::{Path, PathBuf};

use rustix::fs::{Access, access};

/// Makes the directory `path`, and those it is in, for this user only. One already there is
/// left as it is.
pub(crate) fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// Has a file that `options` creates be for this user only.
pub(crate) fn private_file(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

/// Opens the file at `path` to make it durable or set its times. Its owner may do both
/// through a read-only handle, whatever the file's mode.
pub(crate) fn open_to_sync(path: &Path) -> io::Result<File> {
    File::open(path)
}

/// Marks a file as never to be written again.
pub(crate) fn make_read_only(file: &File) -> io::Result<()> {
    file.set_permissions(Permissions::from_mode(0o400))
}

/// Makes what was created, renamed or removed in `dir` durable.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Whether the file at `path`, whose metadata is `metadata`, has no other name.
pub(crate) fn has_one_name(_path: &Path, metadata: &Metadata) -> io::Result<bool> {
    Ok(metadata.nlink() == 1)
}

/// What tells the file at `path` from another put in its place.
#[cfg(test)]
pub(crate) fn file_id(path: &Path) -> u64 {
    fs::metadata(path).unwrap().ino()
}

/// Writes all of `bytes` into `file` from `offset`.
pub(crate) fn write_all_at(file: &File, bytes: &[u8], offset: u64) -> io::Result<()> {
    file.write_all_at(bytes, offset)
}

/// The bytes this user may still write to the disk `dir` is on.
pub(crate) fn free_space(dir: &Path) -> io::Result<u64> {
    let stat = rustix::fs::statvfs(dir)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// The machine's name, as the system has it.
pub(crate) fn host_name() -> io::Result<String> {
    fs::read_to_string("/proc/sys/kernel/hostname")
}

/// Whether permissions stop `directory`, or one of `files` in it, being written. What is
/// not there is not what stops the writing. Asking opens no file.
pub(crate) fn cannot_write(directory: Option<&Path>, files: &[PathBuf]) -> bool {
    let refused = |path: &Path, wanted| {
        access(path, wanted).is_err_and(|error| error != rustix::io::Errno::NOENT)
    };
    directory.is_some_and(|directory| refused(directory, Access::WRITE_OK | Access::EXEC_OK))
        || files
            .iter()
            .any(|file| refused(file, Access::READ_OK | Access::WRITE_OK))
}

/// `path` as SQLite takes one in a statement: its bytes, UTF-8 or not.
pub(crate) fn sqlite_path(path: &Path) -> io::Result<&[u8]> {
    Ok(path.as_os_str().as_bytes())
}
