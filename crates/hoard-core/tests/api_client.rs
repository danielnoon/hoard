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

/// Which way a client reaches the server.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    /// The local socket: the owner, with no token, on the library's local device.
    Socket,
    /// TCP: a device the owner paired.
    Tcp,
}

/// Calls every operation in `OPERATIONS` through `client`, which is the owner's however
/// it connects, and asserts what the server returns. `use_code` is called through
/// `pairing::pair`, which needs no peer. `revoke_my_device` is refused for the local
/// device and ends a paired device's access, so it comes last.
async fn calls_every_operation(harness: &Harness, client: &ApiClient, way: Way) {
    let secrets = MemorySecretStore::new();

    // Server info and the version check.
    let info = client.server_info().await.unwrap();
    assert_eq!(info.api_version, API_VERSION);
    assert_eq!(client.check_version().await.unwrap(), info);

    // Me.
    let me = client.me().await.unwrap();
    assert!(me.user.owner);
    assert_eq!(me.device.local, way == Way::Socket);
    assert!(!me.capabilities.is_empty());

    // This device and the owner's devices.
    let renamed = client
        .change_this_device(DeviceChange {
            name: Some("Desk".into()),
            ..DeviceChange::default()
        })
        .await
        .unwrap();
    assert_eq!((renamed.id, renamed.name.as_str()), (me.device.id, "Desk"));
    let devices = client.my_devices().await.unwrap();
    assert!(
        devices
            .iter()
            .any(|d| d.id == me.device.id && d.name == "Desk")
    );

    // Sharing.
    let sharing = client.sharing().await.unwrap();
    assert!(sharing.on);
    assert_eq!(sharing.addresses, vec![harness.base()]);
    assert!(client.change_sharing(true).await.unwrap().on);

    // An invite: made, read, its state, then withdrawn.
    let made = client
        .invite(InviteRequest {
            name: "Ada".into(),
            role: Role::Viewer,
        })
        .await
        .unwrap();
    assert!(made.link.starts_with("hoard://pair?at="));
    let read = client.read_code(&made.code).await.unwrap();
    assert_eq!(
        (read.kind, read.user_name.as_str(), read.role),
        (CodeKind::Invite, "Ada", Role::Viewer)
    );
    assert_eq!(
        client.code_state(made.id).await.unwrap().state,
        CodeStatus::Waiting
    );
    client.withdraw_code(made.id).await.unwrap();
    assert_eq!(
        refusal(client.code_state(made.id).await),
        (404, ErrorCode::NotFound)
    );
    assert_eq!(
        refusal(client.withdraw_code(made.id).await),
        (404, ErrorCode::NotFound)
    );

    // A second invite, used over the network through `pairing::pair` (`use_code`).
    let made = client
        .invite(InviteRequest {
            name: "Bea".into(),
            role: Role::Viewer,
        })
        .await
        .unwrap();
    let bea = pairing::pair(harness.tcp(), &secrets, &link_of(&made), "Phone".into())
        .await
        .unwrap();
    assert_eq!(bea.user.name, "Bea");
    assert_eq!(
        client.code_state(made.id).await.unwrap().state,
        CodeStatus::Used
    );
    assert_eq!(
        refusal(
            client
                .invite(InviteRequest {
                    name: "Bea".into(),
                    role: Role::Editor,
                })
                .await
        ),
        (409, ErrorCode::NameTaken)
    );
    // A viewer's device is refused what an admin's is not.
    assert_eq!(
        refusal(bea.client.users().await),
        (403, ErrorCode::Forbidden)
    );

    // Users and their devices.
    let users = client.users().await.unwrap();
    assert!(users.iter().any(|u| u.id == bea.user.id));
    let changed = client
        .change_user(
            bea.user.id,
            UserChange {
                role: Some(Role::Editor),
                ..UserChange::default()
            },
        )
        .await
        .unwrap();
    assert_eq!((changed.id, changed.role), (bea.user.id, Role::Editor));
    let theirs = client.devices_of(bea.user.id).await.unwrap();
    assert_eq!(theirs.len(), 1);
    client
        .revoke_device(bea.user.id, theirs[0].id)
        .await
        .unwrap();
    assert!(client.devices_of(bea.user.id).await.unwrap().is_empty());
    client.remove_user(bea.user.id).await.unwrap();
    assert!(
        !client
            .users()
            .await
            .unwrap()
            .iter()
            .any(|u| u.id == bea.user.id)
    );
    assert_eq!(
        refusal(client.remove_user(bea.user.id).await),
        (404, ErrorCode::NotFound)
    );

    // Items and the grid.
    let id = harness.add_item().await;
    let item = client.item(id).await.unwrap();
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
        let range = client.grid(place, query.clone()).await.unwrap();
        assert_eq!((place, range.total), (place, count));
        assert_eq!(range.items.len() as u64, count);
    }
    client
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
    let item = client.item(id).await.unwrap();
    assert!(!item.inbox && item.trashed_at.is_some());
    assert_eq!(
        client.grid(GridPlace::Trash, query).await.unwrap().items[0].id,
        id
    );
    assert_eq!(
        refusal(client.item(ItemId::new_v7(1, [7; 10])).await),
        (404, ErrorCode::NotFound)
    );

    // A device code.
    let code = client.device_code().await.unwrap();
    assert_eq!(
        client.code_state(code.id).await.unwrap().kind,
        CodeKind::Device
    );

    // Revoking this device: the local one cannot be; a paired one loses its access.
    match way {
        Way::Socket => assert_eq!(
            refusal(client.revoke_my_device(me.device.id).await),
            (409, ErrorCode::Permanent)
        ),
        Way::Tcp => {
            client.revoke_my_device(me.device.id).await.unwrap();
            assert_eq!(
                refusal(client.me().await),
                (401, ErrorCode::Unauthenticated)
            );
        }
    }
}

#[tokio::test]
async fn the_owner_over_the_socket_calls_every_operation() {
    let harness = Harness::start().await;
    calls_every_operation(&harness, &harness.owner(), Way::Socket).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_paired_device_over_tcp_calls_every_operation() {
    let harness = Harness::start().await;
    let secrets = MemorySecretStore::new();

    // The owner makes a code for a device of their own; this device pairs from its link.
    let owner = harness.owner();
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

    // A link that nothing answers on is no connection, and the code stays usable.
    let dead = pairing::parse(&made.link.replace(&format!("%3A{}", harness.port), "%3A1")).unwrap();
    assert!(matches!(
        pairing::pair(harness.tcp(), &secrets, &dead, "X".into())
            .await
            .unwrap_err(),
        ClientError::Http(HttpError::Connect { .. })
    ));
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
    assert!(
        !secrets
            .get(key)
            .unwrap()
            .expect("a token was stored")
            .is_empty()
    );
    let client = ApiClient::paired(harness.tcp(), harness.base(), &secrets).unwrap();
    assert_eq!(client.me().await.unwrap().device.id, paired.device.id);

    // The same code again is spent.
    assert_eq!(
        refusal(pairing::pair(harness.tcp(), &secrets, &link, "Again".into()).await),
        (410, ErrorCode::CodeUsed)
    );

    calls_every_operation(&harness, &client, Way::Tcp).await;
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
