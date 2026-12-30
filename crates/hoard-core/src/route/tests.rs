//! The choice of an address and where the token goes, over a fake network of machines.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hoard_api::{API_VERSION, ServerInfo};
use tokio::sync::Notify;

use super::*;
use crate::addresses::is_https;
use crate::api::{ApiClient, ThumbnailSize};
use crate::events::{Connection, EventSettings, EventStream, Gone, Subscription, Update, gone};
use crate::http::testing::{HANG, RequestGate, proof_answer};
use crate::http::{
    HttpError, HttpResponse, HttpResponseHead, OpenResponse, ResponseBody, StreamTimeouts,
};
use crate::libraries::HoardCore;
use crate::listener::ListenerError;
use crate::pairing;
use crate::secrets::{MemorySecretStore, SecretStore};
use crate::shell::{ShellConnection, ShellListener, ShellModel, ShellState};

const A: &str = "http://a.test";
const B: &str = "http://b.test";
const S: &str = "https://s.test";
const ID: &str = "the-library";
const DEVICE: i64 = 3;

fn token() -> DeviceToken {
    DeviceToken::new("ab".repeat(32))
}

/// What is at an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Machine {
    /// The library, which knows this device.
    Ours,
    /// The library, answering every request but a proof's as one from an unknown device.
    OursRefusing,
    /// The library, whose connections fail for every request but a proof's.
    OursDropping,
    /// The library, which falls silent for good at the first request but a proof's.
    OursSilent,
    /// The library, which proves itself after half a second.
    OursSlow,
    /// The library without this device, or a machine that claims to be it.
    Forgot,
    /// The library, answering every request but a proof's with a 403.
    OursForbidding,
    /// A machine whose request makes the platform's client panic.
    Breaks,
    /// Another library.
    Other,
    /// Something that is no Hoard: it answers 401 to everything but a proof, and 403 to a
    /// stream.
    Stranger,
    /// Nothing: the connection is refused.
    Nobody,
    /// A machine that takes the connection and says nothing.
    Silent,
}
use Machine::*;

/// A network of machines, one at each address. It keeps every request, and every token
/// sent to an address that has not passed since the last choice began.
#[derive(Default)]
struct Net {
    machines: Mutex<HashMap<String, Machine>>,
    /// `address path` of each request.
    log: Mutex<Vec<String>>,
    challenges: Mutex<Vec<String>>,
    /// The addresses asked at the current choice, and those of them that passed.
    asked: Mutex<HashSet<String>>,
    passed: Mutex<HashSet<String>>,
    leaks: Mutex<Vec<String>>,
    opened: AtomicUsize,
    /// Holds the answers that open a stream, when there is one.
    opening: Mutex<Option<Arc<RequestGate>>>,
    /// The streams the core let go of.
    closed: Arc<AtomicUsize>,
    /// Ends the bodies open by the idle limit.
    idle: Arc<Notify>,
}

impl Net {
    fn new(machines: &[(&str, Machine)]) -> Arc<Net> {
        let net = Arc::new(Net::default());
        for (address, machine) in machines {
            net.put(address, *machine);
        }
        net
    }

    fn put(&self, address: &str, machine: Machine) {
        self.machines
            .lock()
            .unwrap()
            .insert(address.to_owned(), machine);
    }

    /// The requests since the last call, each as `address path`.
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.log.lock().unwrap())
    }

    /// The device is on another network: no address has passed there.
    fn moved(&self) {
        self.passed.lock().unwrap().clear();
        self.asked.lock().unwrap().clear();
    }

    /// The addresses given requests other than a choice's since the last [`Net::take`].
    fn sent(&self) -> Vec<String> {
        self.take()
            .into_iter()
            .filter(|line| !line.ends_with("/api/prove") && !line.ends_with("/api/server-info"))
            .map(|line| line.split(' ').next().unwrap().to_owned())
            .collect()
    }

    /// Records `request` and gives the machine it goes to, the address and the path.
    fn receive(&self, request: &HttpRequest) -> (Machine, String, String) {
        let at = request.url.find("/api/").expect("a path of the API");
        let (address, path) = request.url.split_at(at);
        self.log.lock().unwrap().push(format!("{address} {path}"));
        let machine = self.machines.lock().unwrap()[address];
        let asks = path == "/api/prove" || path == "/api/server-info" && is_https(address);
        let mut passed = self.passed.lock().unwrap();
        if asks {
            let mut asked = self.asked.lock().unwrap();
            // Each choice asks an address once: this is another choice.
            if !asked.insert(address.to_owned()) {
                asked.clear();
                asked.insert(address.to_owned());
                passed.clear();
            }
        }
        let has_token = request.headers.iter().any(|h| h.name == "authorization");
        if has_token && (asks || !passed.contains(address)) {
            self.leaks
                .lock()
                .unwrap()
                .push(format!("{} {address}{path}", request.method.as_str()));
        }
        (machine, address.to_owned(), path.to_owned())
    }

    fn pass(&self, address: String) {
        self.passed.lock().unwrap().insert(address);
    }
}

