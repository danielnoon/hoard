//! The sharing view-model of the bundled library, against a real `hoard-server` over its
//! local socket.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_core::api::ClientError;
use hoard_core::http::testing::{At, GatedClient, HANG, RequestGate};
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
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces the sharing state; the deadline above bounds it"
            )]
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

/// The bundled client, as the desktop makes it, behind a [`GatedClient`] the tests hold
/// requests with. It counts the event streams open, fails what a test asks it to, and
/// can make the first code it hands back run out at once.
struct Tap {
    /// Fails the first request to make a code, as a connection that drops does.
    fail_first: std::sync::atomic::AtomicBool,
    inner: Arc<GatedClient>,
    open: Arc<AtomicUsize>,
    /// The `expires_at` written into the first code made, so that it runs out at once.
    expiry: Option<i64>,
    /// The link of every code handed back, in order.
    links: Arc<Mutex<Vec<String>>>,
    /// Fails the first `PUT /api/sharing`, as a connection that drops does.
    fail_change: std::sync::atomic::AtomicBool,
    /// Holds the answer of the first `PUT /api/sharing` here, after the gate's own rules.
    hold_change: Mutex<Option<Arc<RequestGate>>>,
}

/// What a [`Tap`] does besides passing requests on; nothing by default.
#[derive(Default)]
struct Taps {
    expiry: Option<i64>,
    fail_first: bool,
    fail_change: bool,
    hold_change: Option<Arc<RequestGate>>,
}

/// An `expires_at` long past: the code runs out as soon as it is shown.
const PAST: i64 = 1;

#[async_trait::async_trait]
impl HttpClient for Tap {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let makes_code =
            request.method == HttpMethod::Post && request.url.ends_with("/api/me/codes");
        if makes_code && self.fail_first.swap(false, Ordering::SeqCst) {
            return Err(HttpError::Connect {
                detail: "scripted".into(),
            });
        }
        let changes_switch =
            request.method == HttpMethod::Put && request.url.ends_with("/api/sharing");
        if changes_switch && self.fail_change.swap(false, Ordering::SeqCst) {
            return Err(HttpError::Connect {
                detail: "scripted".into(),
            });
        }
        let response = self.inner.send(request, timeout).await;
        let held = changes_switch
            .then(|| self.hold_change.lock().unwrap().take())
            .flatten();
        if let Some(gate) = held {
            gate.pass().await;
        }
        let mut response = response?;
        if makes_code
            && let Ok(mut made) = serde_json::from_slice::<serde_json::Value>(&response.body)
        {
            let mut links = self.links.lock().unwrap();
            if let (true, Some(expiry)) = (links.is_empty(), self.expiry) {
                made["expires_at"] = expiry.into();
                response.body = serde_json::to_vec(&made).unwrap();
                response.head.headers.retain(|h| h.name != "content-length");
            }
            links.push(made["link"].as_str().expect("a link").to_owned());
        }
        Ok(response)
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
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
    /// Holds the bundled client's requests, and logs them.
    gate: Arc<GatedClient>,
    links: Arc<Mutex<Vec<String>>>,
    _dir: Scratch,
}

impl Desktop {
    /// The link of the `n`th code the server made, counting from 0.
    fn link(&self, n: usize) -> String {
        self.link_at(n).expect("the code was made")
    }

    fn link_at(&self, n: usize) -> Option<String> {
        self.links.lock().unwrap().get(n).cloned()
    }

    /// Waits until the streams open number `n`; nothing announces a stream closing.
    async fn open_streams(&self, n: usize) {
        let deadline = tokio::time::Instant::now() + SOON;
        while self.open.load(Ordering::SeqCst) != n {
            assert!(
                tokio::time::Instant::now() < deadline,
                "{} streams open, not {n}",
                self.open.load(Ordering::SeqCst)
            );
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces how many streams are open; SOON bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// A core with `harness` as its bundled library. Made off the runtime's threads, since it
/// reads the server before it returns.
async fn desktop(harness: &Harness, expiry: Option<i64>) -> Desktop {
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
    let gate = GatedClient::new(Arc::new(ReqwestHttpClient::unix_socket(&harness.socket)));
    let links = Arc::new(Mutex::new(Vec::new()));
    let tap = Tap {
        fail_first: std::sync::atomic::AtomicBool::new(taps.fail_first),
        inner: gate.clone(),
        open: open.clone(),
        expiry: taps.expiry,
        links: links.clone(),
        fail_change: std::sync::atomic::AtomicBool::new(taps.fail_change),
        hold_change: Mutex::new(taps.hold_change),
    };
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(Arc::new(tap)),
            None,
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
        gate,
        links,
        _dir: dir,
    }
}

/// Another device, over TCP; its directory lives as long as the second value.
async fn another_device(harness: &Harness) -> (Arc<HoardCore>, Scratch) {
    let other = Scratch::new();
    let (tcp, store) = (harness.tcp(), other.path().join("device"));
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            None,
            None,
        )
        .unwrap()
    })
    .await
    .unwrap();
    (core, other)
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

