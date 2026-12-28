//! The local endpoint on Windows: a named pipe, whose access list and checks are
//! `hoard_pipe`'s (docs/design/windows.md, "The local pipe").

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hoard_pipe::{Listener, PipeServer};
use tokio::time::Instant;

use super::EndpointError;

/// How long [`LocalListener::bind`] waits for a name that is taken. A pipe's name lives until
/// the last of its server's handles is closed, so a server started again at once can meet the
/// one before it on its way out.
const NAME_FREED_WITHIN: Duration = Duration::from_secs(5);

/// How long [`connect`] waits while other clients take every instance of the pipe.
const BUSY_FOR: Duration = Duration::from_secs(5);

/// A client's end of a connection to the local endpoint.
pub type LocalStream = hoard_pipe::Client;

/// Connects to the server listening at `path`, whose pipe must be this user's.
pub async fn connect(path: &Path) -> io::Result<LocalStream> {
    if !hoard_pipe::is_pipe(path.as_os_str()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            not_a_pipe(path),
        ));
    }
    hoard_pipe::open(path.as_os_str(), &PipeServer::SameUser, BUSY_FOR).await
}

/// Where the endpoint of the library at `library` is when `--socket` does not say
/// otherwise. A library that is not there has none, which is [`io::ErrorKind::NotFound`].
pub fn default_path(library: &Path) -> io::Result<PathBuf> {
    hoard_pipe::name(library).map(PathBuf::from)
}

/// What is wrong with a `path` that no pipe can have.
pub(super) fn not_a_pipe(path: &Path) -> String {
    format!(
        "{} is not the name of a pipe, which begins {} and has no other \\ or /; give another with --socket",
        path.display(),
        hoard_pipe::PREFIX
    )
}

/// A listening local pipe. Its name is free again once this and every connection it accepted
/// are gone.
#[derive(Debug)]
pub struct LocalListener {
    listener: Listener,
    path: PathBuf,
    /// How many connections it has accepted, for [`LocalListener::accepted`].
    accepted: tokio::sync::watch::Sender<u64>,
}