fn answer(status: u16, body: impl Into<Vec<u8>>) -> Result<HttpResponse, HttpError> {
    Ok(HttpResponse {
        head: HttpResponseHead {
            status,
            headers: Vec::new(),
        },
        body: body.into(),
    })
}

fn refused() -> HttpError {
    HttpError::Connect {
        detail: "refused".into(),
    }
}

async fn after(wait: Duration) {
    #[allow(
        clippy::disallowed_methods,
        reason = "a machine that takes its time, or a step between, on the paused clock"
    )]
    tokio::time::sleep(wait).await;
}

async fn out_of_time<T>(limit: Duration) -> Result<T, HttpError> {
    after(limit).await;
    Err(HttpError::Timeout {
        detail: "silence".into(),
    })
}

#[async_trait::async_trait]
impl HttpClient for Net {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let (machine, address, path) = self.receive(&request);
        match machine {
            Nobody => return Err(refused()),
            Silent => return out_of_time(timeout).await,
            Breaks => panic!("the platform's client broke"),
            _ => {}
        }
        if path == "/api/server-info" {
            let ours = !matches!(machine, Other);
            if ours {
                self.pass(address);
            }
            let info = ServerInfo {
                api_version: API_VERSION,
                server_version: "1".into(),
                library_name: "lounge".into(),
                library_id: if ours { ID } else { "another" }.into(),
            };
            return answer(200, serde_json::to_string(&info).unwrap());
        }
        if path == "/api/prove" {
            let asked: hoard_api::ProveRequest = serde_json::from_slice(&request.body).unwrap();
            assert_eq!(asked.device, DEVICE);
            self.challenges.lock().unwrap().push(asked.challenge);
            let (token, id) = match machine {
                Stranger => return answer(404, "not here"),
                Forgot => ("cd".repeat(32), ID),
                Other => ("cd".repeat(32), "another"),
                _ => (token().as_str().to_owned(), ID),
            };
            if machine == OursSlow {
                after(Duration::from_millis(500)).await;
            }
            if token == self::token().as_str() {
                self.pass(address);
            }
            return answer(200, proof_answer(token, id.to_owned(), request.body));
        }
        match machine {
            Ours | OursSlow => answer(204, ""),
            OursDropping => Err(refused()),
            OursForbidding => answer(403, r#"{"code":"forbidden","message":"no"}"#),
            OursSilent => {
                self.put(&address, Silent);
                out_of_time(timeout).await
            }
            _ => answer(401, r#"{"code":"unauthenticated","message":"who?"}"#),
        }
    }

    async fn open(
        &self,
        request: HttpRequest,
        _: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        let (machine, ..) = self.receive(&request);
        match machine {
            Nobody | OursDropping => Err(refused()),
            OursForbidding | Stranger => Ok(OpenResponse {
                head: HttpResponseHead {
                    status: 403,
                    headers: Vec::new(),
                },
                body: Arc::new(Empty),
            }),
            Ours => {
                let gate = self.opening.lock().unwrap().clone();
                if let Some(gate) = gate {
                    gate.pass().await;
                }
                self.opened.fetch_add(1, Ordering::SeqCst);
                Ok(OpenResponse {
                    head: HttpResponseHead {
                        status: 200,
                        headers: vec![HttpHeader::new("content-type", "text/event-stream")],
                    },
                    body: Arc::new(Quiet(self.idle.clone(), self.closed.clone())),
                })
            }
            other => panic!("no stream is asked of {other:?} here"),
        }
    }
}

/// A stream with nothing to say, until its idle limit.
struct Quiet(Arc<Notify>, Arc<AtomicUsize>);

#[async_trait::async_trait]
impl ResponseBody for Quiet {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        self.0.notified().await;
        Err(HttpError::Timeout {
            detail: "idle".into(),
        })
    }

    fn release(&self) {
        self.1.fetch_add(1, Ordering::SeqCst);
    }
}

/// The body of a refusal that says nothing.
struct Empty;

#[async_trait::async_trait]
impl ResponseBody for Empty {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        Ok(None)
    }

    fn release(&self) {}
}

/// The name [`HoldsBack`] panics for, whatever it is asked.
const BROKEN: &str = "broken";

