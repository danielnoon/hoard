//! The paired-libraries view-model, `HoardCore`, against a real `hoard-server` and a
//! scripted one.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{API_VERSION, Proof, ServerInfo};
use hoard_core::addresses::AddressGate;
use hoard_core::api::{ApiClient, ClientError};
use hoard_core::http::testing::{HANG, MemoryHttpClient, Route, ScriptedServer};
use hoard_core::http::{
    HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead, OpenResponse,
    ReqwestHttpClient, StreamTimeouts,
};
use hoard_core::libraries::{
    BUNDLED_ID, CodeKind, HoardCore, LibrariesListener, LibrariesState, LibraryError, LibraryRole,
    PairingError,
};
use hoard_core::listener::ListenerError;
use hoard_core::pairing;
use hoard_core::secrets::{MemorySecretStore, SecretStore};
use hoard_core::shell::Place;

mod support;
use support::Harness;
use support::scratch::Scratch;

#[derive(Default)]
struct Recorder {
    states: Mutex<Vec<LibrariesState>>,
    threads: Mutex<Vec<Option<String>>>,
    busy: AtomicUsize,
    overlapped: AtomicBool,
    /// While closed, a call waits inside the listener, so that a second call would find
    /// the first still running.
    hold: Hold,
}

/// A door the listener waits at, closed by [`Hold::closed`] and opened once.
struct Hold {
    closed: Mutex<bool>,
    opened: std::sync::Condvar,
}

impl Default for Hold {
    fn default() -> Self {
        Hold {
            closed: Mutex::new(false),
            opened: std::sync::Condvar::new(),
        }
    }
}

impl Hold {
    fn closed() -> Hold {
        Hold {
            closed: Mutex::new(true),
            ..Hold::default()
        }
    }

    fn open(&self) {
        *self.closed.lock().unwrap() = false;
        self.opened.notify_all();
    }

    /// Waits at the door; a bound that turns a hang into a failure.
    fn pass(&self) {
        let closed = self.closed.lock().unwrap();
        let (guard, result) = self
            .opened
            .wait_timeout_while(closed, HANG, |closed| *closed)
            .unwrap();
        assert!(!result.timed_out(), "the listener was never let go");
        drop(guard);
    }
}

impl Recorder {
    fn seen(&self) -> Vec<LibrariesState> {
        self.states.lock().unwrap().clone()
    }

