//! What the integration tests share: a server on a scratch library, and a client that
//! speaks HTTP to it over its socket, as the desktop app will.
//!
//! An endpoint's test starts a [`TestServer`] and sends it requests:
//!
//! ```ignore
//! let server = TestServer::start().await;
//! let reply = server.get("/api/server-info").await;
//! assert_eq!(reply.status, 200);
//! ```

#![allow(dead_code)] // Each test file uses a different part of this module.

use std::path::{Path, PathBuf};

use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use hoard_server::{ServeOptions, Server};

#[path = "../../src/scratch.rs"]
mod scratch;
pub use scratch::Scratch;

/// A server running in this test's runtime on its own scratch library. Stopped when
/// dropped.
pub struct TestServer {
    socket: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
    // Last, so the directory outlives the server.
    scratch: Scratch,
}

impl TestServer {
    /// Opens a fresh library and serves it. Returns once the socket accepts connections.
    pub async fn start() -> TestServer {
        let scratch = Scratch::new();
        let server = Server::open(&ServeOptions {
            library: scratch.path().join("library"),
            socket: None,
        })
        .await
        .expect("the server starts on a fresh library");
        let socket = server.socket().to_owned();
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(server.run(async {
            let _ = stopped.await;
        }));
        TestServer {
            socket,
            stop: Some(stop),
            task: Some(task),
            scratch,
        }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn library(&self) -> PathBuf {
        self.scratch.path().join("library")
    }

    pub async fn get(&self, path: &str) -> Reply {
        request(&self.socket, Method::GET, path).await
    }

    pub async fn request(&self, method: Method, path: &str) -> Reply {
        request(&self.socket, method, path).await
    }

    /// Stops the server as a shutdown signal would, and waits for it to finish.
    pub async fn stop(mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.task.take().unwrap().await.unwrap().unwrap();
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

/// A response, read whole.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: hyper::HeaderMap,
    pub body: Bytes,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }

    /// The body as JSON. Panics if it is not.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!(
                "the body is not JSON ({error}): {:?}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }
}

/// Sends one request with an empty body over the Unix socket at `socket`.
pub async fn request(socket: &Path, method: Method, path: &str) -> Reply {
    let stream = UnixStream::connect(socket)
        .await
        .unwrap_or_else(|error| panic!("could not connect to {}: {error}", socket.display()));
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(hyper::header::HOST, "localhost")
        .body(Empty::<Bytes>::new())
        .unwrap();
    let response = sender.send_request(request).await.unwrap();
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    Reply {
        status,
        headers,
        body,
    }
}
