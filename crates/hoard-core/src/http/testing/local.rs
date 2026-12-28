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
