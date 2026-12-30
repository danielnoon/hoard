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
//!
//! An event stream is opened with [`TestServer::events`] or [`Network::events`] and read
//! one event at a time with [`EventStream::next`].

#![allow(dead_code)] // Each test file uses a different part of this module.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::ConnectInfo;
use hoard_api::{
    AttachmentRole, Device, ItemId, JobHappened, Kind, Place, Role, ServerEvent, User,
};
use hoard_server::accounts::{devices, users};
use hoard_server::api::{self, AppState};
use hoard_server::auth::Peer;
use hoard_server::events::{Events, ItemsChange, Next, Subscription};
use hoard_server::items::{self, Actor, NewAttachment, NewItem, NewVersion};
use hoard_server::probe::Programs;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tower::ServiceExt;

use hoard_server::{ServeOptions, Server, local_endpoint};

#[path = "../../src/scratch.rs"]
mod scratch;
pub use scratch::{HANG, Scratch};

/// A server running in this test's runtime on its own scratch library. Stopped when
/// dropped.
pub struct TestServer {
    socket: PathBuf,
    /// Closed once the listener on the socket is ([`Server::accepted`]).
    accepted: tokio::sync::watch::Receiver<u64>,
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
        TestServer::open(true, 0, |server| server).await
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

    /// The same, with `events` as the server's event hub, such as one with a short
    /// keep-alive.
    pub async fn with_events(events: Events) -> TestServer {
        TestServer::open(true, 0, |server| server.with_events(events)).await
    }

    /// The same, whose jobs are given `programs`, which only `probe` reads: `convert`
    /// and `thumbnails` still run the programs on the `PATH`.
    pub async fn with_programs(programs: Programs) -> TestServer {
        TestServer::open(true, 0, |server| server.with_programs(programs)).await
    }

    /// The same, as `serve` with `--local-only` if `local_only`, and `--port port`.
    pub async fn start_with(local_only: bool, port: u16) -> TestServer {
        TestServer::open(local_only, port, |server| server).await
    }

    /// Opens a library, serves it, and waits until the hub has published the end of the
    /// reconcile that opening enqueues, so that its job events and its removals are not
    /// in the test's way.
    async fn open(
        local_only: bool,
        port: u16,
        change: impl FnOnce(Server) -> Server,
    ) -> TestServer {
        let (server, mut hub) = TestServer::serve(local_only, port, change).await;
        let reconciled = async {
            loop {
                let published = match hub.next().await {
                    Some(Next::Event(published)) => published,
                    Some(Next::AccountsChanged) => continue,
                    None => panic!("the hub stopped before the reconcile ended"),
                };
                if let ServerEvent::Job { kind, happened, .. } = published.event
                    && kind == "reconcile"
                    && matches!(
                        happened,
                        JobHappened::Succeeded | JobHappened::Failed { .. }
                    )
                {
                    return;
                }
            }
        };
        tokio::time::timeout(HANG, reconciled)
            .await
            .expect("the reconcile at the start finished");
        server
    }

