//! The paired-libraries view-model, `HoardCore`, against a real `hoard-server` and a
//! scripted one.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{API_VERSION, ServerInfo};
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
    // Looking changes nothing: the listener is told only the state it began with.
    assert!(recorder.seen().iter().all(|s| s.libraries.is_empty()));
    // Still usable.
    core.look(link.clone()).await.unwrap();

    let entry = core.pair(link, "Laptop".into()).await.unwrap();
    assert_eq!(entry.id, harness.base());
    assert_eq!(entry.address, harness.base());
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
        library_id: "ab".repeat(16),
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
    let token_holder = ApiClient::paired(harness.tcp(), one.id.clone(), &*secrets).unwrap();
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
    let core = HoardCore::new(harness.tcp(), store.clone(), store_dir, None).unwrap();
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
    let first = ApiClient::paired(harness.tcp(), one.id.clone(), &*secrets).unwrap();
    core.pair(device_link(&harness).await, "Two".into())
        .await
        .unwrap();
    let second = ApiClient::paired(harness.tcp(), one.id.clone(), &*secrets).unwrap();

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
    let first = ApiClient::paired(harness.tcp(), one.id.clone(), &*secrets).unwrap();
    rigged.revoke_answers(Ok(503));
    let two = core
        .pair(device_link(&harness).await, "Two".into())
        .await
        .unwrap();
    assert_eq!(two.device_name, "Two");
    assert_eq!(core.state().libraries, [two]);
    // The best-effort revoke is answered 503 in the background; wait for that.
    tokio::time::timeout(HANG, rigged.answered.notified())
        .await
        .expect("the revoke was never sent");
    assert_eq!(core.state().libraries.len(), 1);
    assert_eq!(core.state().libraries[0].device_name, "Two");
    let second = ApiClient::paired(
        harness.tcp(),
        core.state().libraries[0].id.clone(),
        &*secrets,
    )
    .unwrap();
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
