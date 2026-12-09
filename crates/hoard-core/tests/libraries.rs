//! The paired-libraries view-model, `HoardCore`, against a real `hoard-server` and a
//! scripted one.

use std::sync::{Arc, Mutex};

use hoard_api::{API_VERSION, ServerInfo};
use hoard_core::api::{ApiClient, ClientError};
use hoard_core::http::testing::{MemoryHttpClient, Route, ScriptedServer};
use hoard_core::http::{HttpClient, ReqwestHttpClient};
use hoard_core::libraries::{
    BUNDLED_ID, CodeKind, HoardCore, LibrariesListener, LibrariesState, LibraryError, LibraryRole,
    PairingError,
};
use hoard_core::listener::ListenerError;
use hoard_core::pairing;
use hoard_core::secrets::{MemorySecretStore, SecretStore};

mod support;
use support::Harness;
use support::scratch::Scratch;

#[derive(Default)]
struct Recorder {
    states: Mutex<Vec<LibrariesState>>,
}

impl Recorder {
    fn seen(&self) -> Vec<LibrariesState> {
        self.states.lock().unwrap().clone()
    }
}

impl LibrariesListener for Recorder {
    fn on_change(&self, state: LibrariesState) -> Result<(), ListenerError> {
        self.states.lock().unwrap().push(state);
        Ok(())
    }
}

/// Fails every call, as a Kotlin listener that throws does.
#[derive(Default)]
struct Throwing {
    calls: Mutex<usize>,
}

impl LibrariesListener for Throwing {
    fn on_change(&self, _: LibrariesState) -> Result<(), ListenerError> {
        *self.calls.lock().unwrap() += 1;
        Err(ListenerError::Failed {
            detail: "IllegalStateException".into(),
        })
    }
}

fn core_in(
    dir: &Scratch,
    http: Arc<dyn HttpClient>,
    secrets: &Arc<MemorySecretStore>,
) -> Arc<HoardCore> {
    HoardCore::new(
        http,
        secrets.clone(),
        dir.path().join("device").to_string_lossy().into_owned(),
        None,
    )
    .expect("a core starts")
}

async fn device_link(harness: &Harness) -> String {
    harness.owner().device_code().await.unwrap().link
}

#[tokio::test]
async fn look_uses_nothing_up_and_pair_adds_the_library_and_survives_a_restart() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let recorder = Arc::new(Recorder::default());
    core.watch_libraries(recorder.clone());
    assert_eq!(core.state().libraries, []);

    let link = device_link(&harness).await;
    let me = harness.owner().me().await.unwrap();
    let info = harness.owner().server_info().await.unwrap();

    let look = core.look(link.clone()).await.unwrap();
    assert_eq!(look.library_name, info.library_name);
    assert_eq!(look.address, harness.base());
    assert_eq!(look.user_name, me.user.name);
    assert_eq!(look.role, LibraryRole::Admin);
    assert_eq!(look.kind, CodeKind::Device);
    assert!(recorder.seen().is_empty());
    // Still usable.
    core.look(link.clone()).await.unwrap();

    let entry = core.pair(link, "Laptop".into()).await.unwrap();
    assert_eq!(entry.id, harness.base());
    assert_eq!(entry.address, harness.base());
    assert_eq!(entry.name, info.library_name);
    assert_eq!(entry.user_name, me.user.name);
    assert_eq!(entry.device_name, "Laptop");
    assert!(!entry.bundled);
    let state = core.state();
    assert_eq!(state.libraries, std::slice::from_ref(&entry));
    assert_eq!(state.active.as_deref(), Some(entry.id.as_str()));
    assert_eq!(recorder.seen(), std::slice::from_ref(&state));
    assert!(
        secrets
            .get(pairing::token_key(&harness.base()))
            .unwrap()
            .is_some()
    );
    assert!(core.active_client().is_some());

    // A second core on the same directory and secret store.
    let again = core_in(&dir, harness.tcp(), &secrets);
    assert_eq!(again.state(), state);
    assert_eq!(
        again
            .active_client()
            .unwrap()
            .me()
            .await
            .unwrap()
            .device
            .name,
        "Laptop"
    );
    harness.stop().await;
}