    /// Serves a fresh library, with a subscription to its hub made before it runs.
    async fn serve(
        local_only: bool,
        port: u16,
        change: impl FnOnce(Server) -> Server,
    ) -> (TestServer, Subscription) {
        let scratch = Scratch::new();
        let server = Server::open(&ServeOptions {
            library: scratch.path().join("library"),
            socket: None,
            local_only,
            port,
            fixed_addresses: None,
        })
        .await
        .expect("the server starts on a fresh library");
        let server = change(server);
        let socket = server.socket().to_owned();
        let accepted = server.accepted();
        let state = server.state();
        // Before the server runs, since the job runner starts only then.
        let hub = state.events.subscribe(None);
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(server.run(async {
            let _ = stopped.await;
        }));
        let server = TestServer {
            socket,
            accepted,
            state,
            stop: Some(stop),
            task: Some(task),
            scratch,
        };
        (server, hub)
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// What the server's handlers share: its database, blob store and the rest.
    pub fn state(&self) -> &AppState {
        &self.state
    }

    pub fn library(&self) -> PathBuf {
        self.scratch.path().join("library")
    }

    pub async fn get(&self, path: &str) -> Reply {
        request(&self.socket, Method::GET, path, None).await
    }

    /// Asserts that the range of items at `path` is answered with `only=ids` as exactly
    /// its total, offset, snapshot and item IDs in order; answers the range of items.
    pub async fn ids_are_the_ranges(&self, path: &str) -> serde_json::Value {
        let and = if path.contains('?') { '&' } else { '?' };
        let range = self.get(path).await;
        assert_eq!(range.status, 200, "{path}: {range:?}");
        let ids = self.get(&format!("{path}{and}only=ids")).await;
        assert_eq!(ids.status, 200, "{path}: {ids:?}");
        let range = range.json();
        let wanted: Vec<&serde_json::Value> = range["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| &item["id"])
            .collect();
        assert_eq!(
            ids.json(),
            serde_json::json!({
                "total": range["total"],
                "offset": range["offset"],
                "until": range["until"],
                "ids": wanted,
            }),
            "{path}"
        );
        range
    }

    /// Stores `bytes` as the thumbnail of `blob` at `size`.
    pub fn write_thumbnail(
        &self,
        blob: &hoard_server::blobs::BlobId,
        size: hoard_server::thumbnails::Size,
        bytes: &[u8],
    ) {
        self.state
            .thumbnails
            .write(blob, size, bytes)
            .expect("a thumbnail is written");
    }

    /// Sends a request over the socket with these headers.
    pub async fn request_with(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
    ) -> Reply {
        let stream = local_endpoint::connect(&self.socket).await.unwrap();
        exchange_with(stream, method, path, None, headers, None).await
    }

    /// Opens the event stream over the socket, as the owner, sending `last` as
    /// `Last-Event-ID` if given.
    pub async fn events(&self, last: Option<&str>) -> EventStream {
        let stream = local_endpoint::connect(&self.socket).await.unwrap();
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(connection);
        let mut request = Request::get("/api/events").header(hyper::header::HOST, "localhost");
        if let Some(last) = last {
            request = request.header("last-event-id", last);
        }
        let response = sender
            .send_request(request.body(Full::new(Bytes::new())).unwrap())
            .await
            .unwrap();
        EventStream::new(response.map(axum::body::Body::new))
    }

    /// Turns sensitive items on or off for a device in the database alone, telling no
    /// event stream, as a write whose announcement has not come yet.
    pub async fn shows_sensitive_unannounced(&self, device: i64, shows: bool) {
        self.state
            .database
            .write(move |tx| {
                devices::change(
                    tx,
                    device,
                    &hoard_api::DeviceChange {
                        shows_sensitive: Some(shows),
                        ..hoard_api::DeviceChange::default()
                    },
                )
            })
            .await
            .expect("the write works");
    }

    /// Revokes a device in the database alone, telling no event stream.
    pub async fn revoke_unannounced(&self, paired: &Paired) {
        let (user, device) = (paired.user.id, paired.device.id);
        self.state
            .database
            .write(move |tx| devices::revoke(tx, user, device))
            .await
            .expect("the write works");
    }

    /// Publishes an `items_changed` for an item that does not exist, in every place and
    /// for every role, through the hub the handlers publish to, and returns the item's ID
    /// as a stream carries it. [`EventStream::quiet`] reads up to it.
    pub fn publish_sentinel(&self) -> String {
        let count = SENTINELS.fetch_add(1, Ordering::Relaxed);
        let mut random = [0; 10];
        random[0..8].copy_from_slice(&count.to_be_bytes());
        random[8..10].copy_from_slice(&SENTINEL_TAG);
        let id = ItemId::new_v7(0, random);
        self.hub().items_changed(ItemsChange {
            items: vec![id],
            many: false,
            places: vec![Place::All],
            device: None,
            hidden: false,
        });
        id.to_string()
    }

    /// The server's event hub, the one its handlers publish to.
    pub fn hub(&self) -> Events {
        self.state.events.clone()
    }

    pub async fn request(&self, method: Method, path: &str) -> Reply {
        request(&self.socket, method, path, None).await
    }

    /// Sends `body` as JSON over the socket.
    pub async fn send(&self, method: Method, path: &str, body: serde_json::Value) -> Reply {
        request(&self.socket, method, path, Some(body)).await
    }

    /// Adds an item as the owner would: its pages' bytes through the blob store, then the
    /// item, then the state `spec` asks for through the item operations.
    pub async fn add_item(&self, spec: ItemSpec) -> ItemId {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        // As a commit does: nothing is removed from the store until the rows are written.
        let pin = self.state.blobs.pin().await;
        let mut pages = Vec::new();
        for _ in 0..spec.pages.max(1) {
            let mut writer = self.state.blobs.writer().await.expect("a blob is written");
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let bytes = spec
                .bytes
                .clone()
                .unwrap_or_else(|| format!("test blob {n}").into_bytes());
            writer.write_all(&bytes).await.unwrap();
            pages.push(NewVersion {
                blob: writer.finish().await.expect("a blob is stored"),
                file_name: spec.file_name.clone(),
                media_type: spec.media_type.clone(),
                kind: spec.kind,
            });
        }
        let mut attachments = Vec::new();
        for (bytes, media_type) in &spec.attachments {
            let mut writer = self.state.blobs.writer().await.expect("a blob is written");
            writer.write_all(bytes).await.unwrap();
            attachments.push(NewAttachment {
                role: AttachmentRole::Other,
                blob: writer.finish().await.expect("a blob is stored"),
                file_name: None,
                media_type: media_type.clone(),
            });
        }
        let added = self
            .state
            .database
            .write(move |tx| {
                let owner = hoard_server::accounts::users::owner(tx)?;
                let actor = Actor {
                    user: owner.id,
                    sees_sensitive: true,
                };
                let id = items::create(tx, &NewItem { pages, attachments }, owner.id)
                    .expect("an item is created");
                if !spec.processing {
                    items::make_ready(tx, id)?;
                }
                tx.execute(
                    "UPDATE items SET title = ?2, added_at = coalesce(?3, added_at) WHERE id = ?1",
                    rusqlite::params![id.as_bytes().as_slice(), spec.title, spec.added_at],
                )?;
                if !spec.inbox {
                    items::set_inbox(tx, id, false, actor).unwrap();
                }
                if spec.sensitive {
                    items::set_sensitive(tx, id, true, actor).unwrap();
                }
                if let Some(at) = spec.trashed_at {
                    items::trash(tx, id, actor).unwrap();
                    tx.execute(
                        "UPDATE items SET trashed_at = ?2 WHERE id = ?1",
                        rusqlite::params![id.as_bytes().as_slice(), at],
                    )?;
                }
                Ok::<_, rusqlite::Error>(id)
            })
            .await
            .expect("an item is added");
        drop(pin);
        added
    }

    /// Sets when an item was added, so that orders and snapshots can be tested without
    /// waiting.
    pub async fn set_added_at(&self, id: ItemId, at: i64) {
        self.state
            .database
            .write(move |tx| {
                tx.execute(
                    "UPDATE items SET added_at = ?2 WHERE id = ?1",
                    rusqlite::params![id.as_bytes().as_slice(), at],
                )
            })
            .await
            .expect("the write works");
    }

    /// Runs `sql` on the writer with `parameters`, for what no endpoint sets yet, such as
    /// a version's width or a blob's size.
    pub async fn sql(&self, sql: &str, parameters: Vec<rusqlite::types::Value>) {
        let sql = sql.to_owned();
        self.state
            .database
            .write(move |tx| tx.execute(&sql, rusqlite::params_from_iter(parameters)))
            .await
            .expect("the write works");
    }

    /// The integer the query `sql` answers, read on a reader.
    pub async fn sql_integer(&self, sql: &str) -> i64 {
        let sql = sql.to_owned();
        self.state
            .database
            .read(move |connection| connection.query_row(&sql, [], |row| row.get(0)))
            .await
            .expect("the read works")
    }

    /// Moves an item to the Trash at `at`.
    pub async fn trash_item_at(&self, id: ItemId, at: i64) {
        self.state
            .database
            .write(move |tx| {
                tx.execute(
                    "UPDATE items SET trashed_at = ?2 WHERE id = ?1",
                    rusqlite::params![id.as_bytes().as_slice(), at],
                )
            })
            .await
            .expect("the write works");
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

    /// Waits, up to [`HANG`], until the database says a device was last seen at
    /// `at`: the boundary records it after answering.
    pub async fn seen_at(&self, device: i64, at: i64) {
        let deadline = std::time::Instant::now() + HANG;
        while std::time::Instant::now() < deadline {
            if self.last_seen(device).await == Some(at) {
                return;
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces the boundary's last-seen write; HANG bounds it"
            )]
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
        self.tell_stop();
        self.finished().await;
    }

    /// Tells the server to stop, as a shutdown signal would, without waiting.
    pub fn tell_stop(&mut self) {
        self.stop.take().expect("told once").send(()).unwrap();
    }

    /// Waits until the server told to stop has finished.
    pub async fn finished(mut self) {
        self.task.take().unwrap().await.unwrap().unwrap();
    }

    /// Waits until the socket is closed, which it is as the server stops accepting, just
    /// before it asks its connections to finish.
    pub async fn socket_closed(&mut self) {
        // What counts the connections accepted goes with the listener.
        let closed = async { while self.accepted.changed().await.is_ok() {} };
        tokio::time::timeout(HANG, closed)
            .await
            .expect("the socket closed");
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

/// An item for [`TestServer::add_item`]: ready, in the Inbox, not sensitive and not
/// trashed unless it says so.
#[derive(Clone, Debug)]
pub struct ItemSpec {
    pub title: Option<String>,
    pub file_name: Option<String>,
    pub kind: Kind,
    pub pages: usize,
    pub added_at: Option<i64>,
    pub inbox: bool,
    pub sensitive: bool,
    pub trashed_at: Option<i64>,
    /// Whether it is left processing, as a commit leaves it until its jobs end.
    pub processing: bool,
    /// The bytes of every page; each page's own text when `None`.
    pub bytes: Option<Vec<u8>>,
    pub media_type: Option<String>,
    /// Attachments: their bytes and media type.
    pub attachments: Vec<(Vec<u8>, Option<String>)>,
}

impl Default for ItemSpec {
    fn default() -> Self {
        ItemSpec {
            title: None,
            file_name: Some("file.png".into()),
            kind: Kind::Image,
            pages: 1,
            added_at: None,
            inbox: true,
            sensitive: false,
            trashed_at: None,
            processing: false,
            bytes: None,
            media_type: None,
            attachments: vec![],
        }
    }
}

impl ItemSpec {
    pub fn titled(title: &str) -> ItemSpec {
        ItemSpec {
            title: Some(title.into()),
            ..ItemSpec::default()
        }
    }

    pub fn added_at(self, at: i64) -> ItemSpec {
        ItemSpec {
            added_at: Some(at),
            ..self
        }
    }

    pub fn sensitive(self) -> ItemSpec {
        ItemSpec {
            sensitive: true,
            ..self
        }
    }

    pub fn triaged(self) -> ItemSpec {
        ItemSpec {
            inbox: false,
            ..self
        }
    }

    /// The bytes of its page, and the media type it is served as.
    pub fn bytes(self, bytes: &[u8], media_type: Option<&str>) -> ItemSpec {
        ItemSpec {
            bytes: Some(bytes.to_vec()),
            media_type: media_type.map(str::to_owned),
            ..self
        }
    }

    pub fn attachment(mut self, bytes: &[u8], media_type: Option<&str>) -> ItemSpec {
        self.attachments
            .push((bytes.to_vec(), media_type.map(str::to_owned)));
        self
    }

    pub fn trashed_at(self, at: i64) -> ItemSpec {
        ItemSpec {
            trashed_at: Some(at),
            ..self
        }
    }

    pub fn processing(self) -> ItemSpec {
        ItemSpec {
            processing: true,
            ..self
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

    /// A request with these headers.
    pub async fn request_with(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
    ) -> Reply {
        let mut request = self.request(method, path, None);
        for (name, value) in headers {
            request.headers_mut().insert(
                hyper::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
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

    /// Opens the event stream, sending `last` as `Last-Event-ID` if given.
    pub async fn events(&self, last: Option<&str>) -> EventStream {
        let mut request = self.request(Method::GET, "/api/events", None);
        if let Some(last) = last {
            request
                .headers_mut()
                .insert("last-event-id", last.parse().unwrap());
        }
        EventStream::new(
            api::router(self.state.clone())
                .oneshot(request)
                .await
                .unwrap(),
        )
    }

    pub async fn send(&self, method: Method, path: &str, body: Option<serde_json::Value>) -> Reply {
        let request = self.request(method, path, body);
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

    fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Request<axum::body::Body> {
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
        request
    }
}

/// The last two bytes of a sentinel's item ID, which has no time.
const SENTINEL_TAG: [u8; 2] = *b"SN";

/// The sentinel IDs made so far, counting.
static SENTINELS: AtomicU64 = AtomicU64::new(0);

/// The sentinel an `items_changed` event carries, if it is one made by
/// [`TestServer::publish_sentinel`].
fn sentinel_of(data: &serde_json::Value) -> Option<String> {
    if data["type"] != "items_changed" {
        return None;
    }
    let [id] = data["items"].as_array()?.as_slice() else {
        return None;
    };
    let id = id.as_str()?;
    let parsed: ItemId = id.parse().ok()?;
    (parsed.as_bytes()[0..6] == [0; 6] && parsed.as_bytes()[14..16] == SENTINEL_TAG)
        .then(|| id.to_owned())
}

/// An open event stream, read as it arrives.
pub struct EventStream {
    pub status: u16,
    pub headers: hyper::HeaderMap,
    /// The ID of the event with no data a stream opened without `Last-Event-ID` begins
    /// with, once [`EventStream::next`] has read past it.
    pub opening: Option<String>,
    body: axum::body::Body,
    /// What arrived and is not yet a whole block.
    buffer: String,
}

/// One server-sent event.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: String,
    pub data: serde_json::Value,
}

impl EventStream {
    fn new(response: hyper::Response<axum::body::Body>) -> EventStream {
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        EventStream {
            status,
            headers,
            opening: None,
            body: response.into_body(),
            buffer: String::new(),
        }
    }

    /// The next block of lines, a keep-alive comment included; `None` once the stream
    /// has ended. Panics if none arrives within
    /// [`HANG`].
    pub async fn next_block(&mut self) -> Option<String> {
        tokio::time::timeout(HANG, self.block())
            .await
            .expect("the event stream carried something in time")
    }

    /// The next event, skipping keep-alives, the opening ID (kept in
    /// [`EventStream::opening`]) and the sentinels of [`EventStream::quiet`]; `None` once
    /// the stream has ended. Panics if none arrives within
    /// [`HANG`].
    pub async fn next(&mut self) -> Option<Event> {
        let next = async {
            loop {
                let event = self.event().await?;
                if sentinel_of(&event.data).is_none() {
                    return Some(event);
                }
            }
        };
        tokio::time::timeout(HANG, next)
            .await
            .expect("the event stream carried an event in time")
    }

    /// The next event or sentinel, skipping keep-alives, within [`HANG`].
    async fn next_raw(&mut self) -> Option<Event> {
        tokio::time::timeout(HANG, self.event())
            .await
            .expect("the event stream carried an event in time")
    }

    /// The next event, which must be there; its `data`.
    pub async fn data(&mut self) -> serde_json::Value {
        self.next().await.expect("the stream is open").data
    }

    /// Panics if an event arrives, or the stream ends, before a sentinel the server
    /// publishes now. The hub delivers in publish order, and every handler publishes
    /// before it replies, so anything the test has ruled out would come before the
    /// sentinel. Sentinels of other calls, left unread in this stream, are skipped, as [`EventStream::next`] skips them.
    pub async fn quiet(&mut self, server: &TestServer) {
        self.quiet_but(server, false).await;
    }

    /// The same, but events about jobs may come before the sentinel: for a stream whose
    /// server has background jobs running, which the test is not about.
    pub async fn quiet_apart_from_jobs(&mut self, server: &TestServer) {
        self.quiet_but(server, true).await;
    }

    async fn quiet_but(&mut self, server: &TestServer, jobs_may_come: bool) {
        let sentinel = server.publish_sentinel();
        loop {
            let event = self
                .next_raw()
                .await
                .expect("the stream stayed open until the sentinel");
            match sentinel_of(&event.data) {
                Some(id) if id == sentinel => return,
                Some(_) => {}
                None if jobs_may_come && event.data["type"] == "job" => {}
                None => panic!("the stream was not quiet: {event:?}"),
            }
        }
    }

    /// Waits until the stream ends, which must be within [`HANG`] and with no event
    /// before.
    pub async fn ends(&mut self) {
        let event = self.next().await;
        assert_eq!(event, None, "an event came instead of the end");
    }

    async fn event(&mut self) -> Option<Event> {
        loop {
            let block = self.block().await?;
            let (mut id, mut data, mut has_data) = (None, String::new(), false);
            for line in block.lines() {
                let (field, value) = line.split_once(':').unwrap_or((line, ""));
                let value = value.strip_prefix(' ').unwrap_or(value);
                match field {
                    "" => {}
                    "id" => id = Some(value.to_owned()),
                    "data" => {
                        has_data = true;
                        data.push_str(value);
                    }
                    other => panic!("an event stream field this test does not expect: {other}"),
                }
            }
            if !has_data && let Some(id) = id {
                assert!(self.opening.is_none(), "a second ID-only event: {block:?}");
                self.opening = Some(id);
                continue;
            }
            if let Some(id) = id {
                return Some(Event {
                    id,
                    data: serde_json::from_str(&data)
                        .unwrap_or_else(|error| panic!("{data:?} is not JSON: {error}")),
                });
            }
            assert!(data.is_empty(), "an event with no id: {block:?}");
        }
    }

    async fn block(&mut self) -> Option<String> {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let block = self.buffer[..end].to_owned();
                self.buffer.drain(..end + 2);
                return Some(block);
            }
            // A connection the server ended abruptly ends the stream as a clean end does.
            let Ok(frame) = self.body.frame().await? else {
                return None;
            };
            if let Ok(data) = frame.into_data() {
                self.buffer
                    .push_str(std::str::from_utf8(&data).expect("the stream is UTF-8"));
            }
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
        exchange(
            self.connect().await,
            method,
            path,
            self.authorization.as_deref(),
            body,
        )
        .await
    }

    /// Opens the event stream, sending `last` as `Last-Event-ID` if given.
    pub async fn events(&self, last: Option<&str>) -> EventStream {
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(TokioIo::new(self.connect().await))
                .await
                .unwrap();
        tokio::spawn(connection);
        let mut request = Request::get("/api/events").header(hyper::header::HOST, "localhost");
        if let Some(authorization) = &self.authorization {
            request = request.header(hyper::header::AUTHORIZATION, authorization);
        }
        if let Some(last) = last {
            request = request.header("last-event-id", last);
        }
        let response = sender
            .send_request(request.body(Full::new(Bytes::new())).unwrap())
            .await
            .unwrap();
        EventStream::new(response.map(axum::body::Body::new))
    }

    pub async fn connect(&self) -> TcpStream {
        TcpStream::connect(("127.0.0.1", self.port))
            .await
            .unwrap_or_else(|error| panic!("could not connect to port {}: {error}", self.port))
    }
}

/// Somewhere for a local endpoint that is not a library's own place for it.
pub fn an_endpoint(scratch: &Scratch) -> PathBuf {
    if cfg!(windows) {
        // The scratch directory's name is this test's alone.
        let name = scratch.path().file_name().unwrap().display();
        PathBuf::from(format!(r"\\.\pipe\{name}"))
    } else {
        scratch.path().join("elsewhere.sock")
    }
}

/// Whether one attempt to open the local endpoint at `socket` works. Not
/// [`local_endpoint::connect`], which on Windows waits while the pipe is busy.
pub fn endpoint_answers(socket: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::net::UnixStream::connect(socket).is_ok();
    #[cfg(windows)]
    return std::fs::File::options()
        .read(true)
        .write(true)
        .open(socket)
        .is_ok();
}

/// Whether nothing is left of the local endpoint at `socket`: no socket file, or on
/// Windows no pipe that can be opened, since looking at a pipe's path opens it.
pub fn endpoint_is_gone(socket: &Path) -> bool {
    if cfg!(windows) {
        !endpoint_answers(socket)
    } else {
        !socket.exists()
    }
}

/// Sends one request over the local socket at `socket`, with `body` as JSON if given.
pub async fn request(
    socket: &Path,
    method: Method,
    path: &str,
    body: Option<serde_json::Value>,
) -> Reply {
    let stream = local_endpoint::connect(socket)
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
    exchange_with(stream, method, path, authorization, &[], body).await
}

/// [`exchange`] with more headers.
pub async fn exchange_with(
    stream: impl AsyncRead + AsyncWrite + Send + Unpin + 'static,
    method: Method,
    path: &str,
    authorization: Option<&str>,
    headers: &[(&str, &str)],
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
    for (name, value) in headers {
        request = request.header(*name, *value);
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
