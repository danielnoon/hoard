//! The local endpoint: how the desktop app on the same machine reaches the server
//! without pairing (docs/design/auth.md).
//!
//! This is the only module that knows the endpoint is a Unix socket. A Windows build
//! would give this module a named pipe and leave the rest of the server alone
//! (docs/design/server.md).
//!
//! The socket is created readable and writable by this user only, before it accepts
//! connections, which is what lets the server trust whoever connects as the library's
//! owner.

use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use tokio::net::{UnixListener, UnixSocket, UnixStream, unix::SocketAddr};

/// The longest socket path Linux accepts, in bytes: `sun_path` holds 108, with a
/// terminating NUL.
pub const MAX_PATH_BYTES: usize = 107;

/// Connections waiting to be accepted before the kernel refuses more.
const BACKLOG: u32 = 128;

/// A listening local socket. The socket file is removed when this is dropped.
#[derive(Debug)]
pub struct LocalListener {
    listener: UnixListener,
    path: PathBuf,
    /// Device and inode of the socket file this listener created, so that drop removes
    /// only that file and never one that has since replaced it.
    identity: (u64, u64),
    /// How many connections it has accepted, for [`LocalListener::accepted`].
    accepted: tokio::sync::watch::Sender<u64>,
}

impl LocalListener {
    /// Creates the socket at `path` and starts listening. Must be called inside a tokio
    /// runtime.
    ///
    /// A socket file left at `path` by a server that has gone is replaced. A socket
    /// something still answers on, or any other file, is left alone and is an error.
    pub fn bind(path: &Path) -> Result<LocalListener, EndpointError> {
        if path.as_os_str().len() > MAX_PATH_BYTES {
            return Err(EndpointError::PathTooLong {
                path: path.to_owned(),
            });
        }
        let io = |source| EndpointError::Io {
            path: path.to_owned(),
            source,
        };
        clear_stale(path)?;
        let socket = UnixSocket::new_stream().map_err(io)?;
        socket.bind(path).map_err(io)?;
        // The file is ours from here on, so a failure below removes it again. Until
        // `listen`, connecting is refused, so nobody connects before the mode is set.
        let listening = (|| {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
            let metadata = fs::symlink_metadata(path)?;
            let listener = socket.listen(BACKLOG)?;
            Ok((listener, (metadata.dev(), metadata.ino())))
        })();
        match listening {
            Ok((listener, identity)) => Ok(LocalListener {
                listener,
                path: path.to_owned(),
                identity,
                accepted: tokio::sync::watch::Sender::new(0),
            }),
            Err(source) => {
                let _ = fs::remove_file(path);
                Err(io(source))
            }
        }
    }

    /// Where the socket is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// How many connections the listener has accepted, as a test waits for one it made
    /// to be taken by the server. For tests.
    #[doc(hidden)]
    pub fn accepted(&self) -> tokio::sync::watch::Receiver<u64> {
        self.accepted.subscribe()
    }
}

impl Drop for LocalListener {
    fn drop(&mut self) {
        let still_ours = fs::symlink_metadata(&self.path)
            .is_ok_and(|metadata| (metadata.dev(), metadata.ino()) == self.identity);
        if still_ours {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl axum::serve::Listener for LocalListener {
    type Io = UnixStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        // axum's own implementation logs and retries a failed accept.
        let accepted = axum::serve::Listener::accept(&mut self.listener).await;
        self.accepted.send_modify(|accepted| *accepted += 1);
        accepted
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}

/// Every connection to the local socket is the library's owner's (docs/design/auth.md).
impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, LocalListener>>
    for crate::auth::Peer
{
    fn connect_info(_: axum::serve::IncomingStream<'_, LocalListener>) -> Self {
        crate::auth::Peer::Local
    }
}

/// Removes a socket file at `path` that nothing answers on any more. Leaves a live
/// socket or any other kind of file alone and says why.
fn clear_stale(path: &Path) -> Result<(), EndpointError> {
    let io = |source| EndpointError::Io {
        path: path.to_owned(),
        source,
    };
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io(error)),
    };
    if !metadata.file_type().is_socket() {
        return Err(EndpointError::NotASocket {
            path: path.to_owned(),
        });
    }
    match std::os::unix::net::UnixStream::connect(path) {
        Ok(_) => Err(EndpointError::InUse {
            path: path.to_owned(),
        }),
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
            match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(io(error)),
            }
        }
        Err(error) => Err(io(error)),
    }
}