impl LocalListener {
    /// Creates the pipe named `path` and starts listening. Must be called inside a tokio
    /// runtime.
    ///
    /// A name that is taken is waited for a while, then is an error. The library's lock is
    /// held by now, so that is no other server of the same library's.
    pub async fn bind(path: &Path) -> Result<LocalListener, EndpointError> {
        if !hoard_pipe::is_pipe(path.as_os_str()) {
            return Err(EndpointError::NotAPipe {
                path: path.to_owned(),
            });
        }
        let deadline = Instant::now() + NAME_FREED_WITHIN;
        loop {
            match Listener::first(path.as_os_str()) {
                Ok(listener) => {
                    return Ok(LocalListener {
                        listener,
                        path: path.to_owned(),
                        accepted: tokio::sync::watch::Sender::new(0),
                    });
                }
                // How Windows says that a pipe of that name is there.
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    if Instant::now() >= deadline {
                        return Err(EndpointError::InUse {
                            path: path.to_owned(),
                        });
                    }
                }
                Err(source) => {
                    return Err(EndpointError::Io {
                        path: path.to_owned(),
                        source,
                    });
                }
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that a pipe's name is free; the deadline above bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Which pipe it is.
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

impl axum::serve::Listener for LocalListener {
    type Io = hoard_pipe::Server;
    type Addr = ();

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let accepted = self.listener.accept().await;
        self.accepted.send_modify(|accepted| *accepted += 1);
        (accepted, ())
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;

    use axum::serve::Listener as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use windows_sys::Win32::System::Pipes::GetNamedPipeHandleStateW;

    use super::*;
    use crate::scratch::{HANG, Scratch};

    fn a_name(scratch: &Scratch) -> PathBuf {
        default_path(scratch.path()).unwrap()
    }

    #[tokio::test]
    async fn listens_on_the_librarys_own_pipe() {
        let scratch = Scratch::new();
        let path = a_name(&scratch);
        let mut listener = LocalListener::bind(&path).await.unwrap();
        assert_eq!(listener.path(), path);
        let accepted = listener.accepted();
        let mut client = connect(&path).await.unwrap();
        let (mut server, ()) = listener.accept().await;
        assert_eq!(*accepted.borrow(), 1);
        client.write_all(b"hello").await.unwrap();
        let mut read = [0; 5];
        server.read_exact(&mut read).await.unwrap();
        assert_eq!(&read, b"hello");
    }

    #[test]
    fn a_library_that_is_not_there_has_no_pipe() {
        let scratch = Scratch::new();
        let error = default_path(&scratch.path().join("none")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn a_path_that_is_no_pipes_is_refused_naming_the_option() {
        let scratch = Scratch::new();
        let path = scratch.path().join("server.sock");
        let error = LocalListener::bind(&path).await.unwrap_err();
        assert!(matches!(error, EndpointError::NotAPipe { .. }), "{error:?}");
        assert!(error.to_string().contains("--socket"), "{error}");
        let error = connect(&path).await.unwrap_err();
        assert!(error.to_string().contains("--socket"), "{error}");
        assert!(!path.exists());
    }

    /// How many instances there are of the pipe `client` is connected to.
    fn instances(client: &LocalStream) -> u32 {
        let mut instances = 0;
        // SAFETY: the handle is open while `client` is borrowed, `instances` is a place to
        // write a number, and what is not asked for may be null.
        let told = unsafe {
            GetNamedPipeHandleStateW(
                client.as_raw_handle(),
                null_mut(),
                &mut instances,
                null_mut(),
                null_mut(),
                null_mut(),
                0,
            )
        };
        assert_ne!(told, 0, "{}", io::Error::last_os_error());
        instances
    }

    #[tokio::test]
    async fn a_name_is_waited_for_while_a_server_still_has_a_connection() {
        let scratch = Scratch::new();
        let path = a_name(&scratch);
        let mut first = LocalListener::bind(&path).await.unwrap();
        let client = connect(&path).await.unwrap();
        let (server, ()) = first.accept().await;
        drop(first);
        // Until the listener's own instance is closed too.
        let alone = async {
            while instances(&client) > 1 {
                #[allow(
                    clippy::disallowed_methods,
                    reason = "a poll: nothing announces that a handle is closed; HANG bounds it"
                )]
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(HANG, alone).await.unwrap();
        let mut second = std::pin::pin!(LocalListener::bind(&path));
        tokio::select! {
            biased;
            early = &mut second => panic!("the name was free: {early:?}"),
            () = std::future::ready(()) => {}
        }
        drop(server);
        let second = tokio::time::timeout(HANG, second).await.unwrap().unwrap();
        connect(second.path()).await.unwrap();
    }

    #[tokio::test]
    async fn a_client_still_reading_does_not_keep_the_name() {
        let scratch = Scratch::new();
        let path = a_name(&scratch);
        let mut listener = LocalListener::bind(&path).await.unwrap();
        let mut client = connect(&path).await.unwrap();
        let (mut server, ()) = listener.accept().await;
        // What the pipe holds, and more than the client's end takes ahead.
        let sent = [7; 32 << 10];
        server.write_all(&sent).await.unwrap();
        server.shutdown().await.unwrap();
        drop(server);
        drop(listener);
        // Tries again while the pipe is busy, which it is until the handles are closed.
        let gone = connect(&path).await.unwrap_err();
        assert_eq!(gone.kind(), io::ErrorKind::NotFound, "{gone}");
        Listener::first(path.as_os_str()).unwrap();
        let mut read = Vec::new();
        client.read_to_end(&mut read).await.unwrap();
        assert!(read == sent, "{} bytes", read.len());
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_never_let_go_of_is_in_use_after_the_wait() {
        let scratch = Scratch::new();
        let path = a_name(&scratch);
        let _other = Listener::first(path.as_os_str()).unwrap();
        let started = Instant::now();
        let error = LocalListener::bind(&path).await.unwrap_err();
        // A test of the wait itself, on the paused clock.
        assert!(started.elapsed() >= NAME_FREED_WITHIN);
        assert!(matches!(error, EndpointError::InUse { .. }), "{error:?}");
        let message = error.to_string();
        assert!(message.contains(&path.display().to_string()), "{message}");
    }
}