#[tokio::test]
async fn rename_switch_and_forget() {
    let first = Harness::start().await;
    let second = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, first.tcp(), &secrets);
    let recorder = Arc::new(Recorder::default());
    core.watch_libraries(recorder.clone());

    let one = core
        .pair(device_link(&first).await, "Phone".into())
        .await
        .unwrap();
    let two = core
        .pair(device_link(&second).await, "Tablet".into())
        .await
        .unwrap();
    assert_eq!(core.state().active.as_deref(), Some(two.id.as_str()));

    core.switch(one.id.clone()).unwrap();
    assert_eq!(core.state().active.as_deref(), Some(one.id.as_str()));
    assert_eq!(core.switch("nowhere".into()), Err(LibraryError::NotFound));

    let renamed = core
        .rename_this_device(one.id.clone(), "Big Phone".into())
        .await
        .unwrap();
    assert_eq!(renamed.device_name, "Big Phone");
    assert_eq!(core.state().libraries[0].device_name, "Big Phone");
    let on_server = ApiClient::paired(first.tcp(), one.id.clone(), &*secrets)
        .unwrap()
        .me()
        .await
        .unwrap();
    assert_eq!(on_server.device.name, "Big Phone");
    // Kept across a restart.
    assert_eq!(
        core_in(&dir, first.tcp(), &secrets).state().libraries[0].device_name,
        "Big Phone"
    );

    // Forget a reachable library: its device is revoked.
    let client = ApiClient::paired(first.tcp(), one.id.clone(), &*secrets).unwrap();
    assert!(core.forget(one.id.clone()).await.unwrap());
    match client.me().await {
        Err(ClientError::Refused { status: 401, .. }) => {}
        other => panic!("expected 401, got {other:?}"),
    }
    assert_eq!(secrets.get(pairing::token_key(&one.id)).unwrap(), None);
    let state = core.state();
    assert_eq!(state.libraries, std::slice::from_ref(&two));
    assert_eq!(state.active.as_deref(), Some(two.id.as_str()));

    // Forget an unreachable one.
    second.stop().await;
    assert!(!core.forget(two.id.clone()).await.unwrap());
    assert_eq!(secrets.get(pairing::token_key(&two.id)).unwrap(), None);
    assert_eq!(
        core.state(),
        LibrariesState {
            libraries: vec![],
            active: None
        }
    );
    assert_eq!(core.forget(two.id).await, Err(LibraryError::NotFound));
    assert_eq!(core.active_client().map(|_| ()), None);
    // Each change told the listener once: two pairs, a switch, a rename, two forgets.
    assert_eq!(recorder.seen().len(), 6);
    first.stop().await;
}

#[tokio::test]
async fn pairing_errors_are_told_apart() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);

    let link = device_link(&harness).await;
    core.pair(link.clone(), "A".into()).await.unwrap();
    assert_eq!(core.look(link.clone()).await, Err(PairingError::Used));
    assert_eq!(
        core.pair(link.clone(), "B".into()).await,
        Err(PairingError::Used)
    );

    // A withdrawn code.
    let owner = harness.owner();
    let made = owner.device_code().await.unwrap();
    owner.withdraw_code(made.id).await.unwrap();
    assert_eq!(core.look(made.link).await, Err(PairingError::NotAHoardCode));

    // An unknown one, and text that is no link.
    let unknown = format!(
        "hoard://pair?at={}&code={}",
        harness.base().replace(':', "%3A").replace('/', "%2F"),
        "0".repeat(32)
    );
    assert_eq!(core.look(unknown).await, Err(PairingError::NotAHoardCode));
    assert_eq!(
        core.look("hello".into()).await,
        Err(PairingError::NotAHoardCode)
    );
    assert_eq!(
        core.pair("hello".into(), "A".into()).await,
        Err(PairingError::NotAHoardCode)
    );

    // A dead address.
    let dead = format!(
        "hoard://pair?at=http%3A%2F%2F127.0.0.1%3A1&code={}",
        "0".repeat(32)
    );
    assert!(matches!(
        core.look(dead.clone()).await,
        Err(PairingError::NoAnswer { .. })
    ));
    assert!(matches!(
        core.pair(dead, "A".into()).await,
        Err(PairingError::NoAnswer { .. })
    ));
    harness.stop().await;
}

fn json_route(path: &str, status: u16, body: &str) -> Route {
    let length = body.len().to_string();
    Route::new(path)
        .head(
            status,
            &[
                ("content-type", "application/json"),
                ("content-length", &length),
            ],
        )
        .chunk(body)
        .finish()
}

fn info(api_version: u32) -> String {
    serde_json::to_string(&ServerInfo {
        api_version,
        server_version: "9".into(),
        library_name: "lounge".into(),
    })
    .unwrap()
}

fn link_to(server: &ScriptedServer) -> String {
    format!(
        "hoard://pair?at=http%3A%2F%2F127.0.0.1%3A{}&code={}",
        server.port(),
        "ab".repeat(16)
    )
}