/// Why the local endpoint could not be opened.
#[derive(Debug)]
pub enum EndpointError {
    /// The path is longer than a Unix socket path can be.
    PathTooLong { path: PathBuf },
    /// Something is listening on the socket already.
    InUse { path: PathBuf },
    /// A file that is not a socket is in the way.
    NotASocket { path: PathBuf },
    /// The operating system refused.
    Io { path: PathBuf, source: io::Error },
}

impl fmt::Display for EndpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EndpointError::PathTooLong { path } => write!(
                f,
                "the socket path {} is {} bytes long, and a socket path can be at most \
                 {MAX_PATH_BYTES}; choose a shorter one with --socket",
                path.display(),
                path.as_os_str().len()
            ),
            EndpointError::InUse { path } => write!(
                f,
                "another server is already listening on {}",
                path.display()
            ),
            EndpointError::NotASocket { path } => write!(
                f,
                "{} is in the way of the socket and is not one; move it or choose another \
                 path with --socket",
                path.display()
            ),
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

#[cfg(test)]
mod tests {
    use std::os::unix::net;

    use super::*;
    use crate::scratch::Scratch;

    #[tokio::test]
    async fn listens_on_a_socket_only_this_user_can_open() {
        let scratch = Scratch::new();
        let path = scratch.path().join("server.sock");
        let listener = LocalListener::bind(&path).unwrap();
        assert_eq!(listener.path(), path);
        let metadata = fs::symlink_metadata(&path).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        UnixStream::connect(&path).await.unwrap();
    }

    #[tokio::test]
    async fn a_path_too_long_is_refused_naming_the_option() {
        let scratch = Scratch::new();
        let path = scratch.path().join("s".repeat(MAX_PATH_BYTES));
        let error = LocalListener::bind(&path).unwrap_err();
        assert!(
            matches!(error, EndpointError::PathTooLong { .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("--socket"));
    }

    #[tokio::test]
    async fn a_socket_left_by_a_server_that_has_gone_is_replaced() {
        let scratch = Scratch::new();
        let path = scratch.path().join("server.sock");
        // Dropping a listener leaves its socket file behind, as a killed server does.
        drop(net::UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        let _listener = LocalListener::bind(&path).unwrap();
        UnixStream::connect(&path).await.unwrap();
    }

    #[tokio::test]
    async fn a_socket_still_answering_is_left_alone() {
        let scratch = Scratch::new();
        let path = scratch.path().join("server.sock");
        let _other = net::UnixListener::bind(&path).unwrap();
        let error = LocalListener::bind(&path).unwrap_err();
        assert!(matches!(error, EndpointError::InUse { .. }), "{error:?}");
        net::UnixStream::connect(&path).unwrap();
    }

    #[tokio::test]
    async fn a_file_in_the_way_is_left_alone() {
        let scratch = Scratch::new();
        let path = scratch.path().join("server.sock");
        fs::write(&path, "keep me").unwrap();
        let error = LocalListener::bind(&path).unwrap_err();
        assert!(
            matches!(error, EndpointError::NotASocket { .. }),
            "{error:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep me");
    }

    #[tokio::test]
    async fn the_socket_file_is_removed_on_drop() {
        let scratch = Scratch::new();
        let path = scratch.path().join("server.sock");
        drop(LocalListener::bind(&path).unwrap());
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn drop_leaves_a_socket_that_has_replaced_ours() {
        let scratch = Scratch::new();
        let path = scratch.path().join("server.sock");
        let ours = LocalListener::bind(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let _theirs = net::UnixListener::bind(&path).unwrap();
        drop(ours);
        net::UnixStream::connect(&path).unwrap();
    }
}
