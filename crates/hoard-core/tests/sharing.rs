//! The sharing view-model of the bundled library, against a real `hoard-server` over its
//! local socket.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hoard_core::api::ClientError;
use hoard_core::http::{
    HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, OpenResponse, ReqwestHttpClient,
    ResponseBody, StreamTimeouts,
};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::pairing;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::sharing::{
    CodeView, SharingError, SharingFailure, SharingListener, SharingModel, SharingState,
};

mod support;
use support::Harness;
use support::scratch::Scratch;

#[derive(Default)]
struct Recorder {
    states: Mutex<Vec<SharingState>>,
    /// Every call in order: a state as `state`, a device's name as `added: <name>`.
    calls: Mutex<Vec<String>>,
}

impl Recorder {
    fn last(&self) -> Option<SharingState> {
        self.states.lock().unwrap().last().cloned()
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// Waits up to `within` until the last state told satisfies `ok`.
    async fn until(
        &self,
        what: &str,
        within: Duration,
        ok: impl Fn(&SharingState) -> bool,
    ) -> SharingState {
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
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn code(&self, within: Duration) -> (String, i64) {
        let state = self
            .until("a ready code", within, |s| {
                matches!(s.code, CodeView::Ready { .. })
            })
            .await;
        match state.code {
            CodeView::Ready { link, expires_at } => (link, expires_at),
            _ => unreachable!(),
        }
    }
}

impl SharingListener for Recorder {
    fn on_change(&self, state: SharingState) -> Result<(), ListenerError> {
        self.calls.lock().unwrap().push("state".into());
        self.states.lock().unwrap().push(state);
        Ok(())
    }

    fn on_device_added(&self, device_name: String) -> Result<(), ListenerError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("added: {device_name}"));
        Ok(())
    }
}

/// Holds a request, before it is sent or after its answer has come back, until the test
/// lets it go.
#[derive(Default)]
struct Gate {
    reached: tokio::sync::Notify,
    release: tokio::sync::Notify,
}

impl Gate {
    async fn pass(&self) {
        self.reached.notify_one();
        self.release.notified().await;
    }

    /// Waits until a request is held.
    async fn reached(&self) {
        tokio::time::timeout(SOON, self.reached.notified())
            .await
            .expect("a request reaches the gate");
    }

    fn release(&self) {
        self.release.notify_one();
    }
}

/// The bundled client, as the desktop makes it, that counts the event streams open and
/// can shorten the life of the codes it is shown.
struct Tap {
    /// Fails the first request to make a code, as a connection that drops does.
    fail_first: std::sync::atomic::AtomicBool,
    /// Holds each request to make a code this long before it goes on.
    delay: Option<Duration>,
    inner: ReqwestHttpClient,
    open: Arc<AtomicUsize>,
    /// Rewrites the `expires_at` of a made code to this long from now.
    expiry: Option<Duration>,
    /// Holds the first answer to `GET /api/sharing`, a read of the switch.
    read_gate: Mutex<Option<Arc<Gate>>>,
    /// Holds the first `PUT /api/sharing`, a change of the switch, before it is sent.
    change_gate: Mutex<Option<Arc<Gate>>>,
    /// Fails the first `PUT /api/sharing`, as a connection that drops does.
    fail_change: std::sync::atomic::AtomicBool,
    /// Holds the first event stream before it is opened.
    open_gate: Mutex<Option<Arc<Gate>>>,
}

/// Takes the gate out of `slot`, so that it holds only one request.
fn take(slot: &Mutex<Option<Arc<Gate>>>) -> Option<Arc<Gate>> {
    slot.lock().unwrap().take()
}

/// What a [`Tap`] does besides passing requests on; nothing by default.
#[derive(Default)]
struct Taps {
    expiry: Option<Duration>,
    fail_first: bool,
    delay: Option<Duration>,
    read_gate: Option<Arc<Gate>>,
    change_gate: Option<Arc<Gate>>,
    fail_change: bool,
    open_gate: Option<Arc<Gate>>,
}

