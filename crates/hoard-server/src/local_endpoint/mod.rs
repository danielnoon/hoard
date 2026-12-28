//! The local endpoint: how the desktop app on the same machine reaches the server
//! without pairing (docs/design/auth.md).
//!
//! This is the only module that knows what the endpoint is: a Unix socket, or a named pipe
//! on Windows (docs/design/server.md). Either can be opened by the server's own user only,
//! which is what lets the server trust whoever connects as the library's owner.

use std::fmt;
use std::io;
use std::path::PathBuf;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{LocalListener, LocalStream, connect, default_path};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{LocalListener, LocalStream, connect, default_path};

/// Why the local endpoint could not be opened.
#[derive(Debug)]
pub enum EndpointError {
    /// The path is longer than a Unix socket path can be.
    #[cfg(unix)]
    PathTooLong { path: PathBuf },
    /// Something is listening there already.
    InUse { path: PathBuf },
    /// A file that is not a socket is in the way.
    #[cfg(unix)]
    NotASocket { path: PathBuf },
    /// The path is not one of a pipe on this machine.
    #[cfg(windows)]
    NotAPipe { path: PathBuf },
    /// The operating system refused.
    Io { path: PathBuf, source: io::Error },
}

impl fmt::Display for EndpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(unix)]
            EndpointError::PathTooLong { path } => write!(
                f,
                "the socket path {} is {} bytes long, and a socket path can be at most \
                 {}; choose a shorter one with --socket",
                path.display(),
                path.as_os_str().len(),
                unix::MAX_PATH_BYTES
            ),
            EndpointError::InUse { path } => write!(
                f,
                "another server is already listening on {}",
                path.display()
            ),
            #[cfg(unix)]
            EndpointError::NotASocket { path } => write!(
                f,
                "{} is in the way of the socket and is not one; move it or choose another \
                 path with --socket",
                path.display()
            ),
            #[cfg(windows)]
            EndpointError::NotAPipe { path } => windows::not_a_pipe(path).fmt(f),
            EndpointError::Io { path, source } => {
                write!(f, "could not listen on {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for EndpointError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            EndpointError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
