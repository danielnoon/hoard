//! The shell view-model, against a real `hoard-server`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionId, ErrorCode, InviteRequest, ItemId, ItemStateChange, NewCollection, Role,
    SmartQuery,
};
use hoard_core::api::{ApiClient, ClientError, GridPlace};
use hoard_core::grid::GridStatus;
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG};
use hoard_core::libraries::{BUNDLED_ID, HoardCore, LibraryRole};
use hoard_core::listener::ListenerError;
use hoard_core::query::TextUnits;
use hoard_core::secrets::{MemorySecretStore, SecretStore};
use hoard_core::sharing::{SharingListener, SharingState};
use hoard_core::shell::{
    Abilities, ConnectionEnd, LastShown, MakeCollectionError, NameProblem, Place, ShellCollection,
    ShellCollectionKind, ShellConnection, ShellError, ShellListener, ShellModel, ShellState,
    StateError, TrashEmptying,
};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness, count};

#[derive(Default)]
struct Recorder {
    states: Mutex<Vec<ShellState>>,
}

impl Recorder {
    fn last(&self) -> Option<ShellState> {
        self.states.lock().unwrap().last().cloned()
    }

    /// Waits up to `within` until the last state told satisfies `ok`.
    async fn until(
        &self,
        what: &str,
        within: Duration,
        ok: impl Fn(&ShellState) -> bool,
    ) -> ShellState {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            if let Some(state) = self.last().filter(&ok) {
                return state;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "no state with {what}; the last was {:?}",
                self.last()
            );
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces the shell's state; the deadline above bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl ShellListener for Recorder {
    fn on_change(&self, state: ShellState) -> Result<(), ListenerError> {
        self.states.lock().unwrap().push(state);
        Ok(())
    }
}

const SOON: Duration = HANG;

fn connected(state: &ShellState) -> bool {
    state.connection == ShellConnection::Connected
        && state.role.is_some()
        && state.inbox_count.is_some()
        && state.collections.is_some()
}

struct Desktop {
    core: Arc<HoardCore>,
    shell: Arc<ShellModel>,
    open: Arc<std::sync::atomic::AtomicUsize>,
    requests: Arc<Mutex<Vec<String>>>,
    /// The streams opened and let go, in order.
    events: Arc<Mutex<Vec<String>>>,
    /// Holds the bundled client's requests; none for a core with no bundled library.
    gate: Option<Arc<GatedClient>>,
    /// How many of the bundled library's next streams are refused with a 401.
    refuse: Arc<std::sync::atomic::AtomicUsize>,
    secrets: Arc<MemorySecretStore>,
    dir: Scratch,
}

/// A core with `harness` as its bundled library; made off the runtime's threads, since
/// it reads the server before it returns.
async fn desktop(harness: &Harness) -> Desktop {
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let tap = Counting::new(&harness.socket);
    let (open, requests) = (tap.open.clone(), tap.requests.clone());
    let (events, gate, refuse) = (tap.events.clone(), tap.gate.clone(), tap.refuse.clone());
    let core = core_in(&dir, harness, &secrets, Some(tap)).await;
    Desktop {
        shell: core.shell(),
        core,
        open,
        requests,
        events,
        gate: Some(gate),
        refuse,
        secrets,
        dir,
    }
}

async fn core_in(
    dir: &Scratch,
    harness: &Harness,
    secrets: &Arc<MemorySecretStore>,
    bundled: Option<Counting>,
) -> Arc<HoardCore> {
    let (store, tcp, secrets) = (dir.path().join("device"), harness.tcp(), secrets.clone());
    tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            secrets,
            store.to_string_lossy().into_owned(),
            bundled.map(|tap| Arc::new(tap) as _),
            None,
        )
        .expect("a core starts")
    })
    .await
    .unwrap()
}

/// A core with no bundled library, paired as a new user with `role`.
async fn paired(harness: &Harness, name: &str, role: Role) -> (Desktop, String) {
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness, &secrets, None).await;
    let link = harness
        .owner()
        .invite(InviteRequest {
            name: name.into(),
            role,
        })
        .await
        .unwrap()
        .link;
    let library = core.pair(link, "Phone".into()).await.unwrap();
    (
        Desktop {
            shell: core.shell(),
            core,
            open: Arc::default(),
            requests: Arc::default(),
            events: Arc::default(),
            gate: None,
            refuse: Arc::default(),
            secrets,
            dir,
        },
        library.id,
    )
}

async fn make(owner: &ApiClient, name: &str, parent: Option<i64>) -> i64 {
    owner
        .make_collection(NewCollection {
            name: name.into(),
            parent: parent.map(CollectionId),
            smart: None,
        })
        .await
        .unwrap()
        .id
        .0
}

async fn inbox_total(owner: &ApiClient) -> u64 {
    owner
        .grid(
            GridPlace::Inbox,
            hoard_api::GridQuery {
                offset: 0,
                limit: 1,
                sort: None,
                until: None,
            },
        )
        .await
        .unwrap()
        .total
}