#[async_trait::async_trait]
impl HttpClient for Tap {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let makes_code =
            request.method == HttpMethod::Post && request.url.ends_with("/api/me/codes");
        if makes_code {
            if let Some(delay) = self.delay {
                tokio::time::sleep(delay).await;
            }
            if self.fail_first.swap(false, Ordering::SeqCst) {
                return Err(HttpError::Connect {
                    detail: "scripted".into(),
                });
            }
        }
        let switch = request.url.ends_with("/api/sharing");
        let reads_switch = switch && request.method == HttpMethod::Get;
        if switch && request.method == HttpMethod::Put {
            if let Some(gate) = take(&self.change_gate) {
                gate.pass().await;
            }
            if self.fail_change.swap(false, Ordering::SeqCst) {
                return Err(HttpError::Connect {
                    detail: "scripted".into(),
                });
            }
        }
        let mut response = self.inner.send(request, timeout).await?;
        if let Some(gate) = reads_switch.then(|| take(&self.read_gate)).flatten() {
            gate.pass().await;
        }
        if let (true, Some(expiry)) = (makes_code, self.expiry)
            && let Ok(mut made) = serde_json::from_slice::<serde_json::Value>(&response.body)
        {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            made["expires_at"] = ((now + expiry).as_millis() as i64).into();
            response.body = serde_json::to_vec(&made).unwrap();
            response.head.headers.retain(|h| h.name != "content-length");
        }
        Ok(response)
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        if let Some(gate) = take(&self.open_gate) {
            gate.pass().await;
        }
        let opened = self.inner.open(request, timeouts).await?;
        self.open.fetch_add(1, Ordering::SeqCst);
        Ok(OpenResponse {
            head: opened.head,
            body: Arc::new(Counted {
                body: opened.body,
                open: self.open.clone(),
                released: std::sync::atomic::AtomicBool::new(false),
            }),
        })
    }
}

struct Counted {
    body: Arc<dyn ResponseBody>,
    open: Arc<AtomicUsize>,
    released: std::sync::atomic::AtomicBool,
}

#[async_trait::async_trait]
impl ResponseBody for Counted {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        self.body.next_chunk().await
    }

    fn release(&self) {
        if !self.released.swap(true, Ordering::SeqCst) {
            self.open.fetch_sub(1, Ordering::SeqCst);
        }
        self.body.release();
    }
}

struct Desktop {
    _core: Arc<HoardCore>,
    sharing: Arc<SharingModel>,
    open: Arc<AtomicUsize>,
    _dir: Scratch,
}

/// A core with `harness` as its bundled library. Made off the runtime's threads, since it
/// reads the server before it returns.
async fn desktop(harness: &Harness, expiry: Option<Duration>) -> Desktop {
    desktop_with(
        harness,
        Taps {
            expiry,
            ..Taps::default()
        },
    )
    .await
}