    /// Waits until the last state the listener was told is `core`'s.
    async fn settled(&self, core: &HoardCore) {
        let deadline = tokio::time::Instant::now() + HANG;
        while tokio::time::Instant::now() < deadline {
            if self.seen().last() == Some(&core.state()) {
                return;
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that the listener was told the core's state; HANG bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the listener was not told the core's state");
    }
}

impl LibrariesListener for Recorder {
    fn on_change(&self, state: LibrariesState) -> Result<(), ListenerError> {
        if self.busy.fetch_add(1, Ordering::SeqCst) > 0 {
            self.overlapped.store(true, Ordering::SeqCst);
        }
        self.threads
            .lock()
            .unwrap()
            .push(std::thread::current().name().map(str::to_owned));
        self.hold.pass();
        self.states.lock().unwrap().push(state);
        self.busy.fetch_sub(1, Ordering::SeqCst);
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
    assert_eq!(look.library_id, info.library_id);
    assert_eq!(look.address, harness.base());
    assert_eq!(look.replaces, None);
    assert_eq!(look.user_name, me.user.name);
    assert_eq!(look.role, LibraryRole::Admin);
    assert_eq!(look.kind, CodeKind::Device);
    // Looking changes nothing: the listener is told only the state it began with.
    assert!(recorder.seen().iter().all(|s| s.libraries.is_empty()));
    // Still usable.
    core.look(link.clone()).await.unwrap();

    let entry = core.pair(link, "Laptop".into()).await.unwrap();
    assert_eq!(entry.id, info.library_id);
    assert_eq!(entry.address, harness.base());
    assert_eq!(entry.addresses, [harness.base()]);
    assert_eq!(entry.name, info.library_name);
    assert_eq!(entry.user_name, me.user.name);
    assert_eq!(entry.device_name, "Laptop");
    assert!(!entry.bundled);
    assert_eq!(entry.role, Some(LibraryRole::Admin));
    let state = core.state();
    assert_eq!(state.libraries, std::slice::from_ref(&entry));
    assert_eq!(state.active.as_deref(), Some(entry.id.as_str()));
    recorder.settled(&core).await;
    assert_eq!(recorder.seen().last(), Some(&state));
    assert!(
        secrets
            .get(pairing::token_key(&entry.id))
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
    let on_server = ApiClient::paired(first.tcp(), one.address.clone(), &one.id, &*secrets)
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
    let client = ApiClient::paired(first.tcp(), one.address.clone(), &one.id, &*secrets).unwrap();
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
    recorder.settled(&core).await;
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
        "hoard://pair?to={}&code={}",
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
        "hoard://pair?to=http%3A%2F%2F127.0.0.1%3A1&code={}",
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
        library_id: "ab".repeat(16),
    })
    .unwrap()
}

fn link_to(server: &ScriptedServer) -> String {
    format!(
        "hoard://pair?to=http%3A%2F%2F127.0.0.1%3A{}&code={}",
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
            None,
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
    assert_eq!(bundled.role, Some(LibraryRole::Admin));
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
async fn a_library_paired_with_an_invite_has_its_role_at_once() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let link = harness
        .owner()
        .invite(hoard_api::InviteRequest {
            name: "Ada".into(),
            role: hoard_api::Role::Viewer,
        })
        .await
        .unwrap()
        .link;
    let entry = core.pair(link, "Phone".into()).await.unwrap();
    assert_eq!(entry.role, Some(LibraryRole::Viewer));
    let kept = std::fs::read_to_string(dir.path().join("device/libraries.json")).unwrap();
    assert!(kept.contains("\"viewer\""), "{kept}");
    assert_eq!(
        core_in(&dir, harness.tcp(), &secrets).state().libraries,
        [entry]
    );
    harness.stop().await;
}

#[test]
fn a_file_written_before_roles_were_kept_loads_with_none_and_stays_in_place() {
    let dir = Scratch::new();
    let device = dir.path().join("device");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(
        device.join("libraries.json"),
        r#"{"version":1,"active":"http://a:1","libraries":[{"base":"http://a:1","name":"lounge","user_name":"ann","device_name":"Phone","device_id":7}]}"#,
    )
    .unwrap();
    let core = core_in(
        &dir,
        Arc::new(MemoryHttpClient::new()),
        &Arc::new(MemorySecretStore::new()),
    );
    let libraries = core.state().libraries;
    assert_eq!(libraries.len(), 1);
    assert_eq!(libraries[0].role, None);
    assert_eq!(libraries[0].user_name, "ann");
    assert!(device.join("libraries.json").exists());
    assert!(!device.join("libraries.json.damaged").exists());
}

#[tokio::test]
async fn a_name_the_library_refuses_is_told_from_no_answer() {
    let mut harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let entry = core
        .pair(device_link(&harness).await, "Phone".into())
        .await
        .unwrap();
    for name in ["", "   ", &"x".repeat(65)] {
        assert_eq!(
            core.rename_this_device(entry.id.clone(), name.to_owned())
                .await,
            Err(LibraryError::NameRefused),
            "{name:?}"
        );
    }
    assert_eq!(core.state().libraries[0].device_name, "Phone");
    let good = core
        .rename_this_device(entry.id.clone(), "x".repeat(64))
        .await
        .unwrap();
    assert_eq!(good.device_name, "x".repeat(64));

    harness.pause().await;
    assert!(matches!(
        core.rename_this_device(entry.id, "Tablet".into()).await,
        Err(LibraryError::NoAnswer { .. })
    ));
    harness.resume().await;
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
    recorder.settled(&core).await;
    assert_eq!(*throwing.calls.lock().unwrap(), 1);

    // Sentinel: a listener still watching, added after the one that left. Listeners are
    // told in the order they were added (`listener.rs`, `notify`), so when this one has
    // been told the change, the one that left would have been told it before.
    let live = Arc::new(Recorder::default());
    core.watch_libraries(live.clone());
    core.unwatch_libraries(watched);
    let told = recorder.seen().len();
    core.rename_this_device(core.state().libraries[0].id.clone(), "C".into())
        .await
        .unwrap();
    live.settled(&core).await;
    assert_eq!(recorder.seen().len(), told);
    harness.stop().await;
}

#[tokio::test]
async fn listeners_are_called_in_order_one_at_a_time_on_a_core_thread() {
    let first = Harness::start().await;
    let second = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, first.tcp(), &secrets);
    let a = core
        .pair(device_link(&first).await, "A".into())
        .await
        .unwrap();
    let b = core
        .pair(device_link(&second).await, "B".into())
        .await
        .unwrap();
    // The first call to the listener waits until every command has been made, so that a
    // call that did not wait for it would overlap it.
    let recorder = Arc::new(Recorder {
        hold: Hold::closed(),
        ..Recorder::default()
    });
    core.watch_libraries(recorder.clone());

    // Synchronous commands from several threads at once.
    let mut workers = Vec::new();
    for worker in 0..4 {
        let core = core.clone();
        let (a, b) = (a.id.clone(), b.id.clone());
        workers.push(std::thread::spawn(move || {
            for turn in 0..25 {
                let id = if (worker + turn) % 2 == 0 { &a } else { &b };
                core.switch(id.clone()).unwrap();
            }
        }));
    }
    for worker in workers {
        worker.join().unwrap();
    }
    recorder.hold.open();
    recorder.settled(&core).await;
    assert!(
        !recorder.overlapped.load(Ordering::SeqCst),
        "two calls at once"
    );
    for thread in recorder.threads.lock().unwrap().iter() {
        assert_eq!(thread.as_deref(), Some("hoard-core"));
    }
    first.stop().await;
    second.stop().await;
}

/// The platform's client, but a `DELETE` (a revoke) waits for the test to let it go.
struct Gated {
    inner: Arc<dyn HttpClient>,
    reached: Arc<tokio::sync::Notify>,
    gate: Arc<tokio::sync::Notify>,
}

#[async_trait::async_trait]
impl HttpClient for Gated {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let revoke = request.method == HttpMethod::Delete;
        if revoke {
            self.reached.notify_one();
            self.gate.notified().await;
        }
        self.inner.send(request, timeout).await
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.inner.open(request, timeouts).await
    }
}

#[tokio::test]
async fn forgetting_a_library_paired_again_meanwhile_leaves_the_new_pairing() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let (reached, gate) = (
        Arc::new(tokio::sync::Notify::new()),
        Arc::new(tokio::sync::Notify::new()),
    );
    let core = core_in(
        &dir,
        Arc::new(Gated {
            inner: harness.tcp(),
            reached: reached.clone(),
            gate: gate.clone(),
        }),
        &secrets,
    );
    let one = core
        .pair(device_link(&harness).await, "One".into())
        .await
        .unwrap();

