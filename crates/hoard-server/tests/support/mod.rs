//! What the integration tests share: a server on a scratch library, and clients that
//! speak HTTP to it over its socket, as the desktop app will, and over TCP, as a paired
//! device will.
//!
//! An endpoint's test starts a [`TestServer`] and sends it requests:
//!
//! ```ignore
//! let server = TestServer::start().await;
//! let reply = server.get("/api/server-info").await;
//! assert_eq!(reply.status, 200);
//! ```
//!
//! Requests over the socket are the library's owner's. A test of what another device
//! may do pairs one with [`TestServer::pair`] and sends with [`TestServer::network`],
//! which hands the request to the server's router in process as a network peer would,
//! or, on a server started with [`TestServer::sharing`], over TCP with
//! [`TestServer::tcp`].

#![allow(dead_code)] // Each test file uses a different part of this module.

use std::path::{Path, PathBuf};

use axum::extract::ConnectInfo;
use hoard_api::{Device, Role, User};
use hoard_server::accounts::{devices, users};
use hoard_server::api::{self, AppState};
use hoard_server::auth::Peer;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, UnixStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tower::ServiceExt;

use hoard_server::{ServeOptions, Server};

#[path = "../../src/scratch.rs"]
mod scratch;
pub use scratch::Scratch;

/// A server running in this test's runtime on its own scratch library. Stopped when
/// dropped.
pub struct TestServer {
    socket: PathBuf,
    state: AppState,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
    // Last, so the directory outlives the server.
    scratch: Scratch,
}

impl TestServer {
    /// Opens a fresh library and serves it on its socket only. Returns once the socket
    /// accepts connections.
    pub async fn start() -> TestServer {
        TestServer::start_with(true, 0).await
    }

    /// The same, with the network listener open on a free port.
    ///
    /// Its address is fixed to `http://127.0.0.1:<port>`, so that a test can follow a
    /// pairing link's `at` to the listener whatever routes the machine has.
    pub async fn sharing() -> TestServer {
        let server = TestServer::start_with(false, 0).await;
        server
            .state
            .sharing
            .fix_addresses(vec![format!("http://127.0.0.1:{}", server.port())]);
        server
    }

