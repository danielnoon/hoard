//! The choice of an address and where the token goes, over a fake network of machines.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hoard_api::{API_VERSION, ServerInfo};
use tokio::sync::Notify;

use super::*;
use crate::api::{ApiClient, ThumbnailSize};
use crate::events::{Connection, EventSettings, EventStream, Subscription, Update};
use crate::http::testing::{HANG, proof_answer};
use crate::http::{
    HttpError, HttpResponse, HttpResponseHead, OpenResponse, ResponseBody, StreamTimeouts,
};
use crate::listener::ListenerError;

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
    /// Another library.
    Other,
    /// Something that is no Hoard, and answers 401 to everything but a proof.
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

    /// The requests since the last call, each as `address path`; and that no token has
    /// gone astray.
    fn take(&self) -> Vec<String> {
        assert_eq!(*self.leaks.lock().unwrap(), Vec::<String>::new());
        std::mem::take(&mut self.log.lock().unwrap())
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
        let asks = path == "/api/prove" || path == "/api/server-info";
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

#[allow(
    clippy::disallowed_methods,
    reason = "a machine that takes its time, or a step between, on the paused clock"
)]
async fn after(wait: Duration) {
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
            Nobody => Err(refused()),
            Ours => {
                self.opened.fetch_add(1, Ordering::SeqCst);
                Ok(OpenResponse {
                    head: HttpResponseHead {
                        status: 200,
                        headers: vec![HttpHeader::new("content-type", "text/event-stream")],
                    },
                    body: Arc::new(Quiet(self.idle.clone())),
                })
            }
            other => panic!("no stream is asked of {other:?} here"),
        }
    }
}

/// A stream with nothing to say, until its idle limit.
struct Quiet(Arc<Notify>);

#[async_trait::async_trait]
impl ResponseBody for Quiet {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        self.0.notified().await;
        Err(HttpError::Timeout {
            detail: "idle".into(),
        })
    }

    fn release(&self) {}
}

/// Holds back the addresses it names.
struct HoldsBack(&'static str);

#[async_trait::async_trait]
impl AddressGate for HoldsBack {
    async fn may_ask(&self, address: String) -> Result<bool, ListenerError> {
        Ok(address != self.0)
    }
}

struct Setup {
    net: Arc<Net>,
    core: Arc<Core>,
    route: Arc<Route>,
    client: ApiClient,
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

impl Setup {
    /// Makes one request, on the core's clock.
    async fn call(&self) -> Result<(), ClientError> {
        let client = self.client.clone();
        self.core
            .run(async move { client.revoke_my_device(DEVICE).await })
            .await
            .unwrap()
    }

    fn media(&self) -> HttpRequest {
        let blob = format!("b3:{}", "0".repeat(64));
        self.client.thumbnail_request(
            hoard_api::ItemId::new_v7(1, [7; 10]),
            &blob,
            ThumbnailSize::Small,
        )
    }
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

    s.route.network_changed();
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
        after(Duration::from_millis(200)).await;
        // The address asked is another machine's on this network.
        net.put(A, Other);
        net.put(B, Ours);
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
    s.route.network_changed();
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
    s.route.network_changed();
    states(&mut updates, is_connected).await;
    assert_eq!(s.net.sent(), [A]);
    drop(events);
}

#[tokio::test]
async fn a_stream_moves_to_another_address_and_stays_open_at_the_same() {
    let (s, events, mut updates) = streaming(&[(A, Ours), (B, Ours)]);
    states(&mut updates, is_connected).await;
    let mut chosen = s.route.watch();

    // The same is chosen: the stream is left alone. That it was is known by the move after
    // it, which finds a single stream opened before.
    chosen.borrow_and_update();
    s.route.network_changed();
    tokio::time::timeout(HANG, chosen.changed())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(s.route.peek().unwrap().address, A);

    s.net.put(A, Nobody);
    s.route.network_changed();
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
    let mut chosen = s.route.watch();
    chosen.borrow_and_update();
    s.net.idle.notify_one();
    states(&mut updates, |c| matches!(c, Connection::Retrying { .. })).await;
    tokio::time::timeout(HANG, chosen.changed())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(s.route.peek().unwrap().address, B);
    s.net.take();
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
    s.route.network_changed();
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
