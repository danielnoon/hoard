//! The server's side: a pipe whose name is never free while it listens.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, IoSlice};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

use crate::user::OnlyThisUser;

/// How long [`Listener::accept`] waits before it tries again what Windows refused.
const RETRY: Duration = Duration::from_millis(100);

/// Listens on a pipe that only the current user can open, and nobody from another machine.
pub struct Listener {
    pub(crate) name: OsString,
    security: OnlyThisUser,
    /// The instance the next client connects to. There is always one, so that the name is
    /// never free for another program to take.
    waiting: NamedPipeServer,
    /// Whether Windows refused the last try at a connection, which is logged once and not at
    /// every try.
    refused: bool,
}

impl Listener {
    /// Takes `name` and listens on it. Must be called inside a tokio runtime.
    ///
    /// Fails with [`io::ErrorKind::PermissionDenied`] when a pipe of that name is there
    /// already, whoever made it.
    pub fn first(name: &OsStr) -> io::Result<Listener> {
        let security = OnlyThisUser::new()?;
        let waiting = instance(name, &security, true)?;
        Ok(Listener {
            name: name.to_owned(),
            security,
            waiting,
            refused: false,
        })
    }

    /// Waits for a client and returns its connection, once another instance waits for the
    /// next one.
    ///
    /// Dropping the future loses no client: one that has connected is still at the instance
    /// `self` holds, and the next call finds it there.
    pub async fn accept(&mut self) -> Server {
        loop {
            // Succeeds at once for a client that is there already.
            let next = match self.waiting.connect().await {
                Ok(()) => instance(&self.name, &self.security, false),
                Err(error) => {
                    // So that the instance can be connected to again.
                    let _ = self.waiting.disconnect();
                    Err(error)
                }
            };
            match next {
                Ok(next) => {
                    self.refused = false;
                    return Server {
                        pipe: std::mem::replace(&mut self.waiting, next),
                        shut_down: false,
                    };
                }
                Err(error) => {
                    if !std::mem::replace(&mut self.refused, true) {
                        tracing::error!("could not accept on the local pipe: {error}");
                    }
                }
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "the pause before Windows is asked again for what it refused"
            )]
            tokio::time::sleep(RETRY).await;
        }
    }
}

impl Drop for Listener {
    /// Turns clients away from now on. The instance itself is closed only once the runtime
    /// has seen its wait cancelled, and until then one could still connect to it.
    fn drop(&mut self) {
        let _ = self.waiting.disconnect();
    }
}

impl fmt::Debug for Listener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listener")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Makes an instance of the pipe `name`; with `first`, only if there is none yet.
fn instance(name: &OsStr, security: &OnlyThisUser, first: bool) -> io::Result<NamedPipeServer> {
    let mut attributes = security.attributes();
    // SAFETY: `attributes` is a valid `SECURITY_ATTRIBUTES` whose descriptor `security`
    // keeps, and both outlive the call, which copies what it needs.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast())
    }
}

/// The server's end of one connection.
///
/// Closing a pipe does not cancel a write in progress, so a client that does not read would
/// keep the connection, and with it the pipe's name, for as long as it liked. Dropped before
/// it was shut down, this therefore throws away what the client has not read. Dropped after,
/// it leaves the client to read the rest.
///
/// Shutting down completes once the pipe has taken every byte written. The process may exit
/// after that, which ends a write in progress but leaves what the pipe holds.
#[derive(Debug)]
pub struct Server {
    pub(crate) pipe: NamedPipeServer,
    /// Whether [`AsyncWrite::poll_shutdown`] has completed.
    shut_down: bool,
}

impl Drop for Server {
    fn drop(&mut self) {
        if !self.shut_down {
            // Fails only when there is no client left to disconnect.
            let _ = self.pipe.disconnect();
        }
    }
}

impl AsyncRead for Server {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.pipe).poll_read(cx, buf)
    }
}

impl AsyncWrite for Server {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.pipe).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.pipe).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.pipe.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.pipe).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        // tokio's own does nothing for a pipe. A write returns before Windows has done it, and
        // the next one is refused until then. One of no bytes asks just that; a client that
        // reads it reads an end, as it is about to.
        while !self.shut_down {
            ready!(self.pipe.poll_write_ready(cx))?;
            match self.pipe.try_write(&[]) {
                Ok(_) => self.shut_down = true,
                // No longer ready, so the next turn waits.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Poll::Ready(Err(error)),
            }
        }
        Poll::Ready(Ok(()))
    }
}
