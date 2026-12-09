//! `ApiClient` against a real `hoard-server` on a scratch library: over the local socket
//! as the owner and over TCP as a paired device. Every operation in
//! `hoard_core::api::OPERATIONS` is called, and each is checked against what the server
//! returns.

use std::path::PathBuf;
use std::sync::Arc;

use hoard_api::{
    API_VERSION, CodeKind, CodeStatus, DeviceChange, ErrorCode, GridQuery, InviteRequest, ItemId,
    ItemStateChange, Kind, Role, UserChange,
};
use hoard_core::api::{ApiClient, ClientError, GridPlace};
use hoard_core::http::{HttpClient, HttpError, ReqwestHttpClient};
use hoard_core::pairing::{self, PairingLink};
use hoard_core::runtime::Core;
use hoard_core::secrets::{MemorySecretStore, SecretStore};
use hoard_server::items::{self, NewItem, NewVersion};
use hoard_server::{ServeOptions, Server};
use tokio::io::AsyncWriteExt;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

#[path = "../../hoard-server/src/scratch.rs"]
mod scratch;
use scratch::Scratch;

/// A server on the test's runtime with its network listener open on a free port.
struct Harness {
    socket: PathBuf,
    port: u16,
    state: hoard_server::api::AppState,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
    // Last, so the directory outlives the server.
    _scratch: Scratch,
}