/// Holds back the address it names.
struct HoldsBack(&'static str);

#[async_trait::async_trait]
impl AddressGate for HoldsBack {
    async fn may_ask(&self, address: String) -> Result<bool, ListenerError> {
        assert_ne!(self.0, BROKEN, "the gate broke");
        Ok(address != self.0)
    }
}

struct Setup {
    net: Arc<Net>,
    core: Arc<Core>,
    route: Arc<Route>,
    client: ApiClient,
}

/// A core paired with the library at the two addresses, by the files a device keeps.
fn paired_core(core: Core, net: &Arc<Net>, name: &str) -> Arc<HoardCore> {
    let dir = std::env::temp_dir().join(format!("hoard-route-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = serde_json::json!({"version": 2, "active": ID, "libraries": [{
        "library_id": ID, "addresses": [A, B], "name": "lounge", "user_name": "ann",
        "device_name": "Phone", "device_id": DEVICE, "role": "admin"
    }]});
    std::fs::write(dir.join("libraries.json"), file.to_string()).unwrap();
    let secrets = MemorySecretStore::new();
    secrets
        .set(pairing::token_key(ID), token().as_str().to_owned())
        .unwrap();
    let dir = dir.to_string_lossy().into_owned();
    HoardCore::with_core(core, net.clone(), Arc::new(secrets), dir, None, None).unwrap()
}

fn with(core: Core, machines: &[(&str, Machine)], id: Option<&str>, held: &'static str) -> Setup {
    let net = Net::new(machines);
    let core = Arc::new(core);
    let addresses: Vec<String> = machines.iter().map(|(a, _)| (*a).to_owned()).collect();
    let last = addresses[0].clone();
    let route = Route::new(
        core.clone(),
        net.clone(),
        Some(Arc::new(HoldsBack(held))),
        Paired {
            library_id: id.map(str::to_owned),
            device_id: DEVICE,
            token: token(),
        },
        (addresses, last),
        |_| {},
    );
    Setup {
        client: ApiClient::routed(net.clone(), route.clone()),
        net,
        core,
        route,
    }
}

/// On the paused clock, with the library's ID kept and no address held back.
fn setup(machines: &[(&str, Machine)]) -> Setup {
    with(Core::paused(), machines, Some(ID), "")
}

/// Every test over a `Setup` ends with no token gone astray.
impl Drop for Setup {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_eq!(*self.net.leaks.lock().unwrap(), Vec::<String>::new());
        }
    }
}

impl Setup {
    fn network_changed(&self) {
        self.net.moved();
        self.route.network_changed();
    }

    /// The address that passed at the choice `epoch`.
    async fn chosen(&self, epoch: u64) -> String {
        let mut chosen = self.route.watch();
        let passed = |chosen: &Option<Passed>| chosen.as_ref().is_some_and(|c| c.epoch == epoch);
        let chosen = tokio::time::timeout(HANG, chosen.wait_for(passed)).await;
        let chosen = chosen.expect("a choice ends").unwrap();
        chosen.as_ref().unwrap().address.clone()
    }

    /// Makes one request, on the core's clock.
    async fn call(&self) -> Result<(), ClientError> {
        let client = self.client.clone();
        self.core
            .run(async move { client.revoke_my_device(DEVICE).await })
            .await
            .unwrap()
    }

    fn media(&self) -> HttpRequest {
        media(&self.client)
    }
}

fn media(client: &ApiClient) -> HttpRequest {
    client.thumbnail_request(
        hoard_api::ItemId::new_v7(1, [7; 10]),
        &format!("b3:{}", "0".repeat(64)),
        ThumbnailSize::Small,
    )
}

fn is_401(result: &Result<(), ClientError>) -> bool {
    matches!(result, Err(ClientError::Refused { status: 401, .. }))
}

fn no_answer(result: &Result<(), ClientError>) -> bool {
    matches!(result, Err(ClientError::NoAnswer { .. }))
}

fn has_token(request: &HttpRequest) -> bool {
    let expected = format!("Bearer {}", token().as_str());
    request
        .headers
        .contains(&HttpHeader::new("authorization", expected))
}

#[tokio::test]
async fn many_requests_at_once_make_one_choice_and_no_challenge_is_used_twice() {
    let s = setup(&[(A, OursSlow), (B, Ours)]);
    let calls: Vec<_> = (0..20)
        .map(|_| {
            let client = s.client.clone();
            s.core
                .run(async move { client.revoke_my_device(DEVICE).await })
        })
        .collect();
    for call in calls {
        call.await.unwrap().unwrap();
    }
    let log = s.net.take();
    let asked = log.iter().filter(|l| l.ends_with("/api/prove")).count();
    assert_eq!(asked, 2, "{log:?}");
    // The first listed is preferred, though it passed later.
    let at_a = log.iter().filter(|l| l.starts_with(A)).count();
    assert_eq!(at_a, 21, "{log:?}");

    s.network_changed();
    s.call().await.unwrap();
    let challenges = s.net.challenges.lock().unwrap().clone();
    assert_eq!(challenges.len(), 4);
    assert!(challenges.iter().all(|c| c.len() == 64), "{challenges:?}");
    let distinct: HashSet<_> = challenges.iter().collect();
    assert_eq!(distinct.len(), 4);
}

