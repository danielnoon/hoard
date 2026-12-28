//! Hoard's local endpoint on Windows: a named pipe that only its own user can open, for the
//! server, which listens on it, and its clients, which check whose pipe they reached before
//! they send a byte (docs/design/windows.md, "The local pipe").
//!
//! Empty on every other system, where the endpoint is a Unix socket.
#![cfg(windows)]

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

mod listen;
mod open;
mod user;

pub use listen::{Listener, Server};
pub use open::{Client, PipeServer, cancel, is_busy, open};

/// What every pipe's name on this machine starts with.
pub const PREFIX: &str = r"\\.\pipe\";

/// Whether `name` can be a pipe's on this machine: anything else would be opened as a file.
/// So would a name with a separator after [`PREFIX`], since Windows resolves a `..` in it.
pub fn is_pipe(name: &OsStr) -> bool {
    name.as_encoded_bytes()
        .strip_prefix(PREFIX.as_bytes())
        .is_some_and(|rest| !rest.is_empty() && !rest.iter().any(|c| matches!(c, b'\\' | b'/')))
}

/// The name of the pipe of the library at `library`, which must be there: `\\.\pipe\hoard-`
/// and the first 32 hex digits of the BLAKE3 hash of its canonical path, in UTF-16.
///
/// A pipe's name is short and holds no path of its own, and every spelling of the library's
/// path gives the same one.
pub fn name(library: &Path) -> io::Result<OsString> {
    let path = std::fs::canonicalize(library)?;
    let mut hasher = blake3::Hasher::new();
    for unit in path.as_os_str().encode_wide() {
        hasher.update(&unit.to_le_bytes());
    }
    let hash = hasher.finalize().to_hex();
    Ok(format!("{PREFIX}hoard-{}", &hash[..32]).into())
}

/// The error the last call to Windows left, for a call that says only that it failed.
fn check(result: windows_sys::core::BOOL) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