async fn desktop_with(harness: &Harness, taps: Taps) -> Desktop {
    let dir = Scratch::new();
    let open = Arc::new(AtomicUsize::new(0));
    let tap = Tap {
        fail_first: std::sync::atomic::AtomicBool::new(taps.fail_first),
        delay: taps.delay,
        inner: ReqwestHttpClient::unix_socket(&harness.socket),
        open: open.clone(),
        expiry: taps.expiry,
        read_gate: Mutex::new(taps.read_gate),
        change_gate: Mutex::new(taps.change_gate),
        fail_change: std::sync::atomic::AtomicBool::new(taps.fail_change),
        open_gate: Mutex::new(taps.open_gate),
    };
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(Arc::new(tap)),
        )
        .expect("a core starts")
    })
    .await
    .unwrap();
    let sharing = core.sharing().expect("a bundled library is shared");
    Desktop {
        _core: core,
        sharing,
        open,
        _dir: dir,
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn code_of(link: &str) -> String {
    pairing::parse(link).unwrap().code().to_owned()
}

/// Whether the owner can still read the code.
async fn readable(harness: &Harness, link: &str) -> bool {
    match harness.owner().read_code(&code_of(link)).await {
        Ok(_) => true,
        Err(ClientError::Refused { status: 404, .. }) => false,
        Err(other) => panic!("reading a code failed: {other}"),
    }
}

const SOON: Duration = Duration::from_secs(5);

#[tokio::test]
async fn the_switch_and_the_code_follow_each_other() {
    let port = free_port();
    let harness = Harness::local_only(port).await;
    let desktop = desktop(&harness, None).await;
    let recorder = Arc::new(Recorder::default());
    let id = desktop.sharing.watch(recorder.clone());

    let first = recorder.until("a state", SOON, |_| true).await;
    assert!(!first.on);
    assert_eq!(first.code, CodeView::None);

    let state = desktop.sharing.set_sharing(true).await.unwrap();
    assert!(state.on && !state.changing, "{state:?}");
    assert_eq!(state.addresses, [format!("http://127.0.0.1:{port}")]);
    let (link, expires_at) = recorder.code(SOON).await;
    assert!(link.starts_with("hoard://pair?at="), "{link}");
    assert!(expires_at > 0);
    assert!(readable(&harness, &link).await);
    assert_eq!(recorder.last().unwrap().addresses, state.addresses);

    let state = desktop.sharing.set_sharing(false).await.unwrap();
    assert!(!state.on);
    assert_eq!(state.code, CodeView::None);
    recorder
        .until("off with no code", SOON, |s| {
            !s.on && s.code == CodeView::None
        })
        .await;
    assert!(
        !readable(&harness, &link).await,
        "turning off withdraws the code"
    );

    desktop.sharing.unwatch(id);
    harness.stop().await;
}

#[tokio::test]
async fn a_read_of_the_switch_from_before_a_change_does_not_undo_it() {
    let harness = Harness::local_only(free_port()).await;
    let gate = Arc::new(Gate::default());
    let desktop = desktop_with(
        &harness,
        Taps {
            read_gate: Some(gate.clone()),
            ..Taps::default()
        },
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    // The read at the connection has its answer, off, and is held.
    gate.reached().await;

    let state = desktop.sharing.set_sharing(true).await.unwrap();
    assert!(state.on, "{state:?}");
    gate.release();

    recorder.code(SOON).await;
    assert!(recorder.last().unwrap().on);
    harness.stop().await;
}

#[tokio::test]
async fn a_read_of_the_switch_a_failed_change_overlapped_is_taken_again() {
    // The switch is on at the server.
    let harness = Harness::start().await;
    let gate = Arc::new(Gate::default());
    let desktop = desktop_with(
        &harness,
        Taps {
            read_gate: Some(gate.clone()),
            fail_change: true,
            ..Taps::default()
        },
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    // The read at the connection has its answer, on, and is held.
    gate.reached().await;

    let state = desktop.sharing.set_sharing(false).await.unwrap();
    assert!(
        matches!(state.failure, Some(SharingFailure::Failed { .. })),
        "{state:?}"
    );
    gate.release();

    recorder.code(SOON).await;
    assert!(recorder.last().unwrap().on);
    harness.stop().await;
}

#[tokio::test]
async fn a_read_of_the_switch_begun_during_a_change_does_not_undo_it() {
    let harness = Harness::local_only(free_port()).await;
    let (open, change, read) = (
        Arc::new(Gate::default()),
        Arc::new(Gate::default()),
        Arc::new(Gate::default()),
    );
    let desktop = desktop_with(
        &harness,
        Taps {
            open_gate: Some(open.clone()),
            change_gate: Some(change.clone()),
            read_gate: Some(read.clone()),
            ..Taps::default()
        },
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    open.reached().await;

    // The change has begun; its request is held before it is sent.
    let sharing = desktop.sharing.clone();
    let changing = tokio::spawn(async move { sharing.set_sharing(true).await });
    change.reached().await;
    // The stream connects, and the read it sets off is answered, off, and held.
    open.release();
    read.reached().await;

    change.release();
    let state = changing.await.unwrap().unwrap();
    assert!(state.on, "{state:?}");
    read.release();

    recorder.code(SOON).await;
    assert!(recorder.last().unwrap().on);
    harness.stop().await;
}

#[tokio::test]
async fn a_device_using_the_code_is_named_and_the_code_renewed() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop(&harness, None).await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    let (link, _) = recorder.code(SOON).await;

    // Another device, over TCP.
    let other = Scratch::new();
    let (tcp, store) = (harness.tcp(), other.path().join("device"));
    let phone = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            None,
        )
        .unwrap()
    })
    .await
    .unwrap();
    phone.pair(link.clone(), "Phone".into()).await.unwrap();

    let used = tokio::time::Instant::now();
    recorder
        .until(
            "a new code",
            Duration::from_secs(1),
            |s| matches!(&s.code, CodeView::Ready { link: now, .. } if *now != link),
        )
        .await;
    assert!(used.elapsed() < Duration::from_secs(1));
    let calls = recorder.calls();
    let added = calls
        .iter()
        .position(|c| c == "added: Phone")
        .expect("the device is named");
    assert_eq!(calls.iter().filter(|c| c.starts_with("added")).count(), 1);
    // The state with the new code comes after the name.
    assert!(calls[added..].iter().any(|c| c == "state"), "{calls:?}");
    harness.stop().await;
}