const SOON: Duration = HANG;

#[tokio::test]
async fn the_switch_and_the_code_follow_each_other() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, None).await;
    let recorder = Arc::new(Recorder::default());
    let id = desktop.sharing.watch(recorder.clone());

    let first = recorder.until("a state", SOON, |_| true).await;
    assert!(!first.on);
    assert_eq!(first.code, CodeView::None);

    let state = desktop.sharing.set_sharing(true).await.unwrap();
    assert!(state.on && !state.changing, "{state:?}");
    // The listener took the port it was given when it opened.
    assert_eq!(state.addresses, [harness.base()]);
    let (link, expires_at) = recorder.code(SOON).await;
    assert!(link.starts_with("hoard://pair?to="), "{link}");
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
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, None).await;
    // The read at the connection has its answer, off, and is held.
    let read = desktop
        .gate
        .hold(HttpMethod::Get, "/api/sharing", At::Answer);
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    read.reached(1).await;

    let state = desktop.sharing.set_sharing(true).await.unwrap();
    assert!(state.on, "{state:?}");
    read.open();

    recorder.code(SOON).await;
    assert!(recorder.last().unwrap().on);
    harness.stop().await;
}

#[tokio::test]
async fn a_read_of_the_switch_a_failed_change_overlapped_is_taken_again() {
    // The switch is on at the server.
    let harness = Harness::start().await;
    let desktop = desktop_with(
        &harness,
        Taps {
            fail_change: true,
            ..Taps::default()
        },
    )
    .await;
    // The read at the connection has its answer, on, and is held.
    let read = desktop
        .gate
        .hold(HttpMethod::Get, "/api/sharing", At::Answer);
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    read.reached(1).await;

    let state = desktop.sharing.set_sharing(false).await.unwrap();
    assert!(
        matches!(state.failure, Some(SharingFailure::Failed { .. })),
        "{state:?}"
    );
    read.open();

    recorder.code(SOON).await;
    assert!(recorder.last().unwrap().on);
    harness.stop().await;
}

#[tokio::test]
async fn a_read_of_the_switch_begun_during_a_change_does_not_undo_it() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, None).await;
    let open = desktop.gate.hold_opens();
    let change = desktop.gate.hold(HttpMethod::Put, "/api/sharing", At::Send);
    let read = desktop
        .gate
        .hold(HttpMethod::Get, "/api/sharing", At::Answer);
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    open.reached(1).await;

    // The change has begun; its request is held before it is sent.
    let sharing = desktop.sharing.clone();
    let changing = tokio::spawn(async move { sharing.set_sharing(true).await });
    change.reached(1).await;
    // The stream connects, and the read it sets off is answered, off, and held.
    open.open();
    read.reached(1).await;

    change.open();
    let state = changing.await.unwrap().unwrap();
    assert!(state.on, "{state:?}");
    read.open();

    recorder.code(SOON).await;
    assert!(recorder.last().unwrap().on);
    harness.stop().await;
}