#[tokio::test]
async fn a_scripted_server_gives_expired_and_the_version_mismatches() {
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, Arc::new(MemoryHttpClient::new()), &secrets);

    let expired = ScriptedServer::start(vec![
        json_route("/api/server-info", 200, &info(API_VERSION)),
        json_route(
            "/api/codes/read",
            410,
            r#"{"code":"code_expired","message":"late"}"#,
        ),
        json_route(
            "/api/codes/use",
            410,
            r#"{"code":"code_expired","message":"late"}"#,
        ),
    ])
    .await
    .unwrap();
    assert_eq!(
        core.look(link_to(&expired)).await,
        Err(PairingError::Expired)
    );
    assert_eq!(
        core.pair(link_to(&expired), "A".into()).await,
        Err(PairingError::Expired)
    );

    let newer = ScriptedServer::start(vec![json_route(
        "/api/server-info",
        200,
        &info(API_VERSION + 1),
    )])
    .await
    .unwrap();
    assert_eq!(
        core.look(link_to(&newer)).await,
        Err(PairingError::UpdateApp)
    );
    assert_eq!(
        core.pair(link_to(&newer), "A".into()).await,
        Err(PairingError::UpdateApp)
    );

    let older = ScriptedServer::start(vec![json_route(
        "/api/server-info",
        200,
        &info(API_VERSION - 1),
    )])
    .await
    .unwrap();
    assert_eq!(
        core.look(link_to(&older)).await,
        Err(PairingError::UpdateServer)
    );
    assert_eq!(core.state().libraries, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bundled_library_is_first_has_no_token_and_cannot_be_forgotten() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let socket = harness.socket.clone();
    let store_dir = dir.path().join("device").to_string_lossy().into_owned();
    let (tcp, store_secrets) = (harness.tcp(), secrets.clone());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            store_secrets,
            store_dir,
            Some(Arc::new(ReqwestHttpClient::unix_socket(&socket))),
        )
    })
    .await
    .unwrap()
    .expect("a core with the bundled library starts");

    let info = harness.owner().server_info().await.unwrap();
    let me = harness.owner().me().await.unwrap();
    let state = core.state();
    assert_eq!(state.libraries.len(), 1);
    let bundled = &state.libraries[0];
    assert_eq!(bundled.id, BUNDLED_ID);
    assert!(bundled.bundled);
    assert_eq!(bundled.name, info.library_name);
    assert_eq!(bundled.user_name, me.user.name);
    assert_eq!(bundled.device_name, me.device.name);
    assert_eq!(state.active.as_deref(), Some(BUNDLED_ID));
    assert!(
        secrets
            .get(pairing::token_key("http://localhost"))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        core.active_client().unwrap().me().await.unwrap().device.id,
        me.device.id
    );

    assert_eq!(
        core.forget(BUNDLED_ID.into()).await,
        Err(LibraryError::CannotForget)
    );
    let renamed = core
        .rename_this_device(BUNDLED_ID.into(), "Desk".into())
        .await
        .unwrap();
    assert_eq!(renamed.device_name, "Desk");
    assert_eq!(harness.owner().me().await.unwrap().device.name, "Desk");

    // A paired library is listed after it; the bundled one stays first and is not kept.
    let paired = core
        .pair(device_link(&harness).await, "Laptop".into())
        .await
        .unwrap();
    let state = core.state();
    assert_eq!(state.libraries[0].id, BUNDLED_ID);
    assert_eq!(state.libraries[1], paired);
    let kept = std::fs::read_to_string(dir.path().join("device/libraries.json")).unwrap();
    assert!(!kept.contains(BUNDLED_ID), "{kept}");
    harness.stop().await;
}

#[tokio::test]
async fn a_listener_that_fails_is_not_called_again_and_the_others_are() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let throwing = Arc::new(Throwing::default());
    let recorder = Arc::new(Recorder::default());
    core.watch_libraries(throwing.clone());
    let watched = core.watch_libraries(recorder.clone());

    let entry = core
        .pair(device_link(&harness).await, "A".into())
        .await
        .unwrap();
    core.rename_this_device(entry.id, "B".into()).await.unwrap();
    assert_eq!(*throwing.calls.lock().unwrap(), 1);
    assert_eq!(recorder.seen().len(), 2);

    core.unwatch_libraries(watched);
    core.rename_this_device(core.state().libraries[0].id.clone(), "C".into())
        .await
        .unwrap();
    assert_eq!(recorder.seen().len(), 2);
    harness.stop().await;
}
