//! The operating system's calls on Windows.
//!
//! No file or directory is given permissions of its own: a library has those of the folder
//! it is in (docs/design/server.md, "On Windows").

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::FileExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetDiskFreeSpaceExW, GetFileInformationByHandle,
};
use windows_sys::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW,
};

/// Makes the directory `path`, and those it is in. One already there is left as it is.
pub(crate) fn private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

/// Does nothing: a file has its folder's permissions.
pub(crate) fn private_file(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

/// Opens the file at `path` to make it durable or set its times, both of which take a
/// handle that may write.
pub(crate) fn open_to_sync(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).open(path)
}

/// Does nothing: a read-only file cannot be renamed over or removed as on Unix.
pub(crate) fn make_read_only(_file: &File) -> io::Result<()> {
    Ok(())
}

/// Does nothing: Windows has no way to make a directory's entries durable.
pub(crate) fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Whether the file at `path` has no other name.
pub(crate) fn has_one_name(path: &Path, _metadata: &Metadata) -> io::Result<bool> {
    Ok(information(path)?.nNumberOfLinks == 1)
}

/// What tells the file at `path` from another put in its place.
#[cfg(test)]
pub(crate) fn file_id(path: &Path) -> u64 {
    let information = information(path).unwrap();
    u64::from(information.nFileIndexHigh) << 32 | u64::from(information.nFileIndexLow)
}

/// What Windows says of the file at `path`.
fn information(path: &Path) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let file = File::open(path)?;
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for as long as `file` lives, which is past the call, and
    // `information` is a place to write the structure the call fills.
    let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(information)
}

/// Writes all of `bytes` into `file` from `offset`.
pub(crate) fn write_all_at(file: &File, mut bytes: &[u8], mut offset: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, offset) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                bytes = &bytes[n..];
                offset += n as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// The bytes this user may still write to the disk `dir` is on, a quota included.
pub(crate) fn free_space(dir: &Path) -> io::Result<u64> {
    let dir: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0u64;
    // SAFETY: `dir` ends in a NUL and outlives the call, `available` is a place to write a
    // number, and the call takes null for the two numbers not asked for.
    let read = unsafe { GetDiskFreeSpaceExW(dir.as_ptr(), &mut available, null_mut(), null_mut()) };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(available)
}

/// The machine's name, as the system has it.
pub(crate) fn host_name() -> io::Result<String> {
    // A DNS label is 63 characters at most; this has room for one and its NUL to spare.
    let mut name = [0u16; 256];
    let mut length = name.len() as u32;
    // SAFETY: `name` has room for the `length` characters the call is told of, and `length`
    // is a place to write how many it wrote.
    let read = unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            name.as_mut_ptr(),
            &mut length,
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf16_lossy(&name[..length as usize]))
}

/// Whether permissions stop `directory`, or one of `files` in it, being written: tried, by
/// opening each file to write and by making a file in the directory, since what an access
/// list grants cannot be read off it simply. What is not there is not what stops the
/// writing.
pub(crate) fn cannot_write(directory: Option<&Path>, files: &[PathBuf]) -> bool {
    let refused = |result: io::Result<File>| {
        result.is_err_and(|error| {
            matches!(
                error.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
            )
        })
    };
    // Opening a directory as a file is refused too, whatever its permissions.
    let files = files.iter().filter(|file| file.is_file());
    let mut files = files.map(|file| OpenOptions::new().read(true).write(true).open(file));
    files.any(refused)
        || directory.is_some_and(|directory| {
            let probe = directory.join(format!("hoard-can-write-{}.tmp", std::process::id()));
            let made = OpenOptions::new().write(true).create_new(true).open(&probe);
            if made.is_ok() {
                let _ = fs::remove_file(&probe);
            }
            refused(made)
        })
}

/// `path` as SQLite takes one in a statement: its text.
pub(crate) fn sqlite_path(path: &Path) -> io::Result<&[u8]> {
    path.to_str().map(str::as_bytes).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not Unicode", path.display()),
        )
    })
}