#[tokio::test]
async fn watching_gives_the_library_the_user_the_inbox_and_the_collections() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    harness.add_item().await;
    harness.add_item().await;
    let hands = make(&owner, "Hands", None).await;
    make(&owner, "Inner", Some(hands)).await;
    let smart = owner
        .make_collection(NewCollection {
            name: "Cats".into(),
            parent: None,
            smart: Some(SmartQuery {
                query: String::new(),
                sort: None,
            }),
        })
        .await
        .unwrap()
        .id
        .0;
    let desktop = desktop(&harness).await;

    // Before anything watches: the entry's names, the rest unknown.
    let before = desktop.shell.state();
    assert_eq!(before.library.as_deref(), Some(BUNDLED_ID));
    assert_eq!(before.role, None);
    assert_eq!(before.server_version, None);
    assert_eq!(before.connection, ShellConnection::Connecting);

    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    let state = recorder.until("everything read", SOON, connected).await;
    assert_eq!(state.name, owner.server_info().await.unwrap().library_name);
    assert_eq!(state.user_name, owner.me().await.unwrap().user.name);
    assert_eq!(
        state.server_version,
        Some(owner.server_info().await.unwrap().server_version)
    );
    assert_eq!(state.role, Some(LibraryRole::Admin));
    assert_eq!(
        state.abilities,
        Abilities {
            add: true,
            make_collection: true,
            see_trash: true,
            administer: true,
            edit: true,
            make_tags: true,
            triage: true,
            delete_for_good: true,
        }
    );
    assert_eq!(state.inbox_count, Some(2));
    assert_eq!(
        state.collections,
        Some(vec![
            ShellCollection {
                id: hands,
                name: "Hands".into(),
                kind: ShellCollectionKind::Regular
            },
            ShellCollection {
                id: smart,
                name: "Cats".into(),
                kind: ShellCollectionKind::Smart
            },
        ])
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_viewer_has_no_abilities_and_cannot_make_a_collection() {
    let harness = Harness::start().await;
    let (viewer, _) = paired(&harness, "Ada", Role::Viewer).await;
    let recorder = Arc::new(Recorder::default());
    viewer.shell.watch(recorder.clone());
    let state = recorder.until("read", SOON, connected).await;
    assert_eq!(state.user_name, "Ada");
    assert_eq!(state.role, Some(LibraryRole::Viewer));
    assert_eq!(
        state.abilities,
        Abilities {
            add: false,
            make_collection: false,
            see_trash: false,
            administer: false,
            edit: false,
            make_tags: false,
            triage: false,
            delete_for_good: false,
        }
    );
    assert_eq!(
        viewer.shell.make_collection("Hands".into(), None).await,
        Err(MakeCollectionError::NotAllowed)
    );
    harness.stop().await;
}

#[tokio::test]
async fn another_devices_new_collection_reaches_the_shell_without_a_reload() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    let reloads = count(&desktop.requests, "GET /API/ME");

    let id = make(&owner, "Hands", None).await;
    let state = recorder
        .until("the new collection", SOON, |s| {
            s.collections
                .as_ref()
                .is_some_and(|list| list.iter().any(|c| c.id == id))
        })
        .await;
    assert_eq!(state.connection, ShellConnection::Connected);
    assert_eq!(
        count(&desktop.requests, "GET /API/ME"),
        reloads,
        "no reload"
    );
    harness.stop().await;
}

