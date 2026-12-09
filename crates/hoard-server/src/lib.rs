//! The Hoard server. The binary in `main.rs` is a thin command line over this library,
//! which the integration tests drive directly.

pub mod api;
pub mod db;
pub mod library;
pub mod local_endpoint;

#[cfg(test)]
mod scratch;

use std::fmt;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use library::{Library, LibraryError};
use local_endpoint::{EndpointError, LocalListener};

/// What `hoard-server serve` is told.
#[derive(Clone, Debug)]
pub struct ServeOptions {
    /// The library directory, created if missing.
    pub library: PathBuf,
    /// Where the local socket goes, if not in the library directory.
    pub socket: Option<PathBuf>,
}

/// How long requests still in progress when the server is told to stop may take to
/// finish. Any still open after it are dropped.
pub const DRAIN_DEADLINE: Duration = Duration::from_secs(10);

/// A server that holds its library and is listening, but not yet answering.
#[derive(Debug)]
pub struct Server {
    // Fields drop in order: the socket goes before the library's lock is released, so a
    // server that takes the lock next never finds this one's socket still answering.
    listener: LocalListener,
    library: Library,
}

impl Server {
    /// Opens the library and its local socket. Must be called inside a tokio runtime.
    /// Once this returns, connections to the socket wait for [`Server::run`].
    pub fn open(options: &ServeOptions) -> Result<Server, StartError> {
        let library = Library::open(&options.library).map_err(StartError::Library)?;
        let socket = match &options.socket {
            Some(socket) => socket.clone(),
            None => library.default_socket(),
        };
        let listener = LocalListener::bind(&socket).map_err(StartError::Endpoint)?;
        Ok(Server { library, listener })
    }

    pub fn library(&self) -> &Path {
        self.library.root()
    }

    pub fn socket(&self) -> &Path {
        self.listener.path()
    }

    /// Answers requests until `shutdown` completes, then gives the requests in progress
    /// up to [`DRAIN_DEADLINE`] to finish, removes the socket and releases the library.
    pub async fn run(self, shutdown: impl Future<Output = ()> + Send + 'static) -> io::Result<()> {
        self.run_draining_for(shutdown, DRAIN_DEADLINE).await
    }

    /// [`Server::run`] with another deadline for the requests in progress.
    pub async fn run_draining_for(
        self,
        shutdown: impl Future<Output = ()> + Send + 'static,
        deadline: Duration,
    ) -> io::Result<()> {
        let Server { listener, library } = self;
        let (stopping, stopped) = tokio::sync::oneshot::channel();
        let serve = axum::serve(listener, api::router()).with_graceful_shutdown(async move {
            shutdown.await;
            let _ = stopping.send(());
        });
        let gave_up = async move {
            // An error means the server finished without being told to stop; then only
            // `serve` can end the wait.
            if stopped.await.is_err() {
                std::future::pending::<()>().await;
            }
            tokio::time::sleep(deadline).await;
        };
        tokio::select! {
            served = serve => served?,
            () = gave_up => tracing::warn!(
                "requests still in progress {}s after stopping were dropped",
                deadline.as_secs_f32()
            ),
        }
        // `serve`, and with it the socket, is gone by here.
        drop(library);
        Ok(())
    }
}

/// Why the server could not start.
#[derive(Debug)]
pub enum StartError {
    Library(LibraryError),
    Endpoint(EndpointError),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Library(error) => error.fmt(f),
            StartError::Endpoint(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for StartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StartError::Library(error) => error.source(),
            StartError::Endpoint(error) => error.source(),
        }
    }
}
