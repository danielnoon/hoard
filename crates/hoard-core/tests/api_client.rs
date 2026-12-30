//! `ApiClient` against a real `hoard-server` on a scratch library: over the local socket
//! as the owner and over TCP as a paired device. Every operation in
//! `hoard_core::api::OPERATIONS` is called, and each is checked against what the server
//! returns.

use hoard_api::{
    API_VERSION, CodeKind, CodeStatus, DeviceChange, ErrorCode, Everything, FieldEdit,
    FieldRestore, FieldValue, GridQuery, Held, InviteRequest, ItemId, ItemStateChange, Place,
    ProveRequest, Role, Selection, SelectionChange, SummaryField, SummaryRequest, UserChange,
    Within,
};
use hoard_core::api::{ApiClient, ClientError, GridPlace};
use hoard_core::http::HttpError;
use hoard_core::pairing::{self, PairingLink};
use hoard_core::runtime::Core;
use hoard_core::secrets::{MemorySecretStore, SecretStore};

mod support;
use support::Harness;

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
    // Server info and the version check.
    let info = client.server_info().await.unwrap();
    assert_eq!(info.api_version, API_VERSION);
    assert_eq!(client.check_version().await.unwrap(), info);

    // Me.
    let me = client.me().await.unwrap();
    assert!(me.user.owner);
    assert_eq!(me.device.local, way == Way::Socket);
    assert!(!me.capabilities.is_empty());
    assert_eq!(me.addresses, vec![harness.base()]);

    // A proof, which the local device gets as one that matches for no one.
    let challenge = ProveRequest {
        device: me.device.id,
        challenge: "11".repeat(32),
    };
    let proof = client.prove(challenge.clone()).await.unwrap();
    assert_eq!(proof.library_id, info.library_id);
    assert_eq!(proof.proof.len(), 64);
    assert_eq!(client.prove(challenge).await.unwrap(), proof);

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
    // Turned off and on again, each change read back from the server. Over the socket,
    // which stays up when the network listener is off.
    let owner = harness.owner();
    assert!(!owner.change_sharing(false).await.unwrap().on);
    assert!(!owner.sharing().await.unwrap().on);
    assert!(owner.change_sharing(true).await.unwrap().on);
    assert!(owner.sharing().await.unwrap().on);

    // An invite: made, read, its state, then withdrawn.
    let made = client
        .invite(InviteRequest {
            name: "Ada".into(),
            role: Role::Viewer,
        })
        .await
        .unwrap();
    assert!(made.link.starts_with("hoard://pair?to="));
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
    let bea = pairing::pair(harness.tcp(), None, &link_of(&made), "Phone".into())
        .await
        .unwrap();
    assert_eq!(bea.user.name, "Bea");
    let beas = ApiClient::with_token(harness.tcp(), bea.address, bea.token);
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
    assert_eq!(refusal(beas.users().await), (403, ErrorCode::Forbidden));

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
        limit: Some(10),
        sort: None,
        until: None,
        only: None,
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
        client
            .grid(GridPlace::Trash, query.clone())
            .await
            .unwrap()
            .items[0]
            .id,
        id
    );
    assert_eq!(
        refusal(client.item(ItemId::new_v7(1, [7; 10])).await),
        (404, ErrorCode::NotFound)
    );

    // A change over a selection, and its undo.
    let id = harness.add_item().await;
    let change = |of, trashed| SelectionChange {
        of: Some(of),
        trashed: Some(trashed),
        ..SelectionChange::default()
    };
    let until = client.grid(GridPlace::All, query).await.unwrap().until;
    let everything = Selection::All(Everything {
        r#in: Within::Place { place: Place::All },
        sort: None,
        until: until.expect("All holds the item"),
        except: vec![],
    });
    let done = client.change_items(change(everything, true)).await.unwrap();
    let changed = done.changed.expect("few enough to name");
    assert_eq!(done.count, changed.len() as u64);
    assert!(changed.contains(&id), "{changed:?}");
    let undo = change(Selection::Items(changed.clone()), false);
    assert_eq!(
        client.change_items(undo).await.unwrap().count,
        changed.len() as u64
    );

    // An edit over a selection, what the items have in common then, and its undo.
    let edit = SelectionChange {
        of: Some(Selection::Items(vec![id])),
        field: Some(FieldEdit {
            key: "rating".into(),
            value: Some(FieldValue::Integer(4)),
        }),
        ..SelectionChange::default()
    };
    let was = client.change_items(edit).await.unwrap().was;
    let was = was.flatten().expect("few enough to send back");
    let rating = || async {
        let of = Selection::Items(vec![id]);
        let summary = client.summarise_items(SummaryRequest { of }).await.unwrap();
        assert_eq!(summary.count, 1);
        summary.fields[0].clone()
    };
    let held = |held, value| SummaryField {
        key: "rating".into(),
        held,
        value,
    };
    assert_eq!(
        rating().await,
        held(Held::Same, Some(FieldValue::Integer(4)))
    );
    let undo = SelectionChange {
        restore: Some(FieldRestore {
            key: "rating".into(),
            was,
        }),
        ..SelectionChange::default()
    };
    assert_eq!(client.change_items(undo).await.unwrap().count, 1);
    assert_eq!(rating().await, held(Held::None, None));

    // Deleting an item for good: only from the Trash.
    let id = harness.add_item().await;
    assert_eq!(
        refusal(client.delete_item(id).await),
        (409, ErrorCode::NotTrashed)
    );
    client
        .change_item(
            id,
            ItemStateChange {
                trashed: Some(true),
                ..ItemStateChange::default()
            },
        )
        .await
        .unwrap();
    client.delete_item(id).await.unwrap();
    assert_eq!(refusal(client.item(id).await), (404, ErrorCode::NotFound));

    // Emptying the Trash answers the job that does it.
    assert!(client.empty_trash().await.unwrap().job > 0);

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
    assert!(made.link.starts_with("hoard://pair?to="));
    let link = link_of(&made);
    assert_eq!(link.addresses(), [harness.base()]);

    // Looking twice uses nothing up.
    let look = pairing::look(harness.tcp(), None, &link).await.unwrap();
    assert_eq!(look.address, harness.base());
    assert_eq!(look.server.api_version, API_VERSION);
    assert_eq!(look.code.kind, CodeKind::Device);
    pairing::look(harness.tcp(), None, &link).await.unwrap();
    assert_eq!(
        owner.code_state(made.id).await.unwrap().state,
        CodeStatus::Waiting
    );

    // A link that nothing answers on is no connection, and the code stays usable.
    let dead = pairing::parse(&made.link.replace(&format!("%3A{}", harness.port), "%3A1")).unwrap();
    assert!(matches!(
        pairing::pair(harness.tcp(), None, &dead, "X".into())
            .await
            .unwrap_err()
            .error,
        ClientError::Http(HttpError::Connect { .. })
    ));
    assert_eq!(
        owner.code_state(made.id).await.unwrap().state,
        CodeStatus::Waiting
    );

    // Pairing gives the token, and `paired` reads it back from where it is kept.
    let paired = pairing::pair(harness.tcp(), None, &link, "Laptop".into())
        .await
        .unwrap();
    assert_eq!(paired.device.name, "Laptop");
    assert!(paired.user.owner);
    assert_eq!(paired.library_id, look.server.library_id);
    let key = pairing::token_key(&paired.library_id);
    secrets.set(key, paired.token.as_str().to_owned()).unwrap();
    let client =
        ApiClient::paired(harness.tcp(), paired.address, &paired.library_id, &secrets).unwrap();
    assert_eq!(client.me().await.unwrap().device.id, paired.device.id);

    // The same code again is spent.
    assert_eq!(
        refusal(
            pairing::pair(harness.tcp(), None, &link, "Again".into())
                .await
                .map_err(|unpaired| unpaired.error)
        ),
        (410, ErrorCode::CodeUsed)
    );

    calls_every_operation(&harness, &client, Way::Tcp).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_call_runs_through_the_core_runtime() {
    let harness = Harness::start().await;
    let core = Core::new().unwrap();
    let client = ApiClient::local(support::local(&harness.socket));
    let me = core
        .run(async move { client.me().await })
        .await
        .expect("the task finished")
        .expect("the call succeeded");
    assert!(me.user.owner);
    harness.stop().await;
}