    let forgetting = {
        let (core, id) = (core.clone(), one.id.clone());
        tokio::spawn(async move { core.forget(id).await })
    };
    reached.notified().await;
    // While the revoke waits, the same library is paired again, as another device.
    core.pair(device_link(&harness).await, "Two".into())
        .await
        .unwrap();
    gate.notify_one();
    assert_eq!(forgetting.await.unwrap(), Ok(true));

    let state = core.state();
    assert_eq!(state.libraries.len(), 1);
    assert_eq!(state.libraries[0].device_name, "Two");
    let token_holder =
        ApiClient::paired(harness.tcp(), one.address.clone(), &one.id, &*secrets).unwrap();
    assert_eq!(token_holder.me().await.unwrap().device.name, "Two");
    harness.stop().await;
}

#[tokio::test]
async fn switch_never_makes_a_forgotten_library_active() {
    let first = Harness::start().await;
    let second = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, first.tcp(), &secrets);
    let a = core
        .pair(device_link(&first).await, "A".into())
        .await
        .unwrap();
    let b = core
        .pair(device_link(&second).await, "B".into())
        .await
        .unwrap();

    let switcher = {
        let (core, id, other) = (core.clone(), a.id.clone(), b.id.clone());
        std::thread::spawn(move || {
            while core.switch(id.clone()).is_ok() {
                // Makes `a` active again and again; `b` for a moment, to change it.
                let _ = core.switch(other.clone());
            }
        })
    };
    assert!(core.forget(a.id.clone()).await.is_ok());
    switcher.join().unwrap();
    let state = core.state();
    assert!(
        state
            .libraries
            .iter()
            .any(|l| Some(&l.id) == state.active.as_ref()),
        "{state:?}"
    );
    first.stop().await;
    second.stop().await;
}

/// A link naming `addresses`, with a code just made for a device of the owner's.
async fn link_naming(harness: &Harness, addresses: &[&str]) -> String {
    link_with(
        addresses,
        &harness.owner().device_code().await.unwrap().code,
    )
}

fn link_with(addresses: &[&str], code: &str) -> String {
    let to: String = addresses
        .iter()
        .map(|address| format!("to={}&", address.replace(':', "%3A").replace('/', "%2F")))
        .collect();
    format!("hoard://pair?{to}code={code}")
}

/// Nothing listens on port 1.
const DEAD: &str = "http://127.0.0.1:1";

/// Waits until `client`'s device is revoked, which is done in the background.
async fn revoked(client: &ApiClient) {
    tokio::time::timeout(HANG, async {
        while !matches!(
            client.me().await,
            Err(ClientError::Refused { status: 401, .. })
        ) {
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces the revoke; the timeout around it bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the device was not revoked");
}

#[tokio::test]
async fn a_library_is_paired_over_whichever_address_answers_and_kept_with_all() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let base = harness.base();
    let library_id = harness.owner().server_info().await.unwrap().library_id;

    let link = link_naming(&harness, &[DEAD, &base]).await;
    let look = core.look(link.clone()).await.unwrap();
    assert_eq!((&look.library_id, &look.address), (&library_id, &base));
    let entry = core.pair(link, "Phone".into()).await.unwrap();
    assert_eq!((&entry.id, &entry.address), (&library_id, &base));
    assert_eq!(entry.addresses, [DEAD, base.as_str()]);
    // It is used at the address that answered.
    let me = core.active_client().unwrap().me().await.unwrap();
    assert_eq!(me.device.name, "Phone");

    let file = std::fs::read(dir.path().join("device/libraries.json")).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&file).unwrap();
    assert_eq!(file["version"], 2);
    assert_eq!(file["active"], library_id);
    assert_eq!(file["libraries"][0]["library_id"], library_id);
    assert_eq!(
        file["libraries"][0]["addresses"],
        serde_json::json!([DEAD, base])
    );
    // After a restart all are kept, and the first is the one shown.
    let again = core_in(&dir, harness.tcp(), &secrets).state().libraries;
    assert_eq!(again[0].addresses, entry.addresses);
    assert_eq!(again[0].address, DEAD);
    assert!(!again[0].needs_pairing);

    let dead = link_naming(&harness, &[DEAD]).await;
    for failed in [
        core.look(dead.clone()).await.map(|_| ()),
        core.pair(dead, "Phone".into()).await.map(|_| ()),
    ] {
        match failed {
            Err(PairingError::NoAnswer {
                asked, held_back, ..
            }) => {
                assert_eq!(asked, [DEAD]);
                assert_eq!(held_back, [""; 0]);
            }
            other => panic!("{other:?}"),
        }
    }
    harness.stop().await;
}

#[tokio::test]
async fn an_older_librarys_link_asks_nothing_and_says_the_server_needs_updating() {
    let server = ScriptedServer::start(vec![json_route(
        "/api/server-info",
        200,
        &info(API_VERSION),
    )])
    .await
    .unwrap();
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, Arc::new(MemoryHttpClient::new()), &secrets);
    let link = link_to(&server).replace("?to=", "?at=");
    assert_eq!(
        core.look(link.clone()).await,
        Err(PairingError::UpdateServer)
    );
    assert_eq!(
        core.pair(link, "A".into()).await,
        Err(PairingError::UpdateServer)
    );
    assert_eq!(server.requests().len(), 0);
}

