//! [`LocalHttpClient`] against the scripted servers, for the contract suite and the core's
//! tests. Not exported through the bindings.

use std::sync::Arc;

use hyper_util::client::legacy::connect::HttpConnector;

use crate::http::{CONNECT_TIMEOUT, HttpClient, LocalHttpClient};

/// The client over TCP, which every system has.
pub fn local_over_tcp() -> Arc<dyn HttpClient> {
    let mut connector = HttpConnector::new();
    connector.set_connect_timeout(Some(CONNECT_TIMEOUT));
    Arc::new(LocalHttpClient::over(connector))
}

/// The client over a [`super::ScriptedServer`]'s pipe: the one of the server at the port a
/// request's URL names.
#[cfg(windows)]
pub fn local_over_pipe() -> Arc<dyn HttpClient> {
    Arc::new(LocalHttpClient::over(pipe::ScriptedPipe))
}

/// The client over TCP connections that take one buffer at a time, as the pipe's do: hyper
/// buffers a request's body differently for a connection that takes several.
pub fn local_over_tcp_as_over_a_pipe() -> Arc<dyn HttpClient> {
    Arc::new(LocalHttpClient::over(single::Connector))
}

mod single {
    use std::future::Future;
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use hyper::Uri;
    use hyper_util::client::legacy::connect::{Connected, Connection};
    use hyper_util::rt::TokioIo;
    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
    use tokio::net::TcpStream;

    #[derive(Clone)]
    pub(super) struct Connector;

    /// A [`TcpStream`] that keeps `AsyncWrite`'s default of no vectored writes.
    pub(super) struct Stream(TcpStream);

    impl tower_service::Service<Uri> for Connector {
        type Response = TokioIo<Stream>;
        type Error = io::Error;
        type Future = Pin<Box<dyn Future<Output = io::Result<TokioIo<Stream>>> + Send>>;

        fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, uri: Uri) -> Self::Future {
            Box::pin(async move {
                let host = uri.host().expect("an absolute URL has a host");
                let port = uri.port_u16().expect("a test server's URL has a port");
                let stream = TcpStream::connect((host, port)).await?;
                Ok(TokioIo::new(Stream(stream)))
            })
        }
    }

    impl Connection for Stream {
        fn connected(&self) -> Connected {
            Connected::new()
        }
    }

    impl AsyncRead for Stream {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_read(cx, buf)
        }
    }

    impl AsyncWrite for Stream {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<io::Result<usize>> {
            Pin::new(&mut self.0).poll_write(cx, buf)
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }
}

#[cfg(windows)]
mod pipe {
    use std::io;
    use std::task::{Context, Poll};

    use hyper::Uri;
    use hyper_util::rt::TokioIo;

    use crate::http::pipe::{Connecting, PipeServer, PipeStream, connect};
    use crate::http::testing::server::pipe_name;

    #[derive(Clone)]
    pub(super) struct ScriptedPipe;

    impl tower_service::Service<Uri> for ScriptedPipe {
        type Response = TokioIo<PipeStream>;
        type Error = io::Error;
        type Future = Connecting;

        fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, uri: Uri) -> Connecting {
            Box::pin(async move {
                let port = uri.port_u16().expect("a scripted server's URL has a port");
                connect(&pipe_name(port), &PipeServer::SameUser).await
            })
        }
    }
}
