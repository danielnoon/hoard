//! The pipe under [`LocalHttpClient`]: opened, and checked to be the server's, for every
//! connection, before a byte is sent (docs/design/windows.md, "The local pipe").

use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::io::{self, IoSlice};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use hyper::Uri;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub use hoard_pipe::PipeServer;

use super::{CONNECT_TIMEOUT, LocalHttpClient};

impl LocalHttpClient<Pipe> {
    /// A client whose every request goes over the pipe `name` whatever its URL's host: the
    /// bundled server's local endpoint, where the peer is the library's owner. A pipe that is
    /// not `server`'s is [`super::HttpError::Connect`], and is sent nothing.
    pub fn named_pipe(name: impl Into<OsString>, server: PipeServer) -> Self {
        LocalHttpClient::over(Pipe {
            name: name.into(),
            server: Arc::new(server),
        })
    }
}

/// Makes the connections of [`LocalHttpClient::named_pipe`].
#[derive(Debug, Clone)]
pub struct Pipe {
    name: OsString,
    server: Arc<PipeServer>,
}

pub(super) type Connecting = Pin<Box<dyn Future<Output = io::Result<TokioIo<PipeStream>>> + Send>>;

impl tower_service::Service<Uri> for Pipe {
    type Response = TokioIo<PipeStream>;
    type Error = io::Error;
    type Future = Connecting;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Uri) -> Connecting {
        let Pipe { name, server } = self.clone();
        Box::pin(async move { connect(&name, &server).await })
    }
}

/// Opens the pipe `name`, which must be `server`'s.
pub(super) async fn connect(name: &OsStr, server: &PipeServer) -> io::Result<TokioIo<PipeStream>> {
    let client = hoard_pipe::open(name, server, CONNECT_TIMEOUT).await?;
    Ok(TokioIo::new(PipeStream(client)))
}

/// A connection over the pipe. Dropping it closes it, with a write in progress too.
#[derive(Debug)]
pub struct PipeStream(hoard_pipe::Client);

impl Drop for PipeStream {
    fn drop(&mut self) {
        hoard_pipe::cancel(&self.0);
    }
}

impl Connection for PipeStream {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

impl AsyncRead for PipeStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for PipeStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.0.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}