#[tokio::test]
async fn an_admins_change_of_this_users_role_reaches_the_shell_without_a_reconnect() {
    let harness = Harness::start().await;
    let (viewer, _) = paired(&harness, "Ada", Role::Viewer).await;
    let recorder = Arc::new(Recorder::default());
    viewer.shell.watch(recorder.clone());
    let before = recorder.until("read", SOON, connected).await;
    assert_eq!(before.role, Some(LibraryRole::Viewer));
    assert!(!before.abilities.add);
    assert!(!before.abilities.edit && !before.abilities.make_tags);
    assert!(!before.abilities.triage && !before.abilities.delete_for_good);

    let owner = harness.owner();
    let ada = owner
        .users()
        .await
        .unwrap()
        .into_iter()
        .find(|u| u.name == "Ada")
        .unwrap();
    owner
        .change_user(
            ada.id,
            hoard_api::UserChange {
                role: Some(Role::Editor),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let after = recorder
        .until("the new role", SOON, |s| {
            s.role == Some(LibraryRole::Editor)
        })
        .await;
    assert!(after.abilities.add);
    // An editor may edit items and make tags.
    assert!(after.abilities.edit && after.abilities.make_tags);
    // And triage, but not delete for good.
    assert!(after.abilities.triage && !after.abilities.delete_for_good);
    assert_eq!(after.connection, ShellConnection::Connected);
    harness.stop().await;
}

#[tokio::test]
async fn a_change_of_the_sensitive_switches_reads_the_inbox_count_again() {
    let harness = Harness::start().await;
    let owner = harness.owner();
    // Made before anything watches: no notice is needed.
    let item = harness.add_item().await;
    owner
        .change_item(
            item,
            ItemStateChange {
                sensitive: Some(true),
                ..ItemStateChange::default()
            },
        )
        .await
        .unwrap();
    let (viewer, _) = paired(&harness, "Ada", Role::Viewer).await;
    let recorder = Arc::new(Recorder::default());
    viewer.shell.watch(recorder.clone());
    let before = recorder.until("read", SOON, connected).await;
    assert_eq!(before.inbox_count, Some(0), "the item is sensitive");

    // The device opts in, then the admin grants the right: the grant is the notice that
    // changes what the Inbox holds for Ada.
    viewer
        .core
        .active_client()
        .unwrap()
        .change_this_device(hoard_api::DeviceChange {
            shows_sensitive: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();
    let ada = owner
        .users()
        .await
        .unwrap()
        .into_iter()
        .find(|u| u.name == "Ada")
        .unwrap();
    owner
        .change_user(
            ada.id,
            hoard_api::UserChange {
                sensitive_granted: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    recorder
        .until("the sensitive item counted", SOON, |s| {
            s.inbox_count == Some(1)
        })
        .await;
    harness.stop().await;
}

#[tokio::test]
async fn the_inbox_count_follows_the_server_without_a_reload() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder
        .until("an empty Inbox", SOON, |s| {
            connected(s) && s.inbox_count == Some(0)
        })
        .await;
    let reloads = count(&desktop.requests, "GET /API/ME");

    let first = harness.commit_item().await;
    recorder
        .until("one in the Inbox", SOON, |s| s.inbox_count == Some(1))
        .await;
    owner
        .change_item(
            first,
            ItemStateChange {
                inbox: Some(false),
                ..ItemStateChange::default()
            },
        )
        .await
        .unwrap();
    recorder
        .until("none in the Inbox", SOON, |s| s.inbox_count == Some(0))
        .await;

    // A burst ends with the right count, and costs fewer reads than notices.
    let before = count(&desktop.requests, "GET /API/PLACES/INBOX/ITEMS");
    let mut ids = Vec::new();
    for _ in 0..30 {
        ids.push(harness.add_item().await);
    }
    for id in ids {
        harness
            .state
            .events
            .items_changed(hoard_server::events::ItemsChange {
                items: vec![id],
                places: vec![hoard_api::Place::All, hoard_api::Place::Inbox],
                device: None,
                hidden: false,
            });
    }
    recorder
        .until("thirty in the Inbox", SOON, |s| s.inbox_count == Some(30))
        .await;
    assert_eq!(inbox_total(&owner).await, 30);
    let reads = count(&desktop.requests, "GET /API/PLACES/INBOX/ITEMS") - before;
    assert!(reads <= 4, "{reads} reads for 30 notices");
    assert_eq!(
        count(&desktop.requests, "GET /API/ME"),
        reloads,
        "no reload"
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_collection_is_made_and_listed_before_the_answer() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    let before = desktop.shell.state().collections.unwrap();

    let hands = desktop
        .shell
        .make_collection("  Hands ".into(), None)
        .await
        .unwrap();
    assert_eq!(hands.name, "Hands");
    assert_eq!(hands.kind, ShellCollectionKind::Regular);
    let listed = desktop.shell.state().collections.unwrap();
    assert_eq!(listed.last(), Some(&hands));
    assert_eq!(listed.len(), before.len() + 1);

    let inner = desktop
        .shell
        .make_collection("Inner".into(), Some(hands.id))
        .await
        .unwrap();
    assert_eq!(inner.name, "Inner");
    assert_eq!(desktop.shell.state().collections.unwrap(), listed);

    assert_eq!(
        desktop.shell.make_collection("hands".into(), None).await,
        Err(MakeCollectionError::NameTaken)
    );
    assert_eq!(
        desktop
            .shell
            .make_collection("Inner".into(), Some(hands.id))
            .await,
        Err(MakeCollectionError::NameTaken)
    );
    assert_eq!(
        desktop
            .shell
            .make_collection("Lost".into(), Some(99_999))
            .await,
        Err(MakeCollectionError::ParentGone)
    );

    // Names the core refuses, sent to no server, and refused by the server too.
    let posts = count(&desktop.requests, "POST /API/COLLECTIONS");
    let long = "x".repeat(129);
    for (name, problem) in [
        ("", NameProblem::Empty),
        ("   ", NameProblem::Empty),
        (long.as_str(), NameProblem::TooLong),
        ("tab\there", NameProblem::ControlCharacter),
        ("a/b", NameProblem::Slash),
    ] {
        assert_eq!(
            desktop.shell.make_collection(name.into(), None).await,
            Err(MakeCollectionError::InvalidName { problem }),
            "{name:?}"
        );
        match owner
            .make_collection(NewCollection {
                name: name.into(),
                parent: None,
                smart: None,
            })
            .await
        {
            Err(ClientError::Refused {
                code: ErrorCode::InvalidRequest,
                ..
            }) => {}
            other => panic!("the server took {name:?}: {other:?}"),
        }
    }
    assert_eq!(count(&desktop.requests, "POST /API/COLLECTIONS"), posts,);
    harness.stop().await;
}

#[tokio::test]
async fn switching_follows_the_library_and_closes_the_first_ones_stream() {
    let first = Harness::local_only(0).await;
    first.add_item().await;
    let second = Harness::start().await;
    for _ in 0..3 {
        second.add_item().await;
    }
    let desktop = desktop(&first).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder
        .until("the bundled library", SOON, |s| {
            connected(s) && s.inbox_count == Some(1)
        })
        .await;
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);

    let link = second.owner().device_code().await.unwrap().link;
    let library = desktop.core.pair(link, "Phone".into()).await.unwrap();
    let state = recorder
        .until("the paired library", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(library.id.as_str())
        })
        .await;
    assert_eq!(state.inbox_count, Some(3));
    assert!(state.server_version.is_some());
    assert_eq!(state.name, library.name);
    assert_eq!(state.user_name, library.user_name);
    tokio::time::timeout(SOON, async {
        while desktop.open.load(Ordering::SeqCst) != 0 {
            #[allow(clippy::disallowed_methods, reason = "a poll: nothing announces that the first library's stream closed; SOON bounds it")]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the first library's stream is still open");

    desktop.core.switch(BUNDLED_ID.into()).unwrap();
    let state = recorder
        .until("the bundled library again", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(BUNDLED_ID)
        })
        .await;
    assert_eq!(state.inbox_count, Some(1));
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);

    // Forgetting the active library moves the shell to the next one.
    desktop.core.switch(library.id.clone()).unwrap();
    recorder
        .until("the paired library", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(library.id.as_str())
        })
        .await;
    desktop.core.forget(library.id).await.unwrap();
    recorder
        .until("the bundled library", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(BUNDLED_ID)
        })
        .await;
    first.stop().await;
    second.stop().await;
}

#[tokio::test]
async fn forgetting_the_last_library_leaves_the_shell_with_none() {
    let harness = Harness::start().await;
    let (desktop, id) = paired(&harness, "Ada", Role::Viewer).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    assert_eq!(desktop.shell.keep_last_shown(Place::Inbox, 4), Ok(()));

    desktop.core.forget(id).await.unwrap();
    let state = recorder
        .until("no library", SOON, |s| s.library.is_none())
        .await;
    assert_eq!(
        state,
        ShellState {
            library: None,
            name: String::new(),
            user_name: String::new(),
            server_version: None,
            role: None,
            abilities: Abilities {
                add: false,
                make_collection: false,
                see_trash: false,
                administer: false,
                edit: false,
                make_tags: false,
                triage: false,
                delete_for_good: false,
            },
            inbox_count: None,
            collections: None,
            connection: ShellConnection::NoLibrary,
            emptying: TrashEmptying::No,
        }
    );
    assert_eq!(desktop.shell.last_shown(), None);
    assert_eq!(
        desktop.shell.keep_last_shown(Place::All, 0),
        Err(ShellError::NoLibrary)
    );
    assert_eq!(
        desktop.shell.make_collection("Hands".into(), None).await,
        Err(MakeCollectionError::NoLibrary)
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_revoked_device_ends_with_its_reason() {
    let harness = Harness::start().await;
    let (desktop, _) = paired(&harness, "Ada", Role::Viewer).await;
    let owner = harness.owner();
    let ada = owner
        .users()
        .await
        .unwrap()
        .into_iter()
        .find(|user| user.name == "Ada")
        .unwrap();
    for device in owner.devices_of(ada.id).await.unwrap() {
        owner.revoke_device(ada.id, device.id).await.unwrap();
    }
    let recorder = Arc::new(Recorder::default());
    let id = desktop.shell.watch(recorder.clone());
    let state = recorder
        .until("the end", SOON, |s| {
            matches!(s.connection, ShellConnection::Ended { .. })
        })
        .await;
    assert_eq!(
        state.connection,
        ShellConnection::Ended {
            reason: ConnectionEnd::DeviceRevoked
        }
    );
    // The last unwatch leaves an end as it is. This check has no sentinel: nothing
    // observable orders after the follower's handling of the toggle (it drops the session
    // and loops; a change of library would reset the state, which is not the case under
    // test, and a toggle back makes it end again, which looks the same). So it holds by
    // the code, not by waiting: `follow` (`shell/mod.rs`) starts the state over only for
    // another active library, and none is here. A follower that reset on a toggle would
    // go unseen here (an issue to file).
    desktop.shell.unwatch(id);
    assert_eq!(desktop.shell.state().connection, state.connection);
    harness.stop().await;
}

#[tokio::test]
async fn a_library_with_no_token_kept_shows_an_end_however_often_it_is_watched() {
    let harness = Harness::start().await;
    let (desktop, id) = paired(&harness, "Ada", Role::Viewer).await;
    let (dir, secrets) = (desktop.dir, desktop.secrets);
    drop(desktop.shell);
    drop(desktop.core);
    secrets.remove(hoard_core::pairing::token_key(&id)).unwrap();
    let core = core_in(&dir, &harness, &secrets, None).await;
    let shell = core.shell();
    let ended = ShellConnection::Ended {
        reason: ConnectionEnd::DeviceRevoked,
    };
    let recorder = Arc::new(Recorder::default());
    let first = shell.watch(recorder.clone());
    recorder
        .until("the end", SOON, |s| s.connection == ended)
        .await;
    let second = shell.watch(Arc::new(Recorder::default()));
    shell.unwatch(first);
    shell.unwatch(second);
    shell.watch(Arc::new(Recorder::default()));
    // As above, no sentinel, and a follower that reset on a toggle would go unseen: with
    // no token kept the follower runs no session, whatever the toggles, and starts the
    // state over only for another active library.
    assert_eq!(shell.state().connection, ended);
    harness.stop().await;
}

#[tokio::test]
async fn a_server_that_stops_gives_retrying_and_when_it_returns_the_data_is_read_again() {
    let mut harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    let reads = count(&desktop.requests, "GET /API/ME");

    harness.pause().await;
    let state = recorder
        .until("retrying", SOON, |s| {
            matches!(s.connection, ShellConnection::Retrying { .. })
        })
        .await;
    // What was known stays.
    assert_eq!(state.inbox_count, Some(1));
    harness.resume().await;
    recorder.until("connected again", SOON, connected).await;
    tokio::time::timeout(SOON, async {
        while count(&desktop.requests, "GET /API/ME") == reads {
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that the data was read again; SOON bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the data was not read again");
    harness.stop().await;
}

#[tokio::test]
async fn the_last_listener_to_unwatch_closes_the_stream() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let (one, two) = (Arc::new(Recorder::default()), Arc::new(Recorder::default()));
    let first = desktop.shell.watch(one.clone());
    let second = desktop.shell.watch(two.clone());
    one.until("read", SOON, connected).await;
    // `Connected` is told before the inbox is read.
    two.until("read", SOON, |s| connected(s) && s.inbox_count.is_some())
        .await;
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);

    let inbox = two.last().unwrap().inbox_count.unwrap();
    desktop.shell.unwatch(first);
    // Sentinel: an item committed, announced on the stream once ready, and the remaining
    // listener's inbox count rising. It arrives over the one stream, so that stream is
    // open and was not let go and opened again: the log of the streams holds one open and
    // no release.
    harness.commit_item().await;
    two.until("the inbox grown", SOON, |s| {
        s.inbox_count == Some(inbox + 1)
    })
    .await;
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);
    assert_eq!(*desktop.events.lock().unwrap(), ["open"]);
    desktop.shell.unwatch(second);
    tokio::time::timeout(SOON, async {
        while desktop.open.load(Ordering::SeqCst) != 0 {
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that the stream closed; SOON bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the stream is still open");

    // Watching again opens one again.
    let three = Arc::new(Recorder::default());
    desktop.shell.watch(three.clone());
    // The state kept from before is told at once, so `connected` says nothing of the new
    // stream: wait for it to open.
    tokio::time::timeout(SOON, async {
        while desktop.open.load(Ordering::SeqCst) != 1 {
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that the stream opened again; SOON bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the stream did not open again");
    harness.stop().await;
}

#[tokio::test]
async fn the_place_last_shown_is_kept_per_library_across_cores_and_forgotten_with_it() {
    let bundled = Harness::local_only(0).await;
    let remote = Harness::start().await;
    let desktop = desktop(&bundled).await;
    assert_eq!(desktop.shell.last_shown(), None);
    desktop.shell.keep_last_shown(Place::Inbox, 5).unwrap();

    let link = remote.owner().device_code().await.unwrap().link;
    let library = desktop.core.pair(link, "Phone".into()).await.unwrap();
    assert_eq!(desktop.shell.last_shown(), None, "another library's own");
    desktop
        .shell
        .keep_last_shown(Place::Collection { id: 3 }, 9)
        .unwrap();
    drop(desktop.shell);
    let (secrets, dir) = (desktop.secrets.clone(), desktop.dir);
    drop(desktop.core);

    // A new core on the same directory.
    let core = core_in(
        &dir,
        &bundled,
        &secrets,
        Some(Counting::new(&bundled.socket)),
    )
    .await;
    let shell = core.shell();
    assert_eq!(core.state().active.as_deref(), Some(library.id.as_str()));
    assert_eq!(
        shell.last_shown(),
        Some(LastShown {
            place: Place::Collection { id: 3 },
            position: 9
        })
    );
    core.switch(BUNDLED_ID.into()).unwrap();
    assert_eq!(
        shell.last_shown(),
        Some(LastShown {
            place: Place::Inbox,
            position: 5
        })
    );

    // Forgotten with the library: pairing it again starts with nothing.
    core.forget(library.id.clone()).await.unwrap();
    let link = remote.owner().device_code().await.unwrap().link;
    core.pair(link, "Phone".into()).await.unwrap();
    assert_eq!(shell.last_shown(), None);
    bundled.stop().await;
    remote.stop().await;
}

#[tokio::test]
async fn a_role_the_shell_reads_again_is_kept_in_the_entry_and_the_file() {
    let mut harness = Harness::start().await;
    let (editor, id) = paired(&harness, "Ada", Role::Viewer).await;
    let recorder = Arc::new(Recorder::default());
    editor.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    assert_eq!(
        editor.core.state().libraries[0].role,
        Some(LibraryRole::Viewer)
    );

    let owner = harness.owner();
    let ada = owner
        .users()
        .await
        .unwrap()
        .into_iter()
        .find(|u| u.name == "Ada")
        .unwrap();
    owner
        .change_user(
            ada.id,
            hoard_api::UserChange {
                role: Some(Role::Editor),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    let libraries = Arc::new(LibrariesRecorder::default());
    editor.core.watch_libraries(libraries.clone());
    // The stream reconnects after the server returns, and the shell reads `me` again.
    harness.pause().await;
    harness.resume().await;
    recorder
        .until("the new role", SOON, |s| {
            s.role == Some(LibraryRole::Editor)
        })
        .await;
    tokio::time::timeout(SOON, async {
        while editor.core.state().libraries[0].role != Some(LibraryRole::Editor) {
            #[allow(clippy::disallowed_methods, reason = "a poll: nothing announces that the entry took the new role; SOON bounds it")]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the entry kept the old role");
    tokio::time::timeout(SOON, async {
        while libraries.last().map(|s| s.libraries[0].role) != Some(Some(LibraryRole::Editor)) {
            #[allow(clippy::disallowed_methods, reason = "a poll: nothing announces that the libraries' listener was told the new role; SOON bounds it")]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the libraries' listener was not told");

    let again = core_in(&editor.dir, &harness, &editor.secrets, None).await;
    assert_eq!(again.state().libraries[0].id, id);
    assert_eq!(again.state().libraries[0].role, Some(LibraryRole::Editor));
    harness.stop().await;
}

#[tokio::test]
async fn names_the_shell_reads_again_are_kept_in_the_entry_and_announced() {
    let harness = Harness::start().await;
    let (first, id) = paired(&harness, "Ada", Role::Viewer).await;
    let server_name = first.core.state().libraries[0].name.clone();
    drop(first.shell);
    let (dir, secrets) = (first.dir, first.secrets);
    drop(first.core);

    // The library and the user were named otherwise when the entry was last saved.
    let file = dir.path().join("device/libraries.json");
    let kept = std::fs::read_to_string(&file).unwrap();
    let stale = kept
        .replace(&server_name, "old library name")
        .replace("\"Ada\"", "\"old user name\"");
    assert_ne!(kept, stale);
    std::fs::write(&file, stale).unwrap();

    let core = core_in(&dir, &harness, &secrets, None).await;
    assert_eq!(core.state().libraries[0].name, "old library name");
    let libraries = Arc::new(LibrariesRecorder::default());
    core.watch_libraries(libraries.clone());
    let recorder = Arc::new(Recorder::default());
    core.shell().watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    tokio::time::timeout(SOON, async {
        while libraries
            .last()
            .map(|s| (s.libraries[0].name.clone(), s.libraries[0].user_name.clone()))
            != Some((server_name.clone(), "Ada".to_owned()))
        {
            #[allow(clippy::disallowed_methods, reason = "a poll: nothing announces that the libraries' listener was told the names; SOON bounds it")]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the libraries' listener was not told the names");
    assert_eq!(core.state().libraries[0].id, id);
    let again = core_in(&dir, &harness, &secrets, None).await;
    assert_eq!(again.state().libraries[0].name, server_name);
    assert_eq!(again.state().libraries[0].user_name, "Ada");
    harness.stop().await;
}

#[derive(Default)]
struct LibrariesRecorder {
    states: Mutex<Vec<hoard_core::libraries::LibrariesState>>,
}

impl LibrariesRecorder {
    fn last(&self) -> Option<hoard_core::libraries::LibrariesState> {
        self.states.lock().unwrap().last().cloned()
    }
}

impl hoard_core::libraries::LibrariesListener for LibrariesRecorder {
    fn on_change(&self, state: hoard_core::libraries::LibrariesState) -> Result<(), ListenerError> {
        self.states.lock().unwrap().push(state);
        Ok(())
    }
}

#[tokio::test]
async fn the_version_is_unread_after_a_switch_until_the_new_librarys_is_read() {
    let first = Harness::local_only(0).await;
    let second = Harness::start().await;
    let desktop = desktop(&first).await;
    let recorder = Arc::new(Recorder::default());
    let watch = desktop.shell.watch(recorder.clone());
    recorder
        .until("the bundled library", SOON, |s| {
            connected(s) && s.server_version.is_some()
        })
        .await;
    // Nothing watches while the library changes: the state starts over, unread.
    desktop.shell.unwatch(watch);
    let link = second.owner().device_code().await.unwrap().link;
    let library = desktop.core.pair(link, "Phone".into()).await.unwrap();
    tokio::time::timeout(SOON, async {
        while desktop.shell.state().library.as_deref() != Some(library.id.as_str()) {
            #[allow(clippy::disallowed_methods, reason = "a poll: nothing announces that the shell followed the library; SOON bounds it")]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the shell did not follow");
    assert_eq!(desktop.shell.state().server_version, None);
    desktop.shell.watch(recorder.clone());
    let state = recorder
        .until("the new library read", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(library.id.as_str())
        })
        .await;
    assert_eq!(
        state.server_version,
        Some(second.owner().server_info().await.unwrap().server_version)
    );
    first.stop().await;
    second.stop().await;
}

/// Waits up to [`SOON`] until `ok` holds of what nothing announces.
async fn poll(what: &str, ok: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + SOON;
    while !ok() {
        assert!(tokio::time::Instant::now() < deadline, "not {what}");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: what it waits for is not announced; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A sharing listener that keeps nothing.
struct Ignoring;

impl SharingListener for Ignoring {
    fn on_change(&self, _: SharingState) -> Result<(), ListenerError> {
        Ok(())
    }

    fn on_device_added(&self, _: String) -> Result<(), ListenerError> {
        Ok(())
    }
}

#[tokio::test]
async fn the_shell_sharing_and_a_grid_share_the_librarys_one_stream() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    let sharing = desktop.core.sharing().unwrap();
    sharing.watch(Arc::new(Ignoring));
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    // Each has read what a connection sets off, so each is subscribed: the shell its
    // state, sharing the switch, the grid its first page.
    recorder.until("read", SOON, connected).await;
    poll("the switch read", || {
        count(&desktop.requests, "GET /API/SHARING") > 0
    })
    .await;
    poll("the grid ready", || {
        matches!(
            grid.state().status,
            GridStatus::Ready | GridStatus::Empty { .. }
        )
    })
    .await;
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);
    assert_eq!(*desktop.events.lock().unwrap(), ["open"]);
    harness.stop().await;
}

#[tokio::test]
async fn a_device_revoked_while_its_stream_is_open_ends_the_shell() {
    let harness = Harness::start().await;
    let (desktop, _) = paired(&harness, "Ada", Role::Viewer).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;

    let owner = harness.owner();
    let ada = owner
        .users()
        .await
        .unwrap()
        .into_iter()
        .find(|user| user.name == "Ada")
        .unwrap();
    for device in owner.devices_of(ada.id).await.unwrap() {
        owner.revoke_device(ada.id, device.id).await.unwrap();
    }
    let state = recorder
        .until("the end", SOON, |s| {
            matches!(s.connection, ShellConnection::Ended { .. })
        })
        .await;
    assert_eq!(
        state.connection,
        ShellConnection::Ended {
            reason: ConnectionEnd::DeviceRevoked
        }
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_read_of_the_collections_begun_before_a_make_does_not_overwrite_it() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let gate = desktop.gate.clone().unwrap();
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    assert_eq!(desktop.shell.state().collections, Some(vec![]));

    // A notice sets off a read of the collections; its answer, from before the one made
    // below, is held.
    let read = gate.hold(HttpMethod::Get, "/api/collections", At::Answer);
    harness.state.events.collections_changed(None);
    read.reached(1).await;

    // The collection is made; before the answer comes, another client makes a second,
    // so that the read again after the make has an answer of its own.
    let posted = gate.hold(HttpMethod::Post, "/api/collections", At::Answer);
    let shell = desktop.shell.clone();
    let making = tokio::spawn(async move { shell.make_collection("Hands".into(), None).await });
    posted.reached(1).await;
    let apple = make(&harness.owner(), "Apple", None).await;
    posted.open();
    let hands = making.await.unwrap().unwrap();
    assert_eq!(desktop.shell.state().collections, Some(vec![hands.clone()]));
    // The read again after the make reaches the gate after the call returned, and is held
    // there: it is answered after.
    read.reached(2).await;

    // The gate lets the earliest go: the read from before the make, which is dropped.
    read.release();
    // Sentinel: the session's next read, for the notices the makes published. The session
    // reads one round at a time, so it has handled the held answer when this one comes.
    read.reached(3).await;
    assert_eq!(desktop.shell.state().collections, Some(vec![hands.clone()]));

    // The read again after the make goes next, with both collections: the session's read
    // is still held, so the state that holds both is that read's.
    read.release();
    let both = vec![
        hands,
        ShellCollection {
            id: apple,
            name: "Apple".into(),
            kind: ShellCollectionKind::Regular,
        },
    ];
    recorder
        .until("both collections", SOON, |s| {
            s.collections.as_ref() == Some(&both)
        })
        .await;
    read.open();
    harness.stop().await;
}

#[tokio::test]
async fn a_switch_away_and_back_while_a_collection_is_made_keeps_the_other_librarys_out() {
    let first = Harness::local_only(0).await;
    let second = Harness::start().await;
    let bee = make(&second.owner(), "Bee", None).await;
    let desktop = desktop(&first).await;
    let gate = desktop.gate.clone().unwrap();
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder
        .until("the bundled library", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(BUNDLED_ID)
        })
        .await;

    // The collection is made in the bundled library; its answer is held.
    let posted = gate.hold(HttpMethod::Post, "/api/collections", At::Answer);
    let shell = desktop.shell.clone();
    let making = tokio::spawn(async move { shell.make_collection("Hands".into(), None).await });
    posted.reached(1).await;

    // Away to the other library, which has its own collection, and back.
    let link = second.owner().device_code().await.unwrap().link;
    let library = desktop.core.pair(link, "Phone".into()).await.unwrap();
    recorder
        .until("the other library's collection", SOON, |s| {
            connected(s)
                && s.library.as_deref() == Some(library.id.as_str())
                && s.collections
                    .as_ref()
                    .is_some_and(|list| list.iter().any(|c| c.id == bee))
        })
        .await;
    desktop.core.switch(BUNDLED_ID.into()).unwrap();
    recorder
        .until("the bundled library again", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(BUNDLED_ID)
        })
        .await;

    // The bundled library's state was read again after the switch back, with the
    // collection the server had made; the answer adds it once, and nothing of the other
    // library's. The read again after the make is from the bundled library too.
    posted.open();
    let hands = making.await.unwrap().unwrap();
    let state = desktop.shell.state();
    assert_eq!(state.library.as_deref(), Some(BUNDLED_ID));
    assert_eq!(state.collections, Some(vec![hands]), "{state:?}");
    first.stop().await;
    second.stop().await;
}

#[tokio::test]
async fn after_the_bundled_stream_ended_a_shell_watched_again_makes_a_fresh_attempt() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let opens = desktop.gate.clone().unwrap().hold_opens();
    desktop.refuse.store(1, Ordering::SeqCst);
    let recorder = Arc::new(Recorder::default());
    let id = desktop.shell.watch(recorder.clone());
    // The shell's stream is opening, held; sharing subscribes to it too.
    opens.reached(1).await;
    desktop.core.sharing().unwrap().watch(Arc::new(Ignoring));
    // It is refused: both see it end.
    opens.release();
    recorder
        .until("the end", SOON, |s| {
            matches!(s.connection, ShellConnection::Ended { .. })
        })
        .await;

    // Watched again, the shell is not handed the stream that ended: a new one opens.
    desktop.shell.unwatch(id);
    desktop.shell.watch(recorder.clone());
    opens.reached(2).await;
    opens.open();
    recorder.until("read", SOON, connected).await;
    assert_eq!(*desktop.events.lock().unwrap(), ["refused", "open"]);
    harness.stop().await;
}

/// A sharing listener that keeps the last state; it fails at its first call when made
/// with `failing`, as a Kotlin listener that throws.
#[derive(Default)]
struct SharingStates {
    last: Mutex<Option<SharingState>>,
    calls: std::sync::atomic::AtomicUsize,
    failing: bool,
}

impl SharingListener for SharingStates {
    fn on_change(&self, state: SharingState) -> Result<(), ListenerError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.last.lock().unwrap() = Some(state);
        if self.failing {
            return Err(ListenerError::Failed {
                detail: "thrown".into(),
            });
        }
        Ok(())
    }

    fn on_device_added(&self, _: String) -> Result<(), ListenerError> {
        Ok(())
    }
}

#[tokio::test]
async fn sharing_leaving_while_the_shell_watches_leaves_the_stream_open() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    let sharing = desktop.core.sharing().unwrap();

    // By `unwatch`, then by a listener dropped for an error.
    for (round, failing) in [false, true].into_iter().enumerate() {
        let reads = count(&desktop.requests, "GET /API/SHARING");
        let listener = Arc::new(SharingStates {
            failing,
            ..SharingStates::default()
        });
        // Its task subscribes as it is watched.
        let id = sharing.watch(listener.clone());
        if failing {
            // Dropped at its first call, which stops the watching.
            poll("the listener told", || {
                listener.calls.load(Ordering::SeqCst) > 0
            })
            .await;
        } else {
            // Its task has read the switch over the shared stream's connection.
            poll("sharing's read of the switch", || {
                count(&desktop.requests, "GET /API/SHARING") > reads
            })
            .await;
            sharing.unwatch(id);
        }
        // Sentinel: an item committed, announced over the stream, and the shell's count
        // rising. The stream is open, and was not let go and opened again.
        harness.commit_item().await;
        recorder
            .until("the item counted", SOON, |s| {
                s.inbox_count == Some(round as u64 + 1)
            })
            .await;
        assert_eq!(desktop.open.load(Ordering::SeqCst), 1);
        assert_eq!(*desktop.events.lock().unwrap(), ["open"]);
    }
    harness.stop().await;
}

#[tokio::test]
async fn the_shell_switching_away_leaves_sharings_stream_open() {
    let first = Harness::local_only(0).await;
    let second = Harness::start().await;
    let desktop = desktop(&first).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    let states = Arc::new(SharingStates::default());
    desktop.core.sharing().unwrap().watch(states.clone());
    recorder.until("read", SOON, connected).await;
    poll("sharing's first state", || {
        states.last.lock().unwrap().is_some()
    })
    .await;

    let link = second.owner().device_code().await.unwrap().link;
    let library = desktop.core.pair(link, "Phone".into()).await.unwrap();
    recorder
        .until("the paired library", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(library.id.as_str())
        })
        .await;

    // Sentinel: the bundled library's switch turned on elsewhere reaches sharing over its
    // stream, which was neither let go nor opened again.
    assert!(first.owner().change_sharing(true).await.unwrap().on);
    poll("sharing on", || {
        states.last.lock().unwrap().as_ref().is_some_and(|s| s.on)
    })
    .await;
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);
    assert_eq!(*desktop.events.lock().unwrap(), ["open"]);
    first.stop().await;
    second.stop().await;
}

// An item's state (docs/design/core.md, "An item's state").

/// A command's future, polled once: the command is taken.
async fn taken<F: Future>(command: F) -> std::pin::Pin<Box<F>> {
    let mut command = Box::pin(command);
    std::future::poll_fn(|cx| {
        assert!(command.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    command
}

/// Waits until `ok` holds of what the server answers for the item `id`.
async fn until_item(
    client: &ApiClient,
    id: ItemId,
    what: &str,
    ok: impl Fn(&Result<hoard_api::Item, ClientError>) -> bool,
) {
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let item = client.item(id).await;
        if ok(&item) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the server's item is not {what}: {item:?}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the server's state; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn deleted(item: &Result<hoard_api::Item, ClientError>) -> bool {
    matches!(item, Err(ClientError::Refused { status: 404, .. }))
}

async fn trash(client: &ApiClient, id: ItemId) {
    client
        .change_item(
            id,
            ItemStateChange {
                trashed: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn each_command_changes_the_items_state_and_answers_well_when_it_is_so_already() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (id, other) = (harness.add_item().await, harness.add_item().await);
    let shell = desktop(&harness).await.shell;
    let state = async || {
        let item = owner.item(id).await.unwrap();
        (item.inbox, item.trashed_at.is_some())
    };
    assert_eq!(state().await, (true, false));
    // Each twice: the second finds the item in the state asked for.
    for _ in 0..2 {
        assert_eq!(shell.mark_triaged(id.to_string()).await, Ok(()));
        assert_eq!(state().await, (false, false));
    }
    for _ in 0..2 {
        assert_eq!(shell.return_to_inbox(id.to_string()).await, Ok(()));
        assert_eq!(state().await, (true, false));
    }
    for _ in 0..2 {
        assert_eq!(shell.move_to_trash(id.to_string()).await, Ok(()));
        assert_eq!(state().await, (true, true));
    }
    for _ in 0..2 {
        assert_eq!(shell.restore(id.to_string()).await, Ok(()));
        assert_eq!(state().await, (true, false));
    }
    shell.move_to_trash(id.to_string()).await.unwrap();
    assert_eq!(shell.delete_for_good(id.to_string()).await, Ok(()));
    assert!(deleted(&owner.item(id).await));

    shell.move_to_trash(other.to_string()).await.unwrap();
    assert_eq!(shell.empty_trash().await, Ok(()));
    until_item(&owner, other, "deleted", deleted).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_command_that_is_not_done_says_why() {
    let mut harness = Harness::start().await;
    let id = harness.add_item().await;
    let (viewer, library) = paired(&harness, "Ada", Role::Viewer).await;
    let (editor, _) = paired(&harness, "Bob", Role::Editor).await;
    let admin = desktop(&harness).await.shell;

    assert_eq!(
        viewer.shell.move_to_trash(id.to_string()).await,
        Err(StateError::NotAllowed)
    );
    assert_eq!(
        editor.shell.move_to_trash(id.to_string()).await,
        Ok(()),
        "an editor triages"
    );
    assert_eq!(
        editor.shell.delete_for_good(id.to_string()).await,
        Err(StateError::NotAllowed)
    );
    assert_eq!(
        editor.shell.empty_trash().await,
        Err(StateError::NotAllowed)
    );
    editor.shell.restore(id.to_string()).await.unwrap();

    assert_eq!(
        admin.delete_for_good(id.to_string()).await,
        Err(StateError::NotInTrash)
    );
    assert_eq!(
        admin.move_to_trash("not an id".into()).await,
        Err(StateError::Gone)
    );
    let nobody = ItemId::new_v7(1, [7; 10]).to_string();
    assert_eq!(
        admin.move_to_trash(nobody.clone()).await,
        Err(StateError::Gone)
    );
    assert_eq!(admin.delete_for_good(nobody).await, Err(StateError::Gone));

    viewer.core.forget(library).await.unwrap();
    assert_eq!(
        viewer.shell.move_to_trash(id.to_string()).await,
        Err(StateError::NoLibrary)
    );
    assert_eq!(viewer.shell.empty_trash().await, Err(StateError::NoLibrary));

    harness.pause().await;
    for answer in [
        admin.move_to_trash(id.to_string()).await,
        admin.empty_trash().await,
    ] {
        assert!(
            matches!(answer, Err(StateError::NoAnswer { .. })),
            "{answer:?}"
        );
    }
}

#[tokio::test]
async fn commands_to_one_item_go_in_order_and_nothing_else_waits_for_them() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (first, second) = (harness.add_item().await, harness.add_item().await);
    let desktop = desktop(&harness).await;
    let shell = &desktop.shell;
    let path = format!("/api/items/{first}");
    let gate = desktop
        .gate
        .as_ref()
        .unwrap()
        .hold(HttpMethod::Patch, &path, At::Send);

    let trashing = taken(shell.move_to_trash(first.to_string())).await;
    let restoring = taken(shell.restore(first.to_string())).await;
    gate.reached(1).await;

    // Another item's command, an edit of the same item, and the emptying are answered.
    assert_eq!(shell.mark_triaged(second.to_string()).await, Ok(()));
    let viewer = desktop.core.viewer(first.to_string()).unwrap();
    let title = hoard_core::viewer::DetailsValue::Text {
        value: "Otter".into(),
    };
    viewer
        .set_field(first.to_string(), "title".into(), title)
        .await
        .unwrap();
    assert_eq!(shell.empty_trash().await, Ok(()));
    let sent = format!("PATCH {path}").to_uppercase();
    assert_eq!(
        count(&desktop.requests, &sent),
        1,
        "the second waits for the first"
    );

    gate.release();
    assert_eq!(trashing.await, Ok(()));
    // The second is sent now, and held: the first was the move to the Trash.
    gate.reached(2).await;
    assert!(owner.item(first).await.unwrap().trashed_at.is_some());
    gate.release();
    assert_eq!(restoring.await, Ok(()));
    assert_eq!(owner.item(first).await.unwrap().trashed_at, None);
    harness.stop().await;
}

#[tokio::test]
async fn a_command_dropped_after_its_first_poll_still_reaches_the_library() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (id, other) = (harness.add_item().await, harness.add_item().await);
    trash(&owner, other).await;
    let desktop = desktop(&harness).await;
    let gates = desktop.gate.as_ref().unwrap();
    let patch = gates.hold(HttpMethod::Patch, &format!("/api/items/{id}"), At::Send);
    drop(taken(desktop.shell.move_to_trash(id.to_string())).await);
    // One that waits for its turn, too.
    drop(taken(desktop.shell.mark_triaged(id.to_string())).await);
    patch.reached(1).await;
    patch.open();
    until_item(&owner, id, "in the Trash and triaged", |item| {
        item.as_ref()
            .is_ok_and(|item| item.trashed_at.is_some() && !item.inbox)
    })
    .await;

    let post = gates.hold(HttpMethod::Post, "/api/trash/empty", At::Send);
    drop(taken(desktop.shell.empty_trash()).await);
    post.reached(1).await;
    post.open();
    until_item(&owner, other, "deleted", deleted).await;
    harness.stop().await;
}

#[tokio::test]
async fn an_emptying_shows_running_then_no_whichever_device_asked() {
    let harness = Harness::start().await;
    let (ada, _) = paired(&harness, "Ada", Role::Admin).await;
    let desktop = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    let state = recorder.until("read", SOON, connected).await;
    assert_eq!(state.emptying, TrashEmptying::No);

    for asks in [&desktop.shell, &ada.shell] {
        let id = harness.add_item().await;
        trash(&harness.owner(), id).await;
        // The job cannot delete while a blob is pinned, so it runs until this is dropped.
        let pin = harness.state.blobs.pin().await;
        assert_eq!(asks.empty_trash().await, Ok(()));
        if Arc::ptr_eq(asks, &desktop.shell) {
            // At once: with the answer.
            assert!(matches!(
                desktop.shell.state().emptying,
                TrashEmptying::Running { .. }
            ));
        }
        recorder
            .until("a running emptying", SOON, |s| {
                matches!(s.emptying, TrashEmptying::Running { .. })
            })
            .await;
        drop(pin);
        recorder
            .until("no emptying", SOON, |s| s.emptying == TrashEmptying::No)
            .await;
        assert!(deleted(&harness.owner().item(id).await));
    }
    harness.stop().await;
}

#[tokio::test]
async fn an_emptying_answered_after_a_switch_away_and_back_does_not_show_running() {
    let first = Harness::local_only(0).await;
    let second = Harness::start().await;
    let desktop = desktop(&first).await;
    let recorder = Arc::new(Recorder::default());
    desktop.shell.watch(recorder.clone());
    recorder.until("read", SOON, connected).await;
    let mut notices = first.notices();
    let gate = desktop.gate.as_ref().unwrap();
    let emptied = gate.hold(HttpMethod::Post, "/api/trash/empty", At::Answer);
    let emptying = taken(desktop.shell.empty_trash()).await;
    emptied.reached(1).await;
    // The job ends before the switch, so no event of it comes after the way back.
    tokio::time::timeout(SOON, async {
        loop {
            let next = notices.next().await.expect("the server is running");
            if let hoard_server::events::Next::Event(published) = next
                && let hoard_api::ServerEvent::Job { kind, happened, .. } = published.event
                && kind == "purge"
                && happened == hoard_api::JobHappened::Succeeded
            {
                return;
            }
        }
    })
    .await
    .expect("the job did not end");

    let link = second.owner().device_code().await.unwrap().link;
    let library = desktop.core.pair(link, "Phone".into()).await.unwrap();
    recorder
        .until("the other library", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(library.id.as_str())
        })
        .await;
    desktop.core.switch(BUNDLED_ID.into()).unwrap();
    recorder
        .until("the bundled library again", SOON, |s| {
            connected(s) && s.library.as_deref() == Some(BUNDLED_ID)
        })
        .await;

    emptied.open();
    assert_eq!(emptying.await, Ok(()));
    // What the answer does to the state is done before the command is answered.
    assert_eq!(desktop.shell.state().emptying, TrashEmptying::No);
    first.stop().await;
    second.stop().await;
}