impl Harness {
    async fn start() -> Harness {
        let scratch = Scratch::new();
        let server = Server::open(&ServeOptions {
            library: scratch.path().join("library"),
            socket: None,
            local_only: false,
            port: 0,
        })
        .await
        .expect("the server starts on a fresh library");
        let socket = server.socket().to_owned();
        let state = server.state();
        let port = state.sharing.port();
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

    fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The owner's client, over the local socket.
    fn owner(&self) -> ApiClient {
        ApiClient::local(Arc::new(ReqwestHttpClient::unix_socket(&self.socket)))
    }

    fn tcp(&self) -> Arc<dyn HttpClient> {
        Arc::new(ReqwestHttpClient::new())
    }

    /// Adds an item as `TestServer::add_item` does: a blob, then the item.
    async fn add_item(&self) -> ItemId {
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

    async fn stop(mut self) {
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

fn refusal<T: std::fmt::Debug>(result: Result<T, ClientError>) -> (u16, ErrorCode) {
    match result {
        Err(ClientError::Refused { status, code, .. }) => (status, code),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A pairing link for `code`, as the server made it.
fn link_of(made: &hoard_api::CodeMade) -> PairingLink {
    pairing::parse(&made.link).expect("the server's link parses")
}

#[tokio::test]
async fn the_owner_over_the_socket_calls_every_operation() {
    let harness = Harness::start().await;
    let owner = harness.owner();

    // Server info and the version check.
    let info = owner.server_info().await.unwrap();
    assert_eq!(info.api_version, API_VERSION);
    assert_eq!(owner.check_version().await.unwrap(), info);

    // Me.
    let me = owner.me().await.unwrap();
    assert!(me.user.owner && me.device.local);
    assert!(!me.capabilities.is_empty());

    // This device and the owner's devices.
    let renamed = owner
        .change_this_device(DeviceChange {
            name: Some("Desk".into()),
            ..DeviceChange::default()
        })
        .await
        .unwrap();
    assert_eq!(renamed.name, "Desk");
    let devices = owner.my_devices().await.unwrap();
    assert!(
        devices
            .iter()
            .any(|d| d.id == me.device.id && d.name == "Desk")
    );

    // Sharing.
    let sharing = owner.sharing().await.unwrap();
    assert!(sharing.on);
    assert_eq!(sharing.addresses, vec![harness.base()]);
    assert!(owner.change_sharing(true).await.unwrap().on);

    // An invite: made, read, its state, then withdrawn.
    let made = owner
        .invite(InviteRequest {
            name: "Ada".into(),
            role: Role::Viewer,
        })
        .await
        .unwrap();
    assert!(made.link.starts_with("hoard://pair?at="));
    let read = owner.read_code(&made.code).await.unwrap();
    assert_eq!(
        (read.kind, read.user_name.as_str(), read.role),
        (CodeKind::Invite, "Ada", Role::Viewer)
    );
    assert_eq!(
        owner.code_state(made.id).await.unwrap().state,
        CodeStatus::Waiting
    );
    owner.withdraw_code(made.id).await.unwrap();
    assert_eq!(
        refusal(owner.code_state(made.id).await),
        (404, ErrorCode::NotFound)
    );

    // A second invite, used over the network through `pairing::pair`.
    let made = owner
        .invite(InviteRequest {
            name: "Bea".into(),
            role: Role::Viewer,
        })
        .await
        .unwrap();
    let secrets = MemorySecretStore::new();
    let paired = pairing::pair(harness.tcp(), &secrets, &link_of(&made), "Phone".into())
        .await
        .unwrap();
    assert_eq!(paired.user.name, "Bea");
    assert_eq!(
        owner.code_state(made.id).await.unwrap().state,
        CodeStatus::Used
    );

    assert_eq!(
        refusal(
            owner
                .invite(InviteRequest {
                    name: "Bea".into(),
                    role: Role::Editor,
                })
                .await
        ),
        (409, ErrorCode::NameTaken)
    );

    // Users and their devices.
    let users = owner.users().await.unwrap();
    assert_eq!(users.len(), 2);
    let bea = paired.user.id;
    let changed = owner
        .change_user(
            bea,
            UserChange {
                role: Some(Role::Editor),
                ..UserChange::default()
            },
        )
        .await
        .unwrap();
    assert_eq!((changed.id, changed.role), (bea, Role::Editor));
    let theirs = owner.devices_of(bea).await.unwrap();
    assert_eq!(theirs.len(), 1);
    owner.revoke_device(bea, theirs[0].id).await.unwrap();
    assert!(owner.devices_of(bea).await.unwrap().is_empty());
    owner.remove_user(bea).await.unwrap();
    assert_eq!(owner.users().await.unwrap().len(), 1);
    assert_eq!(
        refusal(owner.remove_user(bea).await),
        (404, ErrorCode::NotFound)
    );

    // Items and the grid.
    let id = harness.add_item().await;
    let item = owner.item(id).await.unwrap();
    assert_eq!((item.id, item.page_count, item.inbox), (id, 1, true));
    let query = GridQuery {
        offset: 0,
        limit: 10,
        order: None,
        until: None,
    };
    for (place, count) in [
        (GridPlace::All, 1),
        (GridPlace::Inbox, 1),
        (GridPlace::Trash, 0),
    ] {
        let range = owner.grid(place, query.clone()).await.unwrap();
        assert_eq!((place, range.total), (place, count));
        assert_eq!(range.items.len() as u64, count);
    }
    owner
        .change_item(
            id,
            ItemStateChange {
                inbox: Some(false),
                trashed: Some(true),
                ..ItemStateChange::default()
            },
        )
        .await
        .unwrap();
    let item = owner.item(id).await.unwrap();
    assert!(!item.inbox && item.trashed_at.is_some());
    assert_eq!(
        owner.grid(GridPlace::Trash, query).await.unwrap().items[0].id,
        id
    );
    assert_eq!(
        refusal(owner.item(ItemId::new_v7(1, [7; 10])).await),
        (404, ErrorCode::NotFound)
    );

    // A device code, over the socket.
    let code = owner.device_code().await.unwrap();
    assert_eq!(
        owner.code_state(code.id).await.unwrap().kind,
        CodeKind::Device
    );

    harness.stop().await;
}

#[tokio::test]
async fn a_paired_device_over_tcp_does_what_its_role_allows() {
    let harness = Harness::start().await;
    let owner = harness.owner();
    let item = harness.add_item().await;
    let secrets = MemorySecretStore::new();

    // The owner makes a code for a device of their own; this device pairs from its link.
    let made = owner.device_code().await.unwrap();
    assert!(made.link.starts_with("hoard://pair?at="));
    let link = link_of(&made);
    assert_eq!(link.at(), harness.base());

    // Looking twice uses nothing up.
    let look = pairing::look(harness.tcp(), &link).await.unwrap();
    assert_eq!(look.server.api_version, API_VERSION);
    assert_eq!(look.code.kind, CodeKind::Device);
    pairing::look(harness.tcp(), &link).await.unwrap();
    assert_eq!(
        owner.code_state(made.id).await.unwrap().state,
        CodeStatus::Waiting
    );

    // Pairing keeps the token, and `paired` reads it back.
    let paired = pairing::pair(harness.tcp(), &secrets, &link, "Laptop".into())
        .await
        .unwrap();
    assert_eq!(paired.device.name, "Laptop");
    assert!(paired.user.owner);
    let key = pairing::token_key(&harness.base());
    let stored = secrets.get(key).unwrap().expect("a token was stored");
    assert!(!stored.is_empty());
    let client = ApiClient::paired(harness.tcp(), harness.base(), &secrets).unwrap();
    let me = client.me().await.unwrap();
    assert_eq!(me.device.id, paired.device.id);
    assert!(!me.device.local);

    // The same code again is spent.
    assert_eq!(
        refusal(pairing::pair(harness.tcp(), &secrets, &link, "Again".into()).await),
        (410, ErrorCode::CodeUsed)
    );

    // What the device may read and do.
    assert_eq!(client.item(item).await.unwrap().id, item);
    assert_eq!(
        client.sharing().await.unwrap().addresses,
        vec![harness.base()]
    );
    let query = GridQuery {
        offset: 0,
        limit: 10,
        order: None,
        until: None,
    };
    assert_eq!(client.grid(GridPlace::All, query).await.unwrap().total, 1);
    let renamed = client
        .change_this_device(DeviceChange {
            shows_sensitive: Some(true),
            ..DeviceChange::default()
        })
        .await
        .unwrap();
    assert!(renamed.shows_sensitive);
    assert_eq!(client.my_devices().await.unwrap().len(), 2);

    // A viewer's device is refused what an admin's is not.
    let invite = owner
        .invite(InviteRequest {
            name: "Cy".into(),
            role: Role::Viewer,
        })
        .await
        .unwrap();
    let viewer = pairing::pair(
        harness.tcp(),
        &MemorySecretStore::new(),
        &link_of(&invite),
        "Tab".into(),
    )
    .await
    .unwrap()
    .client;
    assert_eq!(refusal(viewer.users().await), (403, ErrorCode::Forbidden));

    // A link that nothing answers on is no connection, and the code stays usable.
    let next = owner.device_code().await.unwrap();
    let dead = pairing::parse(&next.link.replace(&format!("%3A{}", harness.port), "%3A1")).unwrap();
    assert!(matches!(
        pairing::pair(harness.tcp(), &secrets, &dead, "X".into())
            .await
            .unwrap_err(),
        ClientError::Http(HttpError::Connect { .. })
    ));
    assert_eq!(
        owner.code_state(next.id).await.unwrap().state,
        CodeStatus::Waiting
    );

    // Revoking the device ends its access.
    client.revoke_my_device(paired.device.id).await.unwrap();
    assert_eq!(
        refusal(client.me().await),
        (401, ErrorCode::Unauthenticated)
    );

    harness.stop().await;
}

#[tokio::test]
async fn a_call_runs_through_the_core_runtime() {
    let harness = Harness::start().await;
    let core = Core::new().unwrap();
    let client = ApiClient::local(Arc::new(ReqwestHttpClient::unix_socket(&harness.socket)));
    let me = core
        .run(async move { client.me().await })
        .await
        .expect("the task finished")
        .expect("the call succeeded");
    assert!(me.user.owner);
    harness.stop().await;
}