/// A gate that holds back one address.
struct HoldsBack(String);

#[async_trait::async_trait]
impl AddressGate for HoldsBack {
    async fn may_ask(&self, address: String) -> Result<bool, ListenerError> {
        Ok(address != self.0)
    }
}

#[tokio::test]
async fn an_address_the_platforms_gate_holds_back_is_named_and_not_asked() {
    let server = ScriptedServer::start(vec![json_route(
        "/api/server-info",
        200,
        &info(API_VERSION),
    )])
    .await
    .unwrap();
    let held = format!("http://127.0.0.1:{}", server.port());
    let dir = Scratch::new();
    let core = HoardCore::new(
        Arc::new(MemoryHttpClient::new()),
        Arc::new(MemorySecretStore::new()),
        dir.path().join("device").to_string_lossy().into_owned(),
        None,
        Some(Arc::new(HoldsBack(held.clone()))),
    )
    .unwrap();
    let link = link_with(&[&held, DEAD], &"ab".repeat(16));
    for failed in [
        core.look(link.clone()).await.map(|_| ()),
        core.pair(link, "A".into()).await.map(|_| ()),
    ] {
        match failed {
            Err(PairingError::NoAnswer {
                asked, held_back, ..
            }) => {
                assert_eq!(asked, [DEAD]);
                assert_eq!(held_back, [held.as_str()]);
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(server.requests().len(), 0);
}

#[tokio::test]
async fn pairing_a_listed_library_again_replaces_its_entry_in_place() {
    let (first, second) = (Harness::start().await, Harness::start().await);
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, first.tcp(), &secrets);
    let one = core
        .pair(device_link(&first).await, "One".into())
        .await
        .unwrap();
    let other = core
        .pair(device_link(&second).await, "Other".into())
        .await
        .unwrap();
    let old = ApiClient::paired(first.tcp(), one.address.clone(), &one.id, &*secrets).unwrap();

    // Known by its ID, though the link names another address first.
    let link = link_naming(&first, &[DEAD, &first.base()]).await;
    let look = core.look(link.clone()).await.unwrap();
    assert_eq!(look.replaces, Some(one.id.clone()));
    let two = core.pair(link, "Two".into()).await.unwrap();
    assert_eq!(two.id, one.id);
    assert_eq!(two.addresses, [DEAD.to_owned(), first.base()]);
    assert_eq!(core.state().libraries, [two.clone(), other]);
    assert_eq!(core.state().active, Some(two.id.clone()));
    let new = ApiClient::paired(first.tcp(), two.address, &two.id, &*secrets).unwrap();
    assert_eq!(new.me().await.unwrap().device.name, "Two");
    revoked(&old).await;
    first.stop().await;
    second.stop().await;
}

/// A device's `libraries.json` as version 1 wrote it, with the libraries at `bases`, the
/// first active, each used as the device `device_id`.
fn write_version_1(dir: &Scratch, bases: &[&str], device_id: i64) -> Vec<u8> {
    let libraries: Vec<_> = bases
        .iter()
        .map(|base| {
            serde_json::json!({
                "base": base, "name": "lounge", "user_name": "ann",
                "device_name": "Old", "device_id": device_id, "role": "admin"
            })
        })
        .collect();
    let file = serde_json::to_vec(
        &serde_json::json!({"version": 1, "active": bases[0], "libraries": libraries}),
    )
    .unwrap();
    let device = dir.path().join("device");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("libraries.json"), &file).unwrap();
    file
}

/// A device paired with `harness` as version 1 kept it: the token under the address.
async fn old_device(harness: &Harness, secrets: &MemorySecretStore) -> (i64, ApiClient) {
    let link = pairing::parse(&device_link(harness).await).unwrap();
    let paired = pairing::pair(harness.tcp(), None, &link, "Old".into())
        .await
        .unwrap();
    secrets
        .set(
            pairing::token_key(&harness.base()),
            paired.token.as_str().to_owned(),
        )
        .unwrap();
    let client = ApiClient::with_token(harness.tcp(), harness.base(), paired.token);
    (paired.device.id, client)
}

#[tokio::test]
async fn a_version_1_file_is_read_as_it_is_and_written_as_version_2_at_a_change() {
    let harness = Harness::start().await;
    let base = harness.base();
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let (device_id, _) = old_device(&harness, &secrets).await;
    let written = write_version_1(&dir, &[&base, "http://10.0.0.9:4673"], device_id);
    let core = core_in(&dir, harness.tcp(), &secrets);

    let state = core.state();
    assert_eq!(state.active.as_deref(), Some(base.as_str()));
    let [one, two] = &state.libraries[..] else {
        panic!("{state:?}");
    };
    assert_eq!((&one.id, &one.address), (&base, &base));
    assert_eq!(one.addresses, [base.as_str()]);
    assert!(!one.needs_pairing);
    assert_eq!(two.id, "http://10.0.0.9:4673");
    assert!(two.needs_pairing);
    let me = core.active_client().unwrap().me().await.unwrap();
    assert_eq!(me.device.id, device_id);
    let path = dir.path().join("device/libraries.json");
    assert_eq!(std::fs::read(&path).unwrap(), written);

    core.switch(two.id.clone()).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(file["version"], 2);
    assert_eq!(file["libraries"][0]["library_id"], serde_json::Value::Null);
    assert_eq!(core_in(&dir, harness.tcp(), &secrets).state(), core.state());
    harness.stop().await;
}

#[tokio::test]
async fn pairing_replaces_every_entry_without_an_id_at_an_address_of_the_link() {
    let harness = Harness::start().await;
    let base = harness.base();
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let (device_id, old) = old_device(&harness, &secrets).await;
    let stranger = "http://10.0.0.9:4673";
    write_version_1(&dir, &[&base, stranger, DEAD], device_id);
    secrets
        .set(pairing::token_key(DEAD), "dead".into())
        .unwrap();
    let core = core_in(&dir, harness.tcp(), &secrets);
    core.shell().keep_last_shown(Place::Inbox, 7).unwrap();
    let kept = core.shell().last_shown();
    assert!(kept.is_some());

    // Its first in the list, whatever the link's order.
    let link = link_naming(&harness, &[DEAD, &base]).await;
    let look = core.look(link.clone()).await.unwrap();
    assert_eq!(look.replaces.as_deref(), Some(base.as_str()));
    let new = core.pair(link, "New".into()).await.unwrap();
    assert_eq!(new.id, look.library_id);
    let state = core.state();
    assert_eq!(state.active, Some(new.id.clone()));
    assert_eq!(state.libraries.len(), 2);
    assert_eq!(state.libraries[0], new);
    assert_eq!(state.libraries[1].id, stranger);

    assert_eq!(core.shell().last_shown(), kept);
    let file = std::fs::read_to_string(dir.path().join("device/kept.json")).unwrap();
    assert!(!file.contains(&base), "{file}");
    for gone in [&base, DEAD] {
        assert_eq!(secrets.get(pairing::token_key(gone)).unwrap(), None);
    }
    let me = core.active_client().unwrap().me().await.unwrap();
    assert_eq!(me.device.name, "New");
    revoked(&old).await;
    harness.stop().await;
}

#[tokio::test]
async fn an_entry_with_the_id_and_one_without_are_replaced_together() {
    let harness = Harness::start().await;
    let base = harness.base();
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let (device_id, old) = old_device(&harness, &secrets).await;
    write_version_1(&dir, &[&base], device_id);
    let path = dir.path().join("device/libraries.json");
    let one = {
        let core = core_in(&dir, harness.tcp(), &secrets);
        core.shell().keep_last_shown(Place::Inbox, 7).unwrap();
        // The link names no address the old entry has, so both are listed after.
        let other = harness.base().replace("127.0.0.1", "localhost");
        let link = link_naming(&harness, &[&other]).await;
        let one = core.pair(link, "One".into()).await.unwrap();
        assert_eq!(core.state().libraries.len(), 2);
        core.shell().keep_last_shown(Place::Trash, 9).unwrap();
        one
    };
    let by_id = ApiClient::paired(harness.tcp(), one.address.clone(), &one.id, &*secrets).unwrap();
    let core = core_in(&dir, harness.tcp(), &secrets);
    let kept = core.shell().last_shown();
    assert!(kept.is_some());

    let link = link_naming(&harness, &[&base]).await;
    let two = core.pair(link, "Two".into()).await.unwrap();
    assert_eq!(core.state().libraries, std::slice::from_ref(&two));
    // What was kept of the entry with the ID stays; the other's goes.
    assert_eq!(core.shell().last_shown(), kept);
    let file = std::fs::read_to_string(dir.path().join("device/kept.json")).unwrap();
    assert!(!file.contains(&base), "{file}");
    assert_eq!(secrets.get(pairing::token_key(&base)).unwrap(), None);
    let file = std::fs::read_to_string(path).unwrap();
    assert!(file.contains(&two.id), "{file}");
    revoked(&old).await;
    revoked(&by_id).await;
    harness.stop().await;
}

/// A machine that says it is the library `library_id` and takes any code. The proof it
/// gives matches no challenge.
async fn impostor(library_id: &str) -> ScriptedServer {
    let info = serde_json::to_string(&ServerInfo {
        api_version: API_VERSION,
        server_version: "9".into(),
        library_name: "lounge".into(),
        library_id: library_id.into(),
    })
    .unwrap();
    let proof = serde_json::to_string(&Proof {
        library_id: library_id.into(),
        proof: "0".repeat(64),
    })
    .unwrap();
    ScriptedServer::start(vec![
        json_route("/api/server-info", 200, &info),
        json_route("/api/prove", 200, &proof),
        json_route(
            "/api/codes/use",
            200,
            r#"{"token":"new-token","user":{"id":1,"name":"ann","role":"admin","sensitive_granted":false,"owner":true,"created_at":1},"device":{"id":99,"user_id":1,"name":"Phone","local":false,"shows_sensitive":false,"created_at":2,"last_seen_at":null},"library_name":"lounge"}"#,
        ),
    ])
    .await
    .unwrap()
}

#[tokio::test]
async fn an_old_token_goes_only_to_an_address_that_proves_itself_with_it() {
    let harness = Harness::start().await;
    let library_id = harness.owner().server_info().await.unwrap().library_id;
    // Kept with its ID, and kept from before there were IDs.
    for with_id in [true, false] {
        let dir = Scratch::new();
        let secrets = Arc::new(MemorySecretStore::new());
        let (device_id, mut old) = old_device(&harness, &secrets).await;
        if !with_id {
            write_version_1(&dir, &[&harness.base()], device_id);
        }
        let core = core_in(&dir, harness.tcp(), &secrets);
        if with_id {
            let link = device_link(&harness).await;
            let one = core.pair(link, "One".into()).await.unwrap();
            old = ApiClient::paired(harness.tcp(), one.address, &one.id, &*secrets).unwrap();
        }

        let other = impostor(&library_id).await;
        let address = format!("http://127.0.0.1:{}", other.port());
        // The impostor is named first; the known address, second, is asked who it is.
        let link = link_with(&[&address, &harness.base()], &"ab".repeat(16));
        let paired = core.pair(link, "Two".into()).await.unwrap();
        assert_eq!(paired.address, address);
        assert_eq!(core.state().libraries, [paired]);

        // Revoked at the address that proved itself, which is the last thing done with it.
        // The impostor may have been asked for a proof too, and got no token.
        revoked(&old).await;
        for request in other.requests() {
            assert_eq!(request.header_values("authorization").count(), 0);
            assert!(
                ["/api/server-info", "/api/codes/use", "/api/prove"].contains(&request.path()),
                "{request:?}"
            );
        }
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_failed_save_puts_both_keys_and_the_entries_back() {
    let harness = Harness::start().await;
    let base = harness.base();
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let (device_id, old) = old_device(&harness, &secrets).await;
    write_version_1(&dir, &[&base], device_id);
    let library_id = harness.owner().server_info().await.unwrap().library_id;
    let keys = [&base, &library_id].map(|id| pairing::token_key(id));
    let tokens = || keys.clone().map(|key| secrets.get(key).unwrap());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let before = (core.state(), tokens());
    assert!(before.1[0].is_some() && before.1[1].is_none());
    break_saving(&dir);

    let result = core.pair(device_link(&harness).await, "New".into()).await;
    assert!(
        matches!(result, Err(PairingError::Storage { .. })),
        "{result:?}"
    );
    assert_eq!((core.state(), tokens()), before);
    assert_eq!(old.me().await.unwrap().device.id, device_id);
    harness.stop().await;
}

/// Makes the next save of the libraries fail: the file's name is a directory with
/// something in it, which the rename cannot replace.
fn break_saving(dir: &Scratch) {
    let file = dir.path().join("device/libraries.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    std::fs::write(file.join("in"), b"x").unwrap();
}

#[tokio::test]
async fn a_failed_save_leaves_the_token_and_the_entry_together() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let one = core
        .pair(device_link(&harness).await, "One".into())
        .await
        .unwrap();
    let key = pairing::token_key(&one.id);
    let token = secrets.get(key.clone()).unwrap().unwrap();
    let before = core.state();
    break_saving(&dir);

    // Pairing again cannot be saved: the old token is put back.
    let result = core.pair(device_link(&harness).await, "Two".into()).await;
    assert!(
        matches!(result, Err(PairingError::Storage { .. })),
        "{result:?}"
    );
    assert_eq!(secrets.get(key.clone()).unwrap(), Some(token.clone()));
    assert_eq!(core.state(), before);

    // Forgetting cannot be saved: the entry stays, and so does its token.
    let result = core.forget(one.id.clone()).await;
    assert!(
        matches!(result, Err(LibraryError::Failed { .. })),
        "{result:?}"
    );
    assert_eq!(secrets.get(key).unwrap(), Some(token));
    assert_eq!(core.state(), before);
    harness.stop().await;
}

/// A client that answers every request with a server error.
struct Broken;

#[async_trait::async_trait]
impl HttpClient for Broken {
    async fn send(&self, _: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
        Ok(HttpResponse {
            head: HttpResponseHead {
                status: 500,
                headers: vec![],
            },
            body: b"oops".to_vec(),
        })
    }

    async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
        Err(HttpError::Unexpected {
            detail: "not used".into(),
        })
    }
}

#[test]
fn a_bundled_server_that_cannot_be_read_is_no_answer_whatever_the_failure() {
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let result = HoardCore::new(
        Arc::new(MemoryHttpClient::new()),
        secrets,
        dir.path().join("device").to_string_lossy().into_owned(),
        Some(Arc::new(Broken)),
        None,
    );
    assert!(
        matches!(result, Err(LibraryError::NoAnswer { .. })),
        "{:?}",
        result.err()
    );
}

/// Wraps the platform's client; a `DELETE` (a revoke) is answered as `on_revoke` says
/// while that is set.
struct Rigged {
    inner: Arc<dyn HttpClient>,
    on_revoke: Mutex<Option<Result<u16, HttpError>>>,
    /// Told once for each revoke answered as `on_revoke` says.
    answered: tokio::sync::Notify,
}

impl Rigged {
    fn new(inner: Arc<dyn HttpClient>) -> Arc<Rigged> {
        Arc::new(Rigged {
            inner,
            on_revoke: Mutex::new(None),
            answered: tokio::sync::Notify::new(),
        })
    }

    fn revoke_answers(&self, answer: Result<u16, HttpError>) {
        *self.on_revoke.lock().unwrap() = Some(answer);
    }
}

#[async_trait::async_trait]
impl HttpClient for Rigged {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        if request.method == HttpMethod::Delete
            && let Some(answer) = self.on_revoke.lock().unwrap().clone()
        {
            self.answered.notify_one();
            return answer.map(|status| HttpResponse {
                head: HttpResponseHead {
                    status,
                    headers: vec![],
                },
                body: Vec::new(),
            });
        }
        self.inner.send(request, timeout).await
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.inner.open(request, timeouts).await
    }
}

/// A secret store whose `get` calls back into the core, as a platform's may.
struct ReenteringStore {
    inner: MemorySecretStore,
    core: std::sync::OnceLock<std::sync::Weak<HoardCore>>,
}

impl SecretStore for ReenteringStore {
    fn get(&self, key: String) -> Result<Option<String>, hoard_core::secrets::SecretStoreError> {
        if let Some(core) = self.core.get().and_then(std::sync::Weak::upgrade) {
            let _ = core.state();
        }
        self.inner.get(key)
    }

    fn set(
        &self,
        key: String,
        secret: String,
    ) -> Result<(), hoard_core::secrets::SecretStoreError> {
        self.inner.set(key, secret)
    }

    fn remove(&self, key: String) -> Result<(), hoard_core::secrets::SecretStoreError> {
        self.inner.remove(key)
    }
}

#[tokio::test]
async fn the_secret_store_is_called_with_the_libraries_lock_released() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let store = Arc::new(ReenteringStore {
        inner: MemorySecretStore::new(),
        core: std::sync::OnceLock::new(),
    });
    let store_dir = dir.path().join("device").to_string_lossy().into_owned();
    let core = HoardCore::new(harness.tcp(), store.clone(), store_dir, None, None).unwrap();
    core.pair(device_link(&harness).await, "Phone".into())
        .await
        .unwrap();
    store.core.set(Arc::downgrade(&core)).ok().unwrap();

    let (done, finished) = std::sync::mpsc::channel();
    let worker = core.clone();
    std::thread::spawn(move || {
        let client = worker.active_client().is_some();
        // `grid` reaches the library through `Shared::active`.
        let grid = worker
            .grid(
                hoard_core::shell::Place::All,
                0,
                hoard_core::query::TextUnits::Utf16,
            )
            .is_ok();
        let _ = done.send((client, grid));
    });
    // A time limit is how a deadlock shows: the thread never answers.
    let answered = finished.recv_timeout(HANG);
    assert_eq!(
        answered,
        Ok((true, true)),
        "the core deadlocked on the store"
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_core_with_a_bundled_client_made_inside_a_runtime_fails_instead_of_panicking() {
    let dir = Scratch::new();
    let result = HoardCore::new(
        Arc::new(MemoryHttpClient::new()),
        Arc::new(MemorySecretStore::new()),
        dir.path().join("device").to_string_lossy().into_owned(),
        Some(Arc::new(MemoryHttpClient::new())),
        None,
    );
    assert!(
        matches!(result, Err(LibraryError::Failed { .. })),
        "{:?}",
        result.err()
    );
}

#[test]
fn an_empty_store_directory_is_refused() {
    let result = HoardCore::new(
        Arc::new(MemoryHttpClient::new()),
        Arc::new(MemorySecretStore::new()),
        String::new(),
        None,
        None,
    );
    assert!(
        matches!(result, Err(LibraryError::Failed { .. })),
        "{:?}",
        result.err()
    );
}

#[test]
fn a_base_listed_twice_loads_once_and_a_libraries_file_that_is_a_directory_loads_none() {
    let dir = Scratch::new();
    let device = dir.path().join("device");
    std::fs::create_dir_all(&device).unwrap();
    let library = |name: &str| {
        format!(
            r#"{{"base":"http://a:1","name":"{name}","user_name":"ann","device_name":"Phone","device_id":7}}"#
        )
    };
    std::fs::write(
        device.join("libraries.json"),
        format!(
            r#"{{"version":1,"active":"http://a:1","libraries":[{},{}]}}"#,
            library("first"),
            library("second")
        ),
    )
    .unwrap();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, Arc::new(MemoryHttpClient::new()), &secrets);
    let libraries = core.state().libraries;
    assert_eq!(libraries.len(), 1);
    assert_eq!(libraries[0].name, "first");

    let other = Scratch::new();
    let device = other.path().join("device");
    std::fs::create_dir_all(device.join("libraries.json")).unwrap();
    let core = core_in(&other, Arc::new(MemoryHttpClient::new()), &secrets);
    assert_eq!(core.state().libraries, []);
}

#[tokio::test]
async fn pairing_an_address_again_revokes_the_device_it_replaces() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let one = core
        .pair(device_link(&harness).await, "One".into())
        .await
        .unwrap();
    let first = ApiClient::paired(harness.tcp(), one.address.clone(), &one.id, &*secrets).unwrap();
    core.pair(device_link(&harness).await, "Two".into())
        .await
        .unwrap();
    let second = ApiClient::paired(harness.tcp(), one.address.clone(), &one.id, &*secrets).unwrap();

    // The revoke is sent in the background: poll until the first token is refused.
    let refused = Arc::new(AtomicBool::new(false));
    let seen = refused.clone();
    tokio::time::timeout(HANG, async move {
        loop {
            if matches!(
                first.me().await,
                Err(ClientError::Refused { status: 401, .. })
            ) {
                seen.store(true, Ordering::SeqCst);
                return;
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces the revoke; the timeout around it bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the first token still works");
    assert!(refused.load(Ordering::SeqCst));
    assert_eq!(second.me().await.unwrap().device.name, "Two");
    harness.stop().await;
}

#[tokio::test]
async fn a_revoke_that_fails_changes_nothing_about_the_new_pairing() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let rigged = Rigged::new(harness.tcp());
    let core = core_in(&dir, rigged.clone(), &secrets);
    let one = core
        .pair(device_link(&harness).await, "One".into())
        .await
        .unwrap();
    let first = ApiClient::paired(harness.tcp(), one.address.clone(), &one.id, &*secrets).unwrap();
    rigged.revoke_answers(Ok(503));
    let two = core
        .pair(device_link(&harness).await, "Two".into())
        .await
        .unwrap();
    assert_eq!(two.device_name, "Two");
    assert_eq!(core.state().libraries, std::slice::from_ref(&two));
    // The best-effort revoke is answered 503 in the background; wait for that.
    tokio::time::timeout(HANG, rigged.answered.notified())
        .await
        .expect("the revoke was never sent");
    assert_eq!(core.state().libraries.len(), 1);
    assert_eq!(core.state().libraries[0].device_name, "Two");
    let second = ApiClient::paired(harness.tcp(), two.address, &two.id, &*secrets).unwrap();
    assert_eq!(second.me().await.unwrap().device.name, "Two");
    // Refused, so the old device is still there.
    assert_eq!(first.me().await.unwrap().device.name, "One");
    harness.stop().await;
}

#[tokio::test]
async fn a_forget_whose_revoke_loses_the_connection_or_fails_unexpectedly_forgets_all_the_same() {
    for failure in [
        HttpError::ConnectionLost {
            detail: "reset".into(),
        },
        HttpError::Unexpected {
            detail: "odd".into(),
        },
    ] {
        let harness = Harness::start().await;
        let dir = Scratch::new();
        let secrets = Arc::new(MemorySecretStore::new());
        let rigged = Rigged::new(harness.tcp());
        let core = core_in(&dir, rigged.clone(), &secrets);
        let entry = core
            .pair(device_link(&harness).await, "Phone".into())
            .await
            .unwrap();
        rigged.revoke_answers(Err(failure));
        assert_eq!(core.forget(entry.id.clone()).await, Ok(false));
        assert_eq!(core.state().libraries, []);
        assert_eq!(secrets.get(pairing::token_key(&entry.id)).unwrap(), None);
        harness.stop().await;
    }
}

#[tokio::test]
async fn a_forget_whose_revoke_is_refused_as_unauthorised_forgets_and_says_revoked() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let rigged = Rigged::new(harness.tcp());
    let core = core_in(&dir, rigged.clone(), &secrets);
    let entry = core
        .pair(device_link(&harness).await, "Phone".into())
        .await
        .unwrap();
    rigged.revoke_answers(Ok(401));
    assert_eq!(core.forget(entry.id.clone()).await, Ok(true));
    assert_eq!(core.state().libraries, []);
    harness.stop().await;
}

#[tokio::test]
async fn a_library_whose_token_is_missing_needs_pairing_until_it_is_paired_again() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness.tcp(), &secrets);
    let entry = core
        .pair(device_link(&harness).await, "Phone".into())
        .await
        .unwrap();
    assert!(!entry.needs_pairing);

    // Another start, with the token gone from the store.
    secrets.remove(pairing::token_key(&entry.id)).unwrap();
    let again = core_in(&dir, harness.tcp(), &secrets);
    assert!(again.state().libraries[0].needs_pairing);
    let recorder = Arc::new(Recorder::default());
    again.watch_libraries(recorder.clone());

    let paired = again
        .pair(device_link(&harness).await, "Phone".into())
        .await
        .unwrap();
    assert!(!paired.needs_pairing);
    assert!(!again.state().libraries[0].needs_pairing);

    // A token that goes missing while the core runs is noticed and announced.
    secrets.remove(pairing::token_key(&entry.id)).unwrap();
    assert!(again.active_client().is_none());
    assert!(again.state().libraries[0].needs_pairing);
    recorder.settled(&again).await;
    assert!(recorder.seen().last().unwrap().libraries[0].needs_pairing);
    harness.stop().await;
}