#[tokio::test]
async fn a_choice_under_way_when_the_network_changes_is_made_again() {
    let s = setup(&[(A, OursSlow), (B, Nobody)]);
    let (net, route) = (s.net.clone(), s.route.clone());
    let changed = s.core.run(async move {
        // Once the first address has been asked. A task that yields keeps the paused
        // clock from moving on, so the address has not answered yet.
        let deadline = std::time::Instant::now() + HANG;
        while net.challenges.lock().unwrap().is_empty() {
            assert!(std::time::Instant::now() < deadline, "no address was asked");
            tokio::task::yield_now().await;
        }
        // The address asked is another machine's on this network.
        net.put(A, Other);
        net.put(B, Ours);
        net.moved();
        route.network_changed();
    });
    let (result, changed) = tokio::join!(s.call(), changed);
    changed.unwrap();
    result.unwrap();
    assert_eq!(s.net.sent(), [B]);
    assert_eq!(s.route.peek().unwrap().epoch, 2);
}

#[tokio::test]
async fn a_change_of_network_asks_nothing_of_a_library_not_used_yet() {
    let s = setup(&[(A, Ours)]);
    s.network_changed();
    assert_eq!(s.route.peek(), None);
    s.call().await.unwrap();
    assert_eq!(s.route.peek().unwrap().epoch, 1);
}

#[tokio::test]
async fn a_request_that_cannot_connect_is_sent_once_more_where_the_library_is_found() {
    let s = setup(&[(A, Ours), (B, Ours)]);
    s.call().await.unwrap();
    s.net.put(A, Nobody);
    s.call().await.unwrap();
    assert_eq!(s.net.sent(), [A, A, B]);

    // Once only.
    s.net.put(B, OursDropping);
    let result = s.call().await;
    assert!(
        matches!(result, Err(ClientError::Http(HttpError::Connect { .. }))),
        "{result:?}"
    );
    assert_eq!(s.net.sent(), [B, B]);

    // Nothing is sent when no address passes, and each request chooses again.
    s.net.put(B, Nobody);
    s.call().await.unwrap_err();
    s.net.take();
    match s.call().await {
        Err(ClientError::NoAnswer {
            asked, held_back, ..
        }) => {
            assert_eq!(asked, [A, B]);
            assert_eq!(held_back, [""; 0]);
        }
        other => panic!("{other:?}"),
    }
    let mut log = s.net.take();
    log.sort();
    assert_eq!(log, [format!("{A} /api/prove"), format!("{B} /api/prove")]);
}

#[tokio::test]
async fn a_request_that_runs_out_of_time_is_not_sent_again() {
    let s = setup(&[(A, OursSilent), (B, Ours)]);
    let result = s.call().await;
    assert!(
        matches!(result, Err(ClientError::Http(HttpError::Timeout { .. }))),
        "{result:?}"
    );
    assert_eq!(s.net.sent(), [A]);
    // It has an address chosen again all the same.
    s.call().await.unwrap();
    assert_eq!(s.net.sent(), [B]);
}

#[tokio::test]
async fn a_401_over_plain_http_is_believed_only_from_an_address_that_just_passed() {
    let s = setup(&[(A, OursRefusing), (B, Nobody)]);
    let result = s.call().await;
    assert!(is_401(&result), "{result:?}");
    assert_eq!(s.net.sent(), [A, A]);
    assert!(s.route.peek().is_some());

    // Another machine has the address now, and the library is at the other.
    let s = setup(&[(A, Ours), (B, Ours)]);
    s.call().await.unwrap();
    s.net.put(A, Stranger);
    s.call().await.unwrap();
    assert_eq!(s.net.sent(), [A, A, B]);

    // And the library is nowhere.
    s.net.put(B, Stranger);
    let result = s.call().await;
    assert!(no_answer(&result), "{result:?}");
    assert_eq!(s.net.sent(), [B]);

    // The library removed the device.
    let s = setup(&[(A, Ours), (B, Nobody)]);
    s.call().await.unwrap();
    s.net.put(A, Forgot);
    let result = s.call().await;
    assert!(is_401(&result), "{result:?}");
    assert_eq!(s.net.sent(), [A, A]);
}

#[tokio::test]
async fn a_401_over_https_is_believed_at_once() {
    let s = setup(&[(S, OursRefusing)]);
    let result = s.call().await;
    assert!(is_401(&result), "{result:?}");
    assert_eq!(
        s.net.take(),
        ["/api/server-info", "/api/devices/3"].map(|path| format!("{S} {path}"))
    );
    assert_eq!(s.route.peek().unwrap().epoch, 1);
}

#[tokio::test]
async fn an_https_address_passes_on_the_librarys_id_or_on_any_when_none_is_kept() {
    setup(&[(S, Ours)]).call().await.unwrap();
    let result = setup(&[(S, Other)]).call().await;
    assert!(no_answer(&result), "{result:?}");
    let s = with(Core::paused(), &[(S, Other)], None, "");
    let route = s.route.clone();
    let passed = s.core.run(async move { route.current().await }).await;
    assert_eq!(passed.unwrap().unwrap().address, S);
}

