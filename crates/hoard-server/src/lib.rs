//! The Hoard server. The binary in `main.rs` is a thin command line over this library,
//! which the integration tests drive directly.

pub mod api;
pub mod library;
pub mod local_endpoint;

#[cfg(test)]
mod scratch;

use std::fmt;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};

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

/// A server that holds its library and is listening, but not yet answering.
#[derive(Debug)]
pub struct Server {
    library: Library,
    listener: LocalListener,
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

    /// Answers requests until `shutdown` completes, then finishes the requests in
    /// progress, removes the socket and releases the library.
    pub async fn run(self, shutdown: impl Future<Output = ()> + Send + 'static) -> io::Result<()> {
        let Server { library, listener } = self;
        axum::serve(listener, api::router())
            .with_graceful_shutdown(shutdown)
            .await?;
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