#[tokio::test]
async fn a_device_using_the_code_is_named_and_the_code_renewed() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, None).await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    let (link, _) = recorder.code(SOON).await;

    let (phone, _dir) = another_device(&harness).await;
    phone.pair(link.clone(), "Phone".into()).await.unwrap();

    // A made code lives minutes: a new one soon after the use comes from the use.
    recorder
        .until(
            "a new code",
            SOON,
            |s| matches!(&s.code, CodeView::Ready { link: now, .. } if *now != link),
        )
        .await;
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
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, Some(PAST)).await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    // The first code ran out as it was made, and may be replaced before the listener
    // sees it: the state to wait for shows a link other than the first.
    recorder
        .until("another code", SOON, |s| {
            matches!(&s.code, CodeView::Ready { link, .. }
                if desktop.link_at(0).is_some_and(|first| *link != first))
        })
        .await;
    // Sentinel: the state with the second code. A device's name is told before the state
    // that follows its use, and the use of a code is what sets off a name; the state
    // that came after the replacement's making is told after any name.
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
    let harness = Harness::local_only(0).await;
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
    let harness = Harness::local_only(0).await;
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

    // `unwatch` with a listener left returns before it starts anything (it takes the
    // listener out and returns, `sharing/mod.rs`), so there is nothing to wait for:
    // nothing asynchronous could withdraw the code after this line. Sentinel for the
    // check anyway: `new_code` runs on the core, and withdraws the shown code itself,
    // so the log must then hold that one withdrawal, and only that one.
    desktop.sharing.unwatch(first);
    assert!(
        readable(&harness, &link).await,
        "one listener still watches"
    );
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);
    assert!(
        !desktop.gate.log().iter().any(|r| r.starts_with("DELETE ")),
        "{:?}",
        desktop.gate.log()
    );
    desktop.sharing.new_code().await.unwrap();
    let withdrawals = |log: Vec<String>| log.iter().filter(|r| r.starts_with("DELETE ")).count();
    assert_eq!(
        withdrawals(desktop.gate.log()),
        1,
        "{:?}",
        desktop.gate.log()
    );
    let second_link = desktop.link(1);

    let withdrawn = desktop.gate.hold(HttpMethod::Delete, "", At::Answer);
    desktop.sharing.unwatch(second);
    withdrawn.reached(1).await;
    assert!(
        !readable(&harness, &second_link).await,
        "the code is withdrawn"
    );
    desktop.open_streams(0).await;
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
        None,
    )
    .unwrap();
    assert!(matches!(core.sharing(), Err(SharingError::NotBundled)));
}

#[tokio::test]
async fn a_code_from_new_code_after_a_failure_is_renewed_at_expiry() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop_with(
        &harness,
        Taps {
            expiry: Some(PAST),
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
    // The code `new_code` makes is the first the server made, so it runs out at once and
    // may be replaced before the state `new_code` returns is read.
    desktop.sharing.new_code().await.unwrap();
    recorder
        .until("another code after expiry", SOON, |s| {
            matches!(&s.code, CodeView::Ready { link, .. }
                if desktop.link_at(0).is_some_and(|first| *link != first))
        })
        .await;
    harness.stop().await;
}

#[tokio::test]
async fn leaving_while_a_code_is_being_made_leaves_no_code() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, None).await;
    let made = desktop
        .gate
        .hold(HttpMethod::Post, "/api/me/codes", At::Send);
    let withdrawn = desktop.gate.hold(HttpMethod::Delete, "", At::Answer);
    let recorder = Arc::new(Recorder::default());
    let id = desktop.sharing.watch(recorder.clone());
    recorder.until("a state", SOON, |_| true).await;
    desktop.sharing.set_sharing(true).await.unwrap();
    // The request to make the code is held before it is sent.
    made.reached(1).await;
    desktop.sharing.unwatch(id);
    made.release();
    // Sentinel: `make_code` withdraws the code it made after it sees nobody watches, and
    // the answer to that withdrawal comes after the code was made and after the state
    // was set to none; the code is gone at the server when it comes.
    withdrawn.reached(1).await;
    withdrawn.open();
    assert_eq!(desktop.sharing.state().code, CodeView::None);
    assert!(!readable(&harness, &desktop.link(0)).await);
    desktop.open_streams(0).await;
    harness.stop().await;
}

#[tokio::test]
async fn leaving_while_a_code_is_renewed_leaves_no_code() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, Some(PAST)).await;
    let made = desktop
        .gate
        .hold(HttpMethod::Post, "/api/me/codes", At::Send);
    let withdrawn = desktop.gate.hold(HttpMethod::Delete, "", At::Answer);
    let recorder = Arc::new(Recorder::default());
    let id = desktop.sharing.watch(recorder.clone());
    // The first code is made at once; it has run out as it is shown, so its renewal is
    // the second request, and it is held.
    made.release();
    desktop.sharing.set_sharing(true).await.unwrap();
    made.reached(2).await;
    desktop.sharing.unwatch(id);
    made.release();
    // Sentinel: as above, the withdrawal of the code the renewal made.
    withdrawn.reached(1).await;
    withdrawn.open();
    assert_eq!(desktop.sharing.state().code, CodeView::None);
    assert!(
        readable(&harness, &desktop.link(0)).await,
        "only the one made is withdrawn"
    );
    assert!(!readable(&harness, &desktop.link(1)).await);
    harness.stop().await;
}