#[tokio::test]
async fn a_device_is_removed_only_when_all_were_asked_and_the_library_itself_says_so() {
    // The other address is out of time, refuses, is another's: all have been asked.
    for other in [Silent, Nobody, Other, Stranger] {
        let s = setup(&[(A, Forgot), (B, other)]);
        let result = s.call().await;
        assert!(is_401(&result), "{other:?}: {result:?}");
        assert_eq!(s.net.sent(), [""; 0]);
    }
    // One was held back.
    let s = with(Core::paused(), &[(A, Forgot), (B, Ours)], Some(ID), B);
    match s.call().await {
        Err(ClientError::NoAnswer {
            asked, held_back, ..
        }) => {
            assert_eq!(asked, [A]);
            assert_eq!(held_back, [B]);
        }
        other => panic!("{other:?}"),
    }
    // No ID was kept to tell the library by.
    let s = with(Core::paused(), &[(A, Forgot)], None, "");
    let result = s.call().await;
    assert!(no_answer(&result), "{result:?}");
    // The library is not among those that answered.
    for machine in [Other, Stranger, Nobody, Silent] {
        let s = setup(&[(A, machine)]);
        let result = s.call().await;
        assert!(no_answer(&result), "{machine:?}: {result:?}");
        assert_eq!(s.net.sent(), [""; 0]);
    }
    // One that passes settles it, whatever another says.
    let s = setup(&[(A, Forgot), (B, Ours)]);
    s.call().await.unwrap();
    assert_eq!(s.net.sent(), [B]);
}

#[tokio::test]
async fn a_media_request_carries_the_token_only_for_the_address_in_use() {
    let s = setup(&[(A, Ours), (B, Ours)]);
    let mut request = s.media();
    assert!(request.url.starts_with(&format!("{A}/api/items/")));
    assert!(!has_token(&request));
    // Nothing is in use yet to give it.
    assert!(!s.client.readdress(&mut request));

    s.net.put(A, Nobody);
    s.call().await.unwrap();
    assert!(s.client.readdress(&mut request));
    assert_eq!(request, s.media());
    assert!(request.url.starts_with(&format!("{B}/api/items/")));
    assert!(has_token(&request));
    assert!(!s.client.readdress(&mut request));

    s.net.put(B, Nobody);
    s.call().await.unwrap_err();
    let request = s.media();
    assert!(request.url.starts_with(&format!("{B}/api/items/")));
    assert!(!has_token(&request));
}

#[tokio::test]
async fn a_held_media_request_loses_the_token_while_no_address_is_in_use() {
    let s = setup(&[(A, Ours), (B, Nobody)]);
    s.call().await.unwrap();
    let mut held = s.media();
    assert!(has_token(&held));

    // Its holder is told as the choice begins, before anything has answered: nothing else
    // runs on the core's one thread meanwhile.
    let (net, route) = (s.net.clone(), s.route.clone());
    let told = s.core.run(async move {
        let mut chosen = route.watch();
        chosen.borrow_and_update();
        net.put(A, Nobody);
        net.moved();
        route.network_changed();
        chosen.has_changed().unwrap() && chosen.borrow().is_none()
    });
    assert!(told.await.unwrap());
    // Nor does it get the token back when the choice fails.
    s.call().await.unwrap_err();
    let url = held.url.clone();
    assert!(s.client.readdress(&mut held));
    assert!(!has_token(&held));
    assert_eq!(held.url, url);
    assert!(!s.client.readdress(&mut held));

    s.net.put(B, Ours);
    s.call().await.unwrap();
    assert!(s.client.readdress(&mut held));
    assert_eq!(held, s.media());
    assert!(has_token(&held) && held.url.starts_with(B));
}

#[tokio::test]
async fn a_401_the_app_got_is_heeded_only_when_the_address_passed_a_while_ago() {
    let net = Net::new(&[(A, Ours), (B, Ours)]);
    let core = paired_core(Core::paused(), &net, "late-401");
    let seen = net.clone();
    let runtime = core.parts().0;
    let work = runtime.run(async move {
        let client = core.active_client().unwrap();
        client.revoke_my_device(DEVICE).await.unwrap();
        seen.put(A, Stranger);
        let refused = |address: &str| core.answered(format!("{address}/api/items/1"), 401);
        // The token is on a request exactly while an address is in use.
        let in_use = || has_token(&media(&client));

        // The answer to a request made without a token, while the address was chosen.
        refused(A);
        assert!(in_use());
        after(Duration::from_secs(9)).await;
        refused(A);
        assert!(in_use());
        after(Duration::from_secs(2)).await;
        // One from elsewhere says nothing of the address in use.
        refused(B);
        assert!(in_use());
        refused(A);
        assert!(!in_use());
        client.revoke_my_device(DEVICE).await.unwrap();
    });
    work.await.unwrap();
    assert_eq!(net.sent(), [A, B]);
    assert_eq!(*net.leaks.lock().unwrap(), Vec::<String>::new());
}

