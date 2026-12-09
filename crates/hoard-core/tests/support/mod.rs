//! What the tests against a real `hoard-server` share: a scratch library served on
//! the test's runtime, over the local socket and a free TCP port.

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use hoard_api::{ItemId, Kind};
use hoard_core::api::ApiClient;
use hoard_core::http::{HttpClient, ReqwestHttpClient};
use hoard_server::items::{self, NewItem, NewVersion};
use hoard_server::{ServeOptions, Server};
use tokio::io::AsyncWriteExt;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

#[path = "../../../hoard-server/src/scratch.rs"]
pub mod scratch;
use scratch::Scratch;

/// A server on the test's runtime with its network listener open on a free port.
pub struct Harness {
    pub socket: PathBuf,
    pub port: u16,
    pub state: hoard_server::api::AppState,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
    // Last, so the directory outlives the server.
    _scratch: Scratch,
}

impl Harness {
    pub async fn start() -> Harness {
        Harness::start_with(false, 0).await
    }

    /// A server with its network listener closed, to open on `port`, where a link's
    /// address will then reach it.
    pub async fn local_only(port: u16) -> Harness {
        Harness::start_with(true, port).await
    }

    async fn start_with(local_only: bool, port: u16) -> Harness {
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
        let port = state.sharing.port();
        // A closed listener on port 0 has no port to name yet.
        // As `TestServer::sharing` does: a link's `at` then reaches the listener
        // whatever routes the machine has.
        state
            .sharing
            .fix_addresses(vec![format!("http://127.0.0.1:{port}")]);
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(server.run(async {
            let _ = stopped.await;
        }));
        Harness {
            socket,
            port,
            state,
            stop: Some(stop),
            task: Some(task),
            _scratch: scratch,
        }
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The owner's client, over the local socket.
    pub fn owner(&self) -> ApiClient {
        ApiClient::local(Arc::new(ReqwestHttpClient::unix_socket(&self.socket)))
    }

    pub fn tcp(&self) -> Arc<dyn HttpClient> {
        Arc::new(ReqwestHttpClient::new())
    }

    /// Adds an item as `TestServer::add_item` does: a blob, then the item.
    pub async fn add_item(&self) -> ItemId {
        let mut writer = self.state.blobs.writer().await.expect("a blob is written");
        writer.write_all(b"test blob").await.unwrap();
        let pages = vec![NewVersion {
            blob: writer.finish().await.expect("a blob is stored"),
            file_name: Some("file.png".into()),
            media_type: None,
            kind: Kind::Image,
        }];
        self.state
            .database
            .write(move |tx| {
                let owner = hoard_server::accounts::users::owner(tx)?;
                Ok::<_, hoard_server::accounts::Error>(
                    items::create(
                        tx,
                        &NewItem {
                            pages,
                            attachments: vec![],
                        },
                        owner.id,
                    )
                    .expect("an item is created"),
                )
            })
            .await
            .expect("an item is added")
    }

    pub async fn stop(mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.task.take().unwrap().await.unwrap().unwrap();
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}