    /// The same, as `serve` with `--local-only` if `local_only`, and `--port port`.
    pub async fn start_with(local_only: bool, port: u16) -> TestServer {
        let scratch = Scratch::new();
        let server = Server::open(&ServeOptions {
            library: scratch.path().join("library"),
            socket: None,
            local_only,
            port,
        })
        .await
        .expect("the server starts on a fresh library");
        let socket = server.socket().to_owned();
        let state = server.state();
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(server.run(async {
            let _ = stopped.await;
        }));
        TestServer {
            socket,
            state,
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
        request(&self.socket, Method::GET, path, None).await
    }

    pub async fn request(&self, method: Method, path: &str) -> Reply {
        request(&self.socket, method, path, None).await
    }

    /// Sends `body` as JSON over the socket.
    pub async fn send(&self, method: Method, path: &str, body: serde_json::Value) -> Reply {
        request(&self.socket, method, path, Some(body)).await
    }

    /// Adds a user with one paired device, as an invite would.
    pub async fn pair(&self, name: &str, role: Role) -> Paired {
        let name = name.to_owned();
        self.state
            .database
            .write(move |tx| {
                let user = users::create(tx, &name, role)?;
                let (device, token) = devices::create(tx, user.id, "Phone")?;
                Ok::<_, hoard_server::accounts::Error>(Paired {
                    user,
                    device,
                    token: token.to_string(),
                })
            })
            .await
            .expect("pairing in a test works")
    }

    /// Pairs another device to an existing user.
    pub async fn pair_another(&self, user: &User, name: &str) -> Paired {
        let (user, name) = (user.clone(), name.to_owned());
        self.state
            .database
            .write(move |tx| {
                let (device, token) = devices::create(tx, user.id, &name)?;
                Ok::<_, hoard_server::accounts::Error>(Paired {
                    user,
                    device,
                    token: token.to_string(),
                })
            })
            .await
            .expect("pairing in a test works")
    }

    /// When the database says a device was last seen.
    pub async fn last_seen(&self, device: i64) -> Option<i64> {
        self.state
            .database
            .read(move |connection| {
                connection.query_row(
                    "SELECT last_seen_at FROM devices WHERE id = ?1",
                    [device],
                    |row| row.get(0),
                )
            })
            .await
            .expect("the device is there")
    }

    /// Waits, up to five seconds, until the database says a device was last seen at
    /// `at`: the boundary records it after answering.
    pub async fn seen_at(&self, device: i64, at: i64) {
        for _ in 0..500 {
            if self.last_seen(device).await == Some(at) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!(
            "device {device} was last seen at {:?}, not {at}",
            self.last_seen(device).await
        );
    }

    /// Sets when a device was last seen, as if it had been then.
    pub async fn backdate_seen(&self, device: i64, at: i64) {
        self.state
            .database
            .write(move |tx| hoard_server::accounts::devices::seen(tx, device, at))
            .await
            .expect("the write works");
    }

    /// Sets when a pairing code expires, as if it had been made then.
    pub async fn backdate_code(&self, id: i64, expires_at: i64) {
        self.state
            .database
            .write(move |tx| {
                tx.execute(
                    "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
                    rusqlite::params![expires_at, id],
                )?;
                Ok::<_, hoard_server::accounts::Error>(())
            })
            .await
            .expect("the write works");
    }

    /// Sets when an upload expires, as if its last bytes had come then.
    pub async fn backdate_upload(&self, id: &str, expires_at: i64) {
        let id = hoard_server::uploads::UploadId::parse(id).expect("an upload's id");
        self.state
            .database
            .write(move |tx| hoard_server::uploads::rows::set_expiry(tx, &id, expires_at))
            .await
            .expect("the write works");
    }

    /// Runs the sweep of expired uploads, as the server does every hour.
    pub async fn sweep(&self) {
        self.state
            .uploads
            .sweep(&self.state.database, hoard_server::accounts::now())
            .await
            .expect("the sweep works");
    }

    /// Where an upload's bytes are.
    pub fn upload_file(&self, id: &str) -> PathBuf {
        let id = hoard_server::uploads::UploadId::parse(id).expect("an upload's id");
        self.state.uploads.path(&id)
    }

    /// A client that reaches the server as a network peer, with `token` as its bearer
    /// credential if given.
    pub fn network(&self, token: Option<&str>) -> Network {
        Network {
            state: self.state.clone(),
            authorization: token.map(|token| format!("Bearer {token}")),
            peer: Some(Peer::Network),
        }
    }

    /// The same, for a device that was paired.
    pub fn device(&self, paired: &Paired) -> Network {
        self.network(Some(&paired.token))
    }

    /// The port the network listener binds: once it has been opened, the one it bound.
    pub fn port(&self) -> u16 {
        self.state.sharing.port()
    }

    /// A client that connects to the network listener over TCP from `127.0.0.1`, with
    /// `token` as its bearer credential if given. Each request is a new connection.
    pub fn tcp(&self, token: Option<&str>) -> Tcp {
        Tcp {
            port: self.port(),
            authorization: token.map(|token| format!("Bearer {token}")),
        }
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

/// A user and one of their devices, with its token.
#[derive(Clone, Debug)]
pub struct Paired {
    pub user: User,
    pub device: Device,
    pub token: String,
}

/// Sends requests to the server's router in process, as a connection from the network
/// would arrive.
pub struct Network {
    state: AppState,
    /// The whole `Authorization` header, if any.
    pub authorization: Option<String>,
    /// What the listener says the connection is; `None` for a connection no listener
    /// vouched for.
    pub peer: Option<Peer>,
}

impl Network {
    pub async fn get(&self, path: &str) -> Reply {
        self.send(Method::GET, path, None).await
    }

    pub async fn send(&self, method: Method, path: &str, body: Option<serde_json::Value>) -> Reply {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(hyper::header::HOST, "hoard.example");
        if let Some(authorization) = &self.authorization {
            request = request.header(hyper::header::AUTHORIZATION, authorization);
        }
        if body.is_some() {
            request = request.header(hyper::header::CONTENT_TYPE, "application/json");
        }
        let mut request = request
            .body(axum::body::Body::from(
                body.map(|body| body.to_string()).unwrap_or_default(),
            ))
            .unwrap();
        if let Some(peer) = self.peer {
            request.extensions_mut().insert(ConnectInfo(peer));
        }
        let response = api::router(self.state.clone())
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            headers,
            body,
        }
    }
}

/// Sends requests to the network listener over TCP, a new connection each.
pub struct Tcp {
    pub port: u16,
    /// The whole `Authorization` header, if any.
    pub authorization: Option<String>,
}

impl Tcp {
    pub async fn get(&self, path: &str) -> Reply {
        self.send(Method::GET, path, None).await
    }

    pub async fn send(&self, method: Method, path: &str, body: Option<serde_json::Value>) -> Reply {
        let stream = TcpStream::connect(("127.0.0.1", self.port))
            .await
            .unwrap_or_else(|error| panic!("could not connect to port {}: {error}", self.port));
        exchange(stream, method, path, self.authorization.as_deref(), body).await
    }
}

/// Sends one request over the Unix socket at `socket`, with `body` as JSON if given.
pub async fn request(
    socket: &Path,
    method: Method,
    path: &str,
    body: Option<serde_json::Value>,
) -> Reply {
    let stream = UnixStream::connect(socket)
        .await
        .unwrap_or_else(|error| panic!("could not connect to {}: {error}", socket.display()));
    exchange(stream, method, path, None, body).await
}

/// Sends one request over `stream`, with `authorization` as the whole header and `body`
/// as JSON if given.
pub async fn exchange(
    stream: impl AsyncRead + AsyncWrite + Send + Unpin + 'static,
    method: Method,
    path: &str,
    authorization: Option<&str>,
    body: Option<serde_json::Value>,
) -> Reply {
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(hyper::header::HOST, "localhost");
    if let Some(authorization) = authorization {
        request = request.header(hyper::header::AUTHORIZATION, authorization);
    }
    if body.is_some() {
        request = request.header(hyper::header::CONTENT_TYPE, "application/json");
    }
    let request = request
        .body(Full::new(Bytes::from(
            body.map(|body| body.to_string()).unwrap_or_default(),
        )))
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