#[tokio::test]
async fn a_choice_that_panics_fails_and_the_next_is_made() {
    let s = setup(&[(A, Breaks)]);
    for _ in 0..2 {
        let result = tokio::time::timeout(HANG, s.call())
            .await
            .expect("the caller is told");
        assert!(
            matches!(result, Err(ClientError::Internal { .. })),
            "{result:?}"
        );
    }
    s.net.put(A, Ours);
    s.call().await.unwrap();

    let s = with(Core::paused(), &[(A, Ours)], Some(ID), BROKEN);
    let result = tokio::time::timeout(HANG, s.call())
        .await
        .expect("the caller is told");
    assert!(
        matches!(result, Err(ClientError::Internal { .. })),
        "{result:?}"
    );
}

/// Waits a real hour between attempts: only what ends a wait lets a test go on.
const HOUR: EventSettings = EventSettings {
    first_wait: Duration::from_secs(3600),
    longest_wait: Duration::from_secs(3600),
};

/// The connection states up to the first that `last` accepts.
async fn states(updates: &mut Subscription, last: impl Fn(&Connection) -> bool) -> Vec<Connection> {
    let mut seen = Vec::new();
    loop {
        let update = tokio::time::timeout(HANG, updates.next())
            .await
            .unwrap_or_else(|_| panic!("no further state; seen {seen:?}"))
            .expect("the stream has not ended");
        if let Update::Connection(connection) = update {
            seen.push(connection);
            if last(seen.last().unwrap()) {
                return seen;
            }
        }
    }
}

fn is_connected(connection: &Connection) -> bool {
    *connection == Connection::Connected
}

fn streaming(machines: &[(&str, Machine)]) -> (Setup, EventStream, Subscription) {
    let s = with(Core::new().unwrap(), machines, Some(ID), "");
    let events = EventStream::start_with(&s.core, s.client.clone(), HOUR);
    let updates = events.subscribe();
    (s, events, updates)
}

#[tokio::test]
async fn a_change_of_network_has_a_waiting_stream_tried_at_once() {
    let (s, events, mut updates) = streaming(&[(A, Nobody)]);
    states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
    s.net.put(A, Ours);
    s.network_changed();
    states(&mut updates, is_connected).await;
    assert_eq!(s.net.sent(), [A]);
    drop(events);
}

#[tokio::test]
async fn a_stream_moves_to_another_address_and_stays_open_at_the_same() {
    let (s, events, mut updates) = streaming(&[(A, Ours), (B, Ours)]);
    states(&mut updates, is_connected).await;

    // The same is chosen: the stream is left alone. That it was is known by the move after
    // it, which finds a single stream opened before.
    s.network_changed();
    assert_eq!(s.chosen(2).await, A);

    s.net.put(A, Nobody);
    s.network_changed();
    // Without being told that it is tried again.
    assert_eq!(
        states(&mut updates, is_connected).await,
        [Connection::Connected]
    );
    assert_eq!(s.net.sent(), [A, B]);
    assert_eq!(s.net.opened.load(Ordering::SeqCst), 2);
    drop(events);
}

#[tokio::test]
async fn a_stream_that_falls_silent_has_an_address_chosen_again() {
    let (s, events, mut updates) = streaming(&[(A, Ours), (B, Ours)]);
    states(&mut updates, is_connected).await;
    s.net.put(A, Nobody);
    s.net.idle.notify_one();
    states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
    assert_eq!(s.chosen(2).await, B);
    drop(events);
}

#[tokio::test]
async fn an_unpaired_stream_waits_for_the_network_and_its_subscribers_stay() {
    let (s, events, mut updates) = streaming(&[(A, Forgot)]);
    let seen = states(&mut updates, |c| matches!(c, Connection::Unpaired { .. })).await;
    assert!(
        !seen
            .iter()
            .any(|c| matches!(c, Connection::Retrying { .. })),
        "{seen:?}"
    );
    s.net.put(A, Ours);
    s.network_changed();
    states(&mut updates, is_connected).await;
    assert_eq!(s.net.sent(), [A]);
    drop(events);
}

#[tokio::test]
async fn an_answer_from_elsewhere_hurries_the_stream_and_is_not_shown() {
    let (s, events, mut updates) = streaming(&[(A, Nobody)]);
    states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
    s.net.put(A, Ours);
    events.answered(false);
    assert_eq!(
        states(&mut updates, is_connected).await,
        [Connection::Connected]
    );
}

#[tokio::test]
async fn a_stream_refused_by_another_machine_is_tried_where_the_library_is() {
    let s = with(Core::new().unwrap(), &[(A, Ours), (B, Ours)], Some(ID), "");
    s.call().await.unwrap();
    s.net.put(A, Stranger);
    let events = EventStream::start_with(&s.core, s.client.clone(), HOUR);
    let mut updates = events.subscribe();
    let seen = states(&mut updates, |c| {
        matches!(c, Connection::Connected | Connection::Retrying { .. })
    })
    .await;
    assert_eq!(seen.last(), Some(&Connection::Connected), "{seen:?}");
    assert_eq!(s.net.sent(), [A, A, B]);
}