#[tokio::test]
async fn a_code_that_runs_out_is_replaced() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop(&harness, Some(Duration::from_millis(600))).await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    let (first, _) = recorder.code(SOON).await;
    recorder
        .until(
            "another code",
            SOON,
            |s| matches!(&s.code, CodeView::Ready { link, .. } if *link != first),
        )
        .await;
    assert!(
        !recorder.calls().iter().any(|c| c.starts_with("added")),
        "running out is not a device"
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_port_in_use_is_the_failure_until_a_success_clears_it() {
    let taken = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let harness = Harness::local_only(port).await;
    let desktop = desktop(&harness, None).await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());

    let state = desktop.sharing.set_sharing(true).await.unwrap();
    assert!(!state.on && !state.changing, "{state:?}");
    assert_eq!(state.failure, Some(SharingFailure::PortInUse));
    assert_eq!(state.code, CodeView::None);
    recorder
        .until("the failure", SOON, |s| {
            s.failure == Some(SharingFailure::PortInUse)
        })
        .await;

    drop(taken);
    let state = desktop.sharing.set_sharing(true).await.unwrap();
    assert!(state.on, "{state:?}");
    assert_eq!(state.failure, None);
    recorder.code(SOON).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_new_code_withdraws_the_shown_one() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop(&harness, None).await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    let (first, _) = recorder.code(SOON).await;
    assert!(readable(&harness, &first).await);

    let state = desktop.sharing.new_code().await.unwrap();
    let CodeView::Ready { link: second, .. } = state.code else {
        panic!("no new code: {state:?}");
    };
    assert_ne!(second, first);
    assert!(!readable(&harness, &first).await, "the first is withdrawn");
    assert!(readable(&harness, &second).await);
    harness.stop().await;
}

#[tokio::test]
async fn the_last_listener_leaving_withdraws_the_code_and_stops_the_stream() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop(&harness, None).await;
    let (one, two) = (Arc::new(Recorder::default()), Arc::new(Recorder::default()));
    let first = desktop.sharing.watch(one.clone());
    let second = desktop.sharing.watch(two.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    let (link, _) = one.code(SOON).await;
    two.code(SOON).await;
    assert_eq!(
        desktop.open.load(Ordering::SeqCst),
        1,
        "one stream for both"
    );

    desktop.sharing.unwatch(first);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        readable(&harness, &link).await,
        "one listener still watches"
    );
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);

    desktop.sharing.unwatch(second);
    for _ in 0..100 {
        if !readable(&harness, &link).await && desktop.open.load(Ordering::SeqCst) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!readable(&harness, &link).await, "the code is withdrawn");
    assert_eq!(
        desktop.open.load(Ordering::SeqCst),
        0,
        "the stream is stopped"
    );
    assert_eq!(desktop.sharing.state().code, CodeView::None);
    harness.stop().await;
}

#[tokio::test]
async fn without_a_bundled_library_there_is_nothing_to_share() {
    let dir = Scratch::new();
    let core = HoardCore::new(
        Arc::new(ReqwestHttpClient::new()),
        Arc::new(MemorySecretStore::new()),
        dir.path().join("device").to_string_lossy().into_owned(),
        None,
    )
    .unwrap();
    assert!(matches!(core.sharing(), Err(SharingError::NotBundled)));
}