#[tokio::test]
async fn a_new_code_with_nobody_watching_makes_none() {
    let harness = Harness::local_only(0).await;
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
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, Some(PAST)).await;
    let made = desktop
        .gate
        .hold(HttpMethod::Post, "/api/me/codes", At::Send);
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    // The first code runs out as it is made; its renewal, the second request, is held.
    made.release();
    desktop.sharing.set_sharing(true).await.unwrap();
    made.reached(2).await;
    // The use must come after the event stream is subscribed, or its event is never seen:
    // the server subscribes before it answers the head, and an open is counted after it.
    desktop.open_streams(1).await;
    // The server still holds the first code, and takes a use of it while its replacement
    // is being made.
    let (phone, _dir) = another_device(&harness).await;
    phone.pair(desktop.link(0), "Phone".into()).await.unwrap();
    made.open();
    // Sentinel for "named once": a second phone uses the new code. Events are handled one
    // at a time, in the order the server sent them, so the use of the first code is
    // handled, and named or not, before the use of the second.
    recorder
        .until("the new code", SOON, |s| {
            matches!(&s.code, CodeView::Ready { link, .. } if desktop.link_at(1).as_ref() == Some(link))
        })
        .await;
    let (second, _second_dir) = another_device(&harness).await;
    second.pair(desktop.link(1), "Phone2".into()).await.unwrap();
    let deadline = tokio::time::Instant::now() + SOON;
    while !recorder.calls().iter().any(|c| c == "added: Phone2") {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{:?}",
            recorder.calls()
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the recorder was told of the added device; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let calls = recorder.calls();
    let before: Vec<_> = calls
        .iter()
        .take_while(|c| *c != "added: Phone2")
        .filter(|c| *c == "added: Phone")
        .collect();
    assert_eq!(before.len(), 1, "{calls:?}");
    harness.stop().await;
}

/// A listener that fails once it is told of a ready code, as a Kotlin listener that
/// throws.
#[derive(Default)]
struct FailsAtACode {
    told: AtomicUsize,
}

impl SharingListener for FailsAtACode {
    fn on_change(&self, state: SharingState) -> Result<(), ListenerError> {
        self.told.fetch_add(1, Ordering::SeqCst);
        match state.code {
            CodeView::Ready { .. } => Err(ListenerError::Failed {
                detail: "thrown".into(),
            }),
            _ => Ok(()),
        }
    }

    fn on_device_added(&self, _: String) -> Result<(), ListenerError> {
        Ok(())
    }
}

#[tokio::test]
async fn a_last_listener_dropped_for_an_error_stops_the_watching() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, None).await;
    let withdrawn = desktop.gate.hold(HttpMethod::Delete, "", At::Answer);
    let failing = Arc::new(FailsAtACode::default());
    desktop.sharing.watch(failing.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    // The listener throws at the ready code and is dropped: as at the last `unwatch`, the
    // code is withdrawn, the task ends and its share of the stream goes with it.
    withdrawn.reached(1).await;
    withdrawn.open();
    assert!(!readable(&harness, &desktop.link(0)).await);
    desktop.open_streams(0).await;
    assert_eq!(desktop.sharing.state().code, CodeView::None);
    // Nothing more was told to it, nor made.
    let told = failing.told.load(Ordering::SeqCst);
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    recorder.code(SOON).await;
    assert_eq!(failing.told.load(Ordering::SeqCst), told);
    harness.stop().await;
}