/// The addresses held back when the stream was closed or not opened because no address
/// passed; `None` for any other state.
fn none_passed_held(connection: &Connection) -> Option<&[String]> {
    match connection {
        Connection::Retrying {
            error: ClientError::NoAnswer { held_back, .. },
            ..
        } => Some(held_back),
        _ => None,
    }
}

#[tokio::test]
async fn a_stream_is_closed_when_no_address_passes_and_opened_when_one_does() {
    let s = with(Core::new().unwrap(), &[(A, Ours), (B, Ours)], Some(ID), B);
    let events = EventStream::start_with(&s.core, s.client.clone(), HOUR);
    let mut updates = events.subscribe();
    states(&mut updates, is_connected).await;
    assert_eq!(s.net.closed.load(Ordering::SeqCst), 0);

    // As for a request that did not connect.
    s.net.put(A, Nobody);
    s.route.doubt(1);
    let seen = states(&mut updates, |_| true).await;
    assert_eq!(
        none_passed_held(&seen[0]),
        Some(&[B.to_owned()][..]),
        "{seen:?}"
    );
    assert_eq!(s.net.closed.load(Ordering::SeqCst), 1);

    s.net.put(A, Ours);
    s.network_changed();
    states(&mut updates, is_connected).await;
}

#[tokio::test]
async fn a_stream_that_opens_after_no_address_passed_is_never_shown_as_connected() {
    let s = with(Core::new().unwrap(), &[(A, Ours)], Some(ID), "");
    let gate = RequestGate::new();
    *s.net.opening.lock().unwrap() = Some(gate.clone());
    let events = EventStream::start_with(&s.core, s.client.clone(), HOUR);
    let mut updates = events.subscribe();
    gate.reached(1).await;
    // The library has taken the stream; before the core hears of it, a choice fails.
    s.net.put(A, Nobody);
    s.route.doubt(1);
    s.call().await.unwrap_err();
    gate.open();
    let seen = states(&mut updates, |c| *c != Connection::Connecting).await;
    assert!(none_passed_held(seen.last().unwrap()).is_some(), "{seen:?}");
    assert_eq!(s.net.closed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_answer_hurries_a_stream_no_address_passed_for_though_the_last_wait_was_cut_short() {
    let s = with(Core::new().unwrap(), &[(A, Nobody)], Some(ID), "");
    let settings = EventSettings {
        first_wait: Duration::from_millis(10),
        longest_wait: Duration::from_secs(3600),
    };
    let events = EventStream::start_with(&s.core, s.client.clone(), settings);
    let mut updates = events.subscribe();
    // The waits double until one that runs on would outlast the test.
    loop {
        let seen = states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
        if matches!(seen.last(), Some(Connection::Retrying { next_attempt_in, .. })
            if *next_attempt_in > HANG * 2)
        {
            break;
        }
        events.retry_now();
    }
    // An answer cuts the wait short, and the stream opens.
    s.net.put(A, Ours);
    events.answered(true);
    states(&mut updates, is_connected).await;

    s.net.put(A, Nobody);
    s.route.doubt(s.route.peek().unwrap().epoch);
    states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
    // The server dropped nothing: an answer hurries the next attempt again.
    s.net.put(A, Ours);
    events.answered(true);
    states(&mut updates, is_connected).await;
}

#[tokio::test]
async fn a_failed_choice_is_seen_however_late_and_an_earlier_one_never() {
    let s = with(Core::new().unwrap(), &[(A, Nobody)], Some(ID), "");
    s.call().await.unwrap_err();
    let passed = |epoch| Passed {
        address: A.to_owned(),
        epoch,
    };
    // The failure is of the choice 1. A stream opened before it learns of it at once.
    let first = gone(&s.client, Some(&passed(0))).await;
    assert!(
        matches!(&first, Gone::NoAddress(ClientError::NoAnswer { .. })),
        "{first:?}"
    );
    // One opened after it learns of the next, not of it.
    let late = passed(1);
    let mut waiting = std::pin::pin!(gone(&s.client, Some(&late)));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(waiting.as_mut().poll(&mut context).is_pending());
    s.call().await.unwrap_err();
    assert!(waiting.as_mut().poll(&mut context).is_ready());
}

#[tokio::test]
async fn an_open_stream_is_unpaired_when_a_choice_finds_the_device_removed() {
    let (s, _events, mut updates) = streaming(&[(A, Ours), (B, Nobody)]);
    states(&mut updates, is_connected).await;
    s.net.put(A, Forgot);
    s.route.doubt(1);
    let seen = states(&mut updates, |_| true).await;
    assert!(matches!(seen[0], Connection::Unpaired { .. }), "{seen:?}");
    assert_eq!(s.net.closed.load(Ordering::SeqCst), 1);

    s.net.put(A, Ours);
    s.network_changed();
    states(&mut updates, is_connected).await;
}

#[tokio::test]
async fn a_change_of_network_starts_the_backoff_over() {
    let s = with(Core::new().unwrap(), &[(A, Nobody)], Some(ID), "");
    let settings = EventSettings {
        first_wait: Duration::from_secs(600),
        longest_wait: Duration::from_secs(3600),
    };
    let events = EventStream::start_with(&s.core, s.client.clone(), settings);
    let mut updates = events.subscribe();
    let mut minutes = Vec::new();
    for attempt in 0..5 {
        match attempt {
            0 => {}
            3 => s.network_changed(),
            _ => events.retry_now(),
        }
        let seen = states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
        let Some(Connection::Retrying {
            next_attempt_in, ..
        }) = seen.last()
        else {
            unreachable!()
        };
        // Each wait is within 20 % of 10, 20 or 40 minutes.
        minutes.push(match next_attempt_in.as_secs() / 60 {
            8..=12 => 10,
            16..=24 => 20,
            32..=48 => 40,
            other => other,
        });
    }
    assert_eq!(minutes, [10, 20, 40, 10, 20]);
}

/// Whether the stream was refused with a 403 and waits to be tried again.
fn is_forbidden(connection: &Connection) -> bool {
    matches!(
        connection,
        Connection::Retrying {
            error: ClientError::Refused { status: 403, .. },
            ..
        }
    )
}

#[tokio::test]
async fn a_refused_stream_has_one_choice_made_until_it_has_opened() {
    let (s, events, mut updates) = streaming(&[(A, OursForbidding)]);
    // Tried at once where the library was chosen again, without being shown as refused.
    let seen = states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(is_forbidden(&seen[1]), "{seen:?}");
    assert_eq!(s.net.sent(), [A, A]);
    assert_eq!(s.route.peek().unwrap().epoch, 2);

    // Refused again: it waits, and no other choice is made.
    events.retry_now();
    let seen = states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
    assert!(is_forbidden(&seen[0]), "{seen:?}");
    assert_eq!(s.net.sent(), [A]);
    assert_eq!(s.route.peek().unwrap().epoch, 2);

    s.net.put(A, Ours);
    events.retry_now();
    states(&mut updates, is_connected).await;
    assert_eq!(s.route.peek().unwrap().epoch, 2);

    // It has opened, so the next refusal is doubted once more. The silence that ends the
    // stream has a choice made too.
    s.net.put(A, OursForbidding);
    s.net.idle.notify_one();
    states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
    events.retry_now();
    states(&mut updates, is_forbidden).await;
    assert_eq!(s.route.peek().unwrap().epoch, 4);
}

#[tokio::test]
async fn a_refusal_over_https_is_believed_and_a_change_of_network_ends_its_wait() {
    let (s, _events, mut updates) = streaming(&[(S, OursForbidding)]);
    states(&mut updates, is_forbidden).await;
    assert_eq!(s.net.sent(), [S]);
    assert_eq!(s.route.peek().unwrap().epoch, 1);
    s.net.put(S, Ours);
    s.network_changed();
    states(&mut updates, is_connected).await;
}

/// Keeps every state of a shell.
#[derive(Default)]
struct Shells(Mutex<Vec<ShellConnection>>, Notify);

impl ShellListener for Shells {
    fn on_change(&self, state: ShellState) -> Result<(), ListenerError> {
        self.0.lock().unwrap().push(state.connection);
        self.1.notify_one();
        Ok(())
    }
}

impl Shells {
    /// Every state up to the first that `last` accepts.
    async fn until(&self, last: impl Fn(&ShellConnection) -> bool) -> Vec<ShellConnection> {
        let reached = async {
            loop {
                let seen = self.0.lock().unwrap().clone();
                if let Some(at) = seen.iter().position(&last) {
                    return seen[..=at].to_vec();
                }
                self.1.notified().await;
            }
        };
        tokio::time::timeout(HANG, reached)
            .await
            .unwrap_or_else(|_| panic!("not reached; seen {:?}", self.0.lock().unwrap()))
    }
}

#[tokio::test]
async fn an_answer_the_app_got_from_an_address_not_in_use_does_not_show_connecting() {
    // The library is at the first address, and answers nothing but a proof there.
    let net = Net::new(&[(A, OursDropping), (B, Nobody)]);
    let core = paired_core(Core::new().unwrap(), &net, "elsewhere");
    let shell = ShellModel::with_events(core.parts().0, core.parts().1, HOUR);
    let shells = Arc::new(Shells::default());
    shell.watch(shells.clone());
    let before = shells
        .until(|c| matches!(c, ShellConnection::Retrying { .. }))
        .await
        .len();
    net.put(A, Ours);
    core.answered(format!("{B}/api/items/1"), 200);
    let seen = shells.until(|c| *c == ShellConnection::Connected).await;
    assert!(
        !seen[before..].contains(&ShellConnection::Connecting),
        "{seen:?}"
    );
    assert_eq!(*net.leaks.lock().unwrap(), Vec::<String>::new());
}