#[tokio::test]
async fn a_code_from_new_code_after_a_failure_is_renewed_at_expiry() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop_with(
        &harness,
        Taps {
            expiry: Some(Duration::from_millis(600)),
            fail_first: true,
            ..Taps::default()
        },
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    recorder
        .until("a failed code", SOON, |s| {
            matches!(s.code, CodeView::Failed { .. })
        })
        .await;
    let state = desktop.sharing.new_code().await.unwrap();
    let CodeView::Ready { link: first, .. } = state.code else {
        panic!("{state:?}")
    };
    recorder
        .until(
            "another code after expiry",
            Duration::from_secs(3),
            |s| matches!(&s.code, CodeView::Ready { link, .. } if *link != first),
        )
        .await;
    harness.stop().await;
}

#[tokio::test]
async fn leaving_while_a_code_is_being_made_leaves_no_code() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop_with(
        &harness,
        Taps {
            delay: Some(Duration::from_millis(300)),
            ..Taps::default()
        },
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    let id = desktop.sharing.watch(recorder.clone());
    recorder.until("a state", SOON, |_| true).await;
    desktop.sharing.set_sharing(true).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    desktop.sharing.unwatch(id);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(desktop.sharing.state().code, CodeView::None);
    assert_eq!(desktop.open.load(Ordering::SeqCst), 0);
    harness.stop().await;
}

#[tokio::test]
async fn leaving_while_a_code_is_renewed_leaves_no_code() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop_with(
        &harness,
        Taps {
            expiry: Some(Duration::from_millis(400)),
            delay: Some(Duration::from_millis(300)),
            ..Taps::default()
        },
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    let id = desktop.sharing.watch(recorder.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    let (first, _) = recorder.code(SOON).await;
    // The code runs out 400 ms after it is shown; its renewal takes 300 ms.
    tokio::time::sleep(Duration::from_millis(550)).await;
    desktop.sharing.unwatch(id);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(desktop.sharing.state().code, CodeView::None);
    assert!(
        readable(&harness, &first).await,
        "only the one made is withdrawn"
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_new_code_with_nobody_watching_makes_none() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop(&harness, None).await;
    desktop.sharing.set_sharing(true).await.unwrap();
    let state = desktop.sharing.new_code().await.unwrap();
    assert_eq!(state.code, CodeView::None);
    harness.stop().await;
}

#[tokio::test]
async fn the_failure_goes_when_the_last_listener_does() {
    let taken = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let harness = Harness::local_only(taken.local_addr().unwrap().port()).await;
    let desktop = desktop(&harness, None).await;
    let id = desktop.sharing.watch(Arc::new(Recorder::default()));
    let state = desktop.sharing.set_sharing(true).await.unwrap();
    assert_eq!(state.failure, Some(SharingFailure::PortInUse));
    desktop.sharing.unwatch(id);
    assert_eq!(desktop.sharing.state().failure, None);
    harness.stop().await;
}

#[tokio::test]
async fn a_use_of_the_code_being_replaced_is_still_named() {
    let harness = Harness::local_only(free_port()).await;
    let desktop = desktop_with(
        &harness,
        Taps {
            expiry: Some(Duration::from_millis(500)),
            delay: Some(Duration::from_millis(400)),
            ..Taps::default()
        },
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    let (link, expires_at) = recorder.code(SOON).await;
    // The code runs out, and the server, which still holds it, takes a use while its
    // replacement is being made.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let wait = (expires_at - now.as_millis() as i64).max(0) as u64 + 100;
    tokio::time::sleep(Duration::from_millis(wait)).await;
    let other = Scratch::new();
    let (tcp, store) = (harness.tcp(), other.path().join("device"));
    let phone = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            None,
        )
        .unwrap()
    })
    .await
    .unwrap();
    phone.pair(link, "Phone".into()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    let calls = recorder.calls();
    assert_eq!(
        calls.iter().filter(|c| *c == "added: Phone").count(),
        1,
        "{calls:?}"
    );
    harness.stop().await;
}