/// End to end: a device is named once across an unwatch and a quick watch, the first
/// task's read still out. That the first task does nothing more once its read comes back
/// is checked where its end can be awaited, `sharing::tests::
/// a_watching_task_told_to_stop_does_nothing_more_though_its_read_was_out`: here nothing
/// tells when the first task has ended, since the second holds the same stream.
#[tokio::test]
async fn a_device_is_named_once_across_an_unwatch_and_a_quick_watch() {
    // The switch is on at the server.
    let harness = Harness::start().await;
    let desktop = desktop(&harness, None).await;
    // The first task's read of the switch at the connection has its answer, and is held.
    let read = desktop
        .gate
        .hold(HttpMethod::Get, "/api/sharing", At::Answer);
    let first = desktop.sharing.watch(Arc::new(Recorder::default()));
    read.reached(1).await;
    // Unwatched and watched again at once: the second task's read is held too.
    desktop.sharing.unwatch(first);
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    read.reached(2).await;
    read.open();
    let (link, _) = recorder.code(SOON).await;

    let (phone, _dir) = another_device(&harness).await;
    phone.pair(link.clone(), "Phone".into()).await.unwrap();
    // Sentinel for "named once": a second phone uses the new code; events are handled in
    // the order the server sent them, so the first use was named, or not, before it.
    recorder
        .until(
            "a new code",
            SOON,
            |s| matches!(&s.code, CodeView::Ready { link: now, .. } if *now != link),
        )
        .await;
    let CodeView::Ready { link: second, .. } = recorder.last().unwrap().code else {
        unreachable!()
    };
    let (tablet, _tablet_dir) = another_device(&harness).await;
    tablet.pair(second, "Tablet".into()).await.unwrap();
    let deadline = tokio::time::Instant::now() + SOON;
    while !recorder.calls().iter().any(|c| c == "added: Tablet") {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{:?}",
            recorder.calls()
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the recorder was told of the added device; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let calls = recorder.calls();
    assert_eq!(
        calls.iter().filter(|c| *c == "added: Phone").count(),
        1,
        "{calls:?}"
    );
    harness.stop().await;
}

#[tokio::test]
async fn an_unwatch_during_the_first_read_after_the_connection_leaves_no_code_and_no_task() {
    // The switch is on at the server.
    let harness = Harness::start().await;
    let desktop = desktop(&harness, None).await;
    let read = desktop
        .gate
        .hold(HttpMethod::Get, "/api/sharing", At::Answer);
    let id = desktop.sharing.watch(Arc::new(Recorder::default()));
    read.reached(1).await;
    desktop.sharing.unwatch(id);
    let unwatched = desktop.sharing.state();
    read.open();
    // The task let go its share of the stream: it has ended, and makes nothing after.
    desktop.open_streams(0).await;
    // The read's answer, on, came after the watch was over, and changed nothing.
    assert_eq!(desktop.sharing.state(), unwatched);
    assert!(!unwatched.on);
    assert_eq!(unwatched.code, CodeView::None);
    assert!(
        !desktop.gate.log().iter().any(|r| r == "POST /api/me/codes"),
        "{:?}",
        desktop.gate.log()
    );
    harness.stop().await;
}

#[tokio::test]
async fn of_two_changes_in_flight_the_latest_is_kept_though_answered_first() {
    let harness = Harness::local_only(0).await;
    let first = RequestGate::new();
    let desktop = desktop_with(
        &harness,
        Taps {
            hold_change: Some(first.clone()),
            ..Taps::default()
        },
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    recorder.until("a state", SOON, |_| true).await;

    // The server opens the listener for the first; its answer is held.
    let sharing = desktop.sharing.clone();
    let opening = tokio::spawn(async move { sharing.set_sharing(true).await });
    first.reached(1).await;
    assert!(desktop.sharing.state().changing);
    // The second closes it, and is answered first: it is the latest.
    let state = desktop.sharing.set_sharing(false).await.unwrap();
    assert!(!state.on && !state.changing, "{state:?}");
    // The first's answer, on, comes last and is not kept.
    first.open();
    opening.await.unwrap().unwrap();
    let state = desktop.sharing.state();
    assert!(!state.on && !state.changing, "{state:?}");
    assert_eq!(state.code, CodeView::None);
    assert!(!harness.owner().sharing().await.unwrap().on);
    harness.stop().await;
}

#[tokio::test]
async fn changing_stays_until_the_latest_change_is_answered() {
    let harness = Harness::local_only(0).await;
    let first = RequestGate::new();
    let desktop = desktop_with(
        &harness,
        Taps {
            hold_change: Some(first.clone()),
            ..Taps::default()
        },
    )
    .await;
    // The gate's rule holds every change's answer but the first, which the tap holds.
    let later = desktop
        .gate
        .hold(HttpMethod::Put, "/api/sharing", At::Answer);
    later.release();
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    recorder.until("a state", SOON, |_| true).await;

    let sharing = desktop.sharing.clone();
    let opening = tokio::spawn(async move { sharing.set_sharing(true).await });
    first.reached(1).await;
    let sharing = desktop.sharing.clone();
    let closing = tokio::spawn(async move { sharing.set_sharing(false).await });
    later.reached(2).await;

    // The earlier is answered while the later is in flight: still changing.
    first.open();
    let state = opening.await.unwrap().unwrap();
    assert!(state.changing, "{state:?}");
    assert!(desktop.sharing.state().changing);
    later.open();
    let state = closing.await.unwrap().unwrap();
    assert!(!state.on && !state.changing, "{state:?}");
    recorder
        .until("off, not changing", SOON, |s| !s.on && !s.changing)
        .await;
    harness.stop().await;
}

#[tokio::test]
async fn another_admin_device_turning_sharing_off_is_followed() {
    // The switch is on at the server.
    let harness = Harness::start().await;
    let desktop = desktop(&harness, None).await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    let (link, _) = recorder.code(SOON).await;
    assert!(recorder.last().unwrap().on);

    let invite = harness
        .owner()
        .invite(hoard_api::InviteRequest {
            name: "Ada".into(),
            role: hoard_api::Role::Admin,
        })
        .await
        .unwrap()
        .link;
    let (laptop, _dir) = another_device(&harness).await;
    laptop.pair(invite, "Laptop".into()).await.unwrap();
    let withdrawn = desktop.gate.hold(HttpMethod::Delete, "", At::Answer);
    let turned = laptop
        .active_client()
        .unwrap()
        .change_sharing(false)
        .await
        .unwrap();
    assert!(!turned.on);

    // The server announces the change, and the model reads the switch again: off, and
    // the code dropped with it.
    recorder
        .until("off with no code", SOON, |s| {
            !s.on && s.code == CodeView::None
        })
        .await;
    // The model shows no code first, and withdraws it at the server after.
    withdrawn.reached(1).await;
    withdrawn.open();
    assert!(!readable(&harness, &link).await, "the code is withdrawn");
    harness.stop().await;
}

#[tokio::test]
async fn a_latest_change_dropped_in_flight_does_not_leave_it_changing() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, None).await;
    let recorder = Arc::new(Recorder::default());
    desktop.sharing.watch(recorder.clone());
    recorder.until("a state", SOON, |_| true).await;

    // The server opens the listener; the answer is held, and the call dropped meanwhile,
    // as when its coroutine is cancelled.
    let answer = desktop
        .gate
        .hold(HttpMethod::Put, "/api/sharing", At::Answer);
    let sharing = desktop.sharing.clone();
    let call = tokio::spawn(async move { sharing.set_sharing(true).await });
    answer.reached(1).await;
    assert!(desktop.sharing.state().changing);
    call.abort();

    // No longer changing; the server's announcement of the change has the switch read.
    recorder
        .until("on, not changing", SOON, |s| s.on && !s.changing)
        .await;
    recorder.code(SOON).await;
    harness.stop().await;
}