#[tokio::test]
async fn pairing_against_an_older_server_a_taken_name_and_a_long_name_are_told_apart() {
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, Arc::new(MemoryHttpClient::new()), &secrets);
    let older = ScriptedServer::start(vec![json_route(
        "/api/server-info",
        200,
        &info(API_VERSION - 1),
    )])
    .await
    .unwrap();
    assert_eq!(
        core.pair(link_to(&older), "A".into()).await,
        Err(PairingError::UpdateServer)
    );

    let harness = Harness::start().await;
    let core = core_in(&dir, harness.tcp(), &secrets);
    // A name the invite gives a user that was taken meanwhile by another invite.
    let invite = || async {
        harness
            .owner()
            .invite(hoard_api::InviteRequest {
                name: "Ada".into(),
                role: hoard_api::Role::Viewer,
            })
            .await
            .unwrap()
            .link
    };
    let (first, second) = (invite().await, invite().await);
    core.pair(first, "Phone".into()).await.unwrap();
    assert_eq!(
        core.pair(second, "Phone".into()).await,
        Err(PairingError::NameTaken)
    );
    assert_eq!(
        core.pair(device_link(&harness).await, "x".repeat(65)).await,
        Err(PairingError::InvalidDeviceName)
    );
    harness.stop().await;
}