/// A listener that keeps the states, as a [`Recorder`], and fails when told of a device,
/// as a Kotlin listener that throws.
#[derive(Default)]
struct FailsAtADevice(Recorder);

impl SharingListener for FailsAtADevice {
    fn on_change(&self, state: SharingState) -> Result<(), ListenerError> {
        self.0.on_change(state)
    }

    fn on_device_added(&self, _: String) -> Result<(), ListenerError> {
        Err(ListenerError::Failed {
            detail: "thrown".into(),
        })
    }
}

#[tokio::test]
async fn a_last_listener_failing_at_a_new_device_stops_the_watching() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness, None).await;
    let withdrawn = desktop.gate.hold(HttpMethod::Delete, "", At::Answer);
    let failing = Arc::new(FailsAtADevice::default());
    desktop.sharing.watch(failing.clone());
    desktop.sharing.set_sharing(true).await.unwrap();
    let (link, _) = failing.0.code(SOON).await;

    let (phone, _dir) = another_device(&harness).await;
    phone.pair(link, "Phone".into()).await.unwrap();
    // The listener throws at the device's name and is dropped: as at the last `unwatch`,
    // the code shown is withdrawn, and the task ends with its share of the stream.
    withdrawn.reached(1).await;
    withdrawn.open();
    desktop.open_streams(0).await;
    assert_eq!(desktop.sharing.state().code, CodeView::None);
    harness.stop().await;
}
