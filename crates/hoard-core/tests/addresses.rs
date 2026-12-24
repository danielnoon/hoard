//! A paired library with several addresses: a whole core over a fake network in front of
//! a real `hoard-server`. How an address is chosen, and that the token goes to no other,
//! is tested apart (`src/route/tests.rs`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::Me;
use hoard_core::addresses::AddressGate;
use hoard_core::api::{ApiClient, ClientError};
use hoard_core::grid::{GridListener, GridState, Thumbnails, Tile};
use hoard_core::http::testing::{HANG, proof_answer};
use hoard_core::http::{
    HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead, OpenResponse,
    ReqwestHttpClient, StreamTimeouts,
};
use hoard_core::libraries::{HoardCore, LibrariesListener, LibrariesState};
use hoard_core::listener::ListenerError;
use hoard_core::query::TextUnits;
use hoard_core::secrets::{MemorySecretStore, SecretStore};
use hoard_core::shell::{
    ConnectionEnd, Place, ShellConnection, ShellListener, ShellModel, ShellState,
};
use hoard_core::upload_queue::{AddOptions, UploadRowState};
use hoard_core::uploads::UploadSettings;
use hoard_core::viewer::{ViewerFile, ViewerListener, ViewerState};

mod support;
use support::Harness;
use support::scratch::Scratch;

const A: &str = "http://a.test:4673";
const B: &str = "http://b.test:4673";
const C: &str = "http://c.test:4673";

/// What is at an address.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Machine {
    /// The server at this base URL.
    Library(String),
    /// Nothing: the connection is refused.
    Nobody,
    /// A Hoard whose library has this ID, and which knows no device.
    Hoard(String),
}
use Machine::*;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    address: String,
    method: HttpMethod,
    path: String,
    has_token: bool,
    upload_offset: Option<String>,
}

/// A network of machines, one at each address.
struct Net {
    inner: ReqwestHttpClient,
    machines: Mutex<HashMap<String, Machine>>,
    log: Mutex<Vec<Seen>>,
    /// The addresses that proved to be the library since their machine was put there.
    passed: Mutex<HashSet<String>>,
    /// The tokens sent to a machine that is not the library, or before it passed.
    leaks: Mutex<Vec<Seen>>,
    /// The addresses `me` names, in place of the server's own.
    named: Mutex<Vec<String>>,
    /// The next this many PATCHes go through, and then the machine asked is gone.
    patches: Mutex<Option<usize>>,
}

impl Net {
    fn new(machines: &[(&str, Machine)]) -> Arc<Net> {
        let net = Net {
            inner: ReqwestHttpClient::new(),
            machines: Mutex::default(),
            log: Mutex::default(),
            passed: Mutex::default(),
            leaks: Mutex::default(),
            named: Mutex::default(),
            patches: Mutex::default(),
        };
        for (address, machine) in machines {
            net.put(address, machine.clone());
        }
        Arc::new(net)
    }

    fn put(&self, address: &str, machine: Machine) {
        self.passed.lock().unwrap().remove(address);
        self.machines
            .lock()
            .unwrap()
            .insert(address.to_owned(), machine);
    }

    fn name(&self, addresses: &[&str]) {
        *self.named.lock().unwrap() = addresses.iter().map(|a| (*a).to_owned()).collect();
    }

    fn log(&self) -> Vec<Seen> {
        self.log.lock().unwrap().clone()
    }

    fn check(&self) {
        assert_eq!(*self.leaks.lock().unwrap(), []);
    }

    fn receive(&self, request: &HttpRequest) -> Result<(Machine, Seen), HttpError> {
        let at = request.url.find("/api/").expect("a path of the API");
        let (address, path) = request.url.split_at(at);
        let header = |name: &str| {
            let header = request.headers.iter().find(|h| h.name == name);
            header.map(|h| h.value.clone())
        };
        let seen = Seen {
            address: address.to_owned(),
            method: request.method,
            path: path.to_owned(),
            has_token: header("authorization").is_some(),
            upload_offset: header("upload-offset"),
        };
        self.log.lock().unwrap().push(seen.clone());
        if request.method == HttpMethod::Patch {
            let mut patches = self.patches.lock().unwrap();
            if let Some(left) = &mut *patches {
                if *left == 0 {
                    *patches = None;
                    self.put(address, Nobody);
                } else {
                    *left -= 1;
                }
            }
        }
        let machine = self.machines.lock().unwrap().get(address).cloned();
        let machine = machine.unwrap_or(Nobody);
        let may_have_token = match machine {
            Library(_) => self.passed.lock().unwrap().contains(address),
            Nobody => {
                return Err(HttpError::Connect {
                    detail: "refused".into(),
                });
            }
            Hoard(_) => false,
        };
        if seen.has_token && !may_have_token {
            self.leaks.lock().unwrap().push(seen.clone());
        }
        Ok((machine, seen))
    }
}

fn answer(status: u16, body: String) -> HttpResponse {
    HttpResponse {
        head: HttpResponseHead {
            status,
            headers: vec![],
        },
        body: body.into_bytes(),
    }
}

#[async_trait::async_trait]
impl HttpClient for Net {
    async fn send(
        &self,
        mut request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let (machine, seen) = self.receive(&request)?;
        let base = match machine {
            Library(base) => base,
            Hoard(id) if seen.path == "/api/prove" => {
                let body = proof_answer("cd".repeat(32), id, request.body);
                return Ok(answer(200, body));
            }
            _ => {
                let body = r#"{"code":"unauthenticated","message":"who?"}"#;
                return Ok(answer(401, body.into()));
            }
        };
        request.url = format!("{base}{}", seen.path);
        let mut response = self.inner.send(request, timeout).await?;
        if seen.path == "/api/prove" && response.head.status == 200 {
            self.passed.lock().unwrap().insert(seen.address);
        } else if seen.path == "/api/me" && response.head.status == 200 {
            let mut me: Me = serde_json::from_slice(&response.body).unwrap();
            me.addresses = self.named.lock().unwrap().clone();
            response.body = serde_json::to_vec(&me).unwrap();
        }
        Ok(response)
    }

    async fn open(
        &self,
        mut request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        let (machine, seen) = self.receive(&request)?;
        let Library(base) = machine else {
            panic!("the stream was asked of {machine:?}");
        };
        request.url = format!("{base}{}", seen.path);
        self.inner.open(request, timeouts).await
    }
}

/// Holds back the address it names, until it is let go.
struct HoldsBack(Mutex<Option<&'static str>>);

#[async_trait::async_trait]
impl AddressGate for HoldsBack {
    async fn may_ask(&self, address: String) -> Result<bool, ListenerError> {
        Ok(*self.0.lock().unwrap() != Some(address.as_str()))
    }
}

/// A device: the files, the secrets and the network a core is made with.
struct Device {
    net: Arc<Net>,
    dir: Scratch,
    secrets: Arc<MemorySecretStore>,
    gate: Arc<HoldsBack>,
}

impl Device {
    fn on(net: Arc<Net>) -> Device {
        Device {
            net,
            dir: Scratch::new(),
            secrets: Arc::new(MemorySecretStore::new()),
            gate: Arc::new(HoldsBack(Mutex::new(None))),
        }
    }

    fn core(&self) -> Arc<HoardCore> {
        HoardCore::new(
            self.net.clone(),
            self.secrets.clone(),
            self.dir
                .path()
                .join("device")
                .to_string_lossy()
                .into_owned(),
            None,
            Some(self.gate.clone()),
        )
        .expect("a core starts")
    }

    fn libraries_file(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("device/libraries.json")).unwrap()
    }
}

async fn link(harness: &Harness, addresses: &[&str]) -> String {
    let code = harness.owner().device_code().await.unwrap().code;
    let to: String = addresses
        .iter()
        .map(|address| format!("to={}&", address.replace(':', "%3A").replace('/', "%2F")))
        .collect();
    format!("hoard://pair?{to}code={code}")
}

/// Waits until `get` gives something.
async fn eventually<T>(what: &str, mut get: impl FnMut() -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + HANG;
    loop {
        if let Some(found) = get() {
            return found;
        }
        assert!(tokio::time::Instant::now() < deadline, "never: {what}");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces every state these tests wait for; HANG bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Keeps every state it is told.
struct Told<S>(Mutex<Vec<S>>);

impl<S: Clone> Told<S> {
    fn new() -> Arc<Told<S>> {
        Arc::new(Told(Mutex::default()))
    }

    fn all(&self) -> Vec<S> {
        self.0.lock().unwrap().clone()
    }

    fn take(&self, state: S) -> Result<(), ListenerError> {
        self.0.lock().unwrap().push(state);
        Ok(())
    }
}

impl LibrariesListener for Told<LibrariesState> {
    fn on_change(&self, state: LibrariesState) -> Result<(), ListenerError> {
        self.take(state)
    }
}

impl GridListener for Told<GridState> {
    fn on_change(&self, state: GridState) -> Result<(), ListenerError> {
        self.take(state)
    }
}

impl ViewerListener for Told<ViewerState> {
    fn on_change(&self, state: ViewerState) -> Result<(), ListenerError> {
        self.take(state)
    }
}

impl ShellListener for Told<ShellState> {
    fn on_change(&self, state: ShellState) -> Result<(), ListenerError> {
        self.take(state)
    }
}

/// Watches the core's shell, which is what opens the stream.
fn watched(core: &HoardCore) -> Arc<ShellModel> {
    let shell = core.shell();
    shell.watch(Told::<ShellState>::new());
    shell
}

/// Waits until the shell is connected and has read what it shows.
async fn connected(shell: &ShellModel) {
    eventually("connected", || {
        let state = shell.state();
        let read = state.role.is_some() && state.inbox_count.is_some();
        (state.connection == ShellConnection::Connected && read && state.collections.is_some())
            .then_some(())
    })
    .await;
}

async fn connection(
    shell: &ShellModel,
    what: &str,
    ok: impl Fn(&ShellConnection) -> bool,
) -> ShellConnection {
    eventually(what, || Some(shell.state().connection).filter(&ok)).await
}

#[tokio::test]
async fn the_chosen_address_is_announced_and_not_saved_and_each_start_chooses_again() {
    let harness = Harness::start().await;
    let net = Net::new(&[(A, Library(harness.base())), (B, Library(harness.base()))]);
    net.name(&[A, B]);
    let device = Device::on(net.clone());
    let core = device.core();
    let paired = core
        .pair(link(&harness, &[A, B]).await, "Phone".into())
        .await
        .unwrap();
    assert_eq!(paired.address, A);
    let shell = watched(&core);
    connected(&shell).await;
    let libraries = Told::<LibrariesState>::new();
    core.watch_libraries(libraries.clone());
    let file = device.libraries_file();

    net.put(A, Nobody);
    core.network_changed();
    eventually("the other address is announced", || {
        let told = libraries.all();
        (told.last()?.libraries[0].address == B).then_some(())
    })
    .await;
    assert_eq!(core.state().libraries[0].addresses, [A, B]);
    // The stream goes there too.
    eventually("the stream at the other address", || {
        let log = net.log();
        log.iter()
            .any(|s| s.address == B && s.path == "/api/events")
            .then_some(())
    })
    .await;
    assert_eq!(device.libraries_file(), file);
    drop((shell, core));

    let core = device.core();
    assert_eq!(core.state().libraries[0].address, A);
    connected(&watched(&core)).await;
    assert_eq!(core.state().libraries[0].address, B);
    net.check();
    harness.stop().await;
}

#[tokio::test]
async fn a_removed_device_is_told_so_until_the_network_changes_or_the_core_starts_again() {
    let harness = Harness::start().await;
    let library = Library(harness.base());
    let net = Net::new(&[(A, library.clone())]);
    net.name(&[A]);
    let device = Device::on(net.clone());
    let core = device.core();
    let entry = core
        .pair(link(&harness, &[A]).await, "Phone".into())
        .await
        .unwrap();
    drop(core);
    let revoked = |c: &ShellConnection| {
        *c == ShellConnection::Ended {
            reason: ConnectionEnd::DeviceRevoked,
        }
    };

    // A machine that claims the library's ID, as the library would without the device.
    net.put(A, Hoard(entry.id.clone()));
    let core = device.core();
    let shell = watched(&core);
    connection(&shell, "removed", revoked).await;
    net.put(A, library.clone());
    core.network_changed();
    connected(&shell).await;

    net.put(A, Hoard(entry.id.clone()));
    core.network_changed();
    // The stream stays open, until something is asked of the library.
    let client = core.active_client().unwrap();
    assert!(matches!(
        client.me().await,
        Err(ClientError::Refused { status: 401, .. })
    ));
    drop((shell, core, client));
    let core = device.core();
    let shell = watched(&core);
    connection(&shell, "removed", revoked).await;
    drop((shell, core));
    net.put(A, library);
    connected(&watched(&device.core())).await;
    net.check();
    harness.stop().await;
}

#[tokio::test]
async fn a_library_that_is_nowhere_is_tried_again_and_what_was_held_back_is_named() {
    let harness = Harness::start().await;
    let library = Library(harness.base());
    let net = Net::new(&[(A, library.clone()), (B, library.clone())]);
    net.name(&[A, B]);
    let device = Device::on(net.clone());
    let core = device.core();
    core.pair(link(&harness, &[A, B]).await, "Phone".into())
        .await
        .unwrap();
    drop(core);

    // Another library at the one, and the other held back.
    net.put(A, Hoard("another".into()));
    *device.gate.0.lock().unwrap() = Some(B);
    let core = device.core();
    let shell = watched(&core);
    let retrying = |c: &ShellConnection| matches!(c, ShellConnection::Retrying { .. });
    let ShellConnection::Retrying { held_back, .. } =
        connection(&shell, "retrying", retrying).await
    else {
        unreachable!()
    };
    assert_eq!(held_back, [B]);

    *device.gate.0.lock().unwrap() = None;
    net.put(B, Nobody);
    core.network_changed();
    connection(
        &shell,
        "nothing held back",
        |c| matches!(c, ShellConnection::Retrying { held_back, .. } if held_back.is_empty()),
    )
    .await;

    net.put(B, library);
    core.network_changed();
    connected(&shell).await;
    assert_eq!(core.state().libraries[0].address, B);
    net.check();
    harness.stop().await;
}

fn thumbnails(tile: &Tile) -> Option<Thumbnails> {
    match tile {
        Tile::Item { item } => item.thumbnail.clone(),
        _ => None,
    }
}

fn is_for(request: &HttpRequest, address: &str) -> bool {
    request.url.starts_with(&format!("{address}/api/items/"))
        && request.headers.iter().any(|h| h.name == "authorization")
}

#[tokio::test]
async fn a_grid_and_a_viewer_give_their_requests_again_with_the_new_address() {
    let harness = Harness::start().await;
    harness.add_item().await;
    harness.add_item().await;
    let library = Library(harness.base());
    let net = Net::new(&[(A, library.clone()), (B, library)]);
    net.name(&[A, B]);
    let device = Device::on(net.clone());
    let core = device.core();
    core.pair(link(&harness, &[A, B]).await, "Phone".into())
        .await
        .unwrap();
    let shell = watched(&core);
    let grid = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid.show(0, 2);
    let tiles = eventually("two thumbnails", || {
        let tiles: Vec<_> = grid.tiles(0, 2).iter().filter_map(thumbnails).collect();
        (tiles.len() == 2).then_some(tiles)
    })
    .await;
    assert!(tiles.iter().all(|t| is_for(&t.small, A)), "{tiles:?}");
    let viewer = grid.open(0);
    let file = |state: &ViewerState| -> Option<ViewerFile> { state.item.clone()?.file };
    eventually("the viewer's file and details", || {
        let state = viewer.state();
        state.details.is_some().then(|| file(&state))?
    })
    .await;
    connected(&shell).await;
    let (grids, viewers) = (Told::<GridState>::new(), Told::<ViewerState>::new());
    grid.watch(grids.clone());
    viewer.watch(viewers.clone());
    let version = grid.state().tiles_version;

    net.put(A, Nobody);
    core.network_changed();
    eventually("the grid's listener is told", || {
        (grids.all().last()?.tiles_version > version).then_some(())
    })
    .await;
    let tiles: Vec<_> = grid.tiles(0, 2).iter().filter_map(thumbnails).collect();
    assert_eq!(tiles.len(), 2);
    for tile in &tiles {
        assert!(is_for(&tile.small, B) && is_for(&tile.large, B), "{tile:?}");
    }
    eventually("the viewer's listener is told", || {
        let state = viewers.all().last()?.clone();
        let thumbnail = state.item.clone()?.thumbnail?;
        (is_for(&file(&state)?.request, B) && is_for(&thumbnail.large, B)).then_some(())
    })
    .await;
    net.check();
    harness.stop().await;
}

#[tokio::test]
async fn the_addresses_a_library_names_are_merged_into_those_kept() {
    let harness = Harness::start().await;
    let library = Library(harness.base());
    let net = Net::new(&[(A, library.clone()), (B, library.clone()), (C, library)]);
    let device = Device::on(net.clone());
    let core = device.core();
    core.pair(link(&harness, &[A, B]).await, "Phone".into())
        .await
        .unwrap();
    drop(core);
    // Each start of a shell reads who the device is, and with it what the library names;
    // it shows the role only after both are taken.
    let read = async || {
        let core = device.core();
        connected(&watched(&core)).await;
        core.state().libraries[0].addresses.clone()
    };

    // None, or none that is an address: nothing changes.
    let file = device.libraries_file();
    assert_eq!(read().await, [A, B]);
    net.name(&["lounge", "ftp://a.test"]);
    assert_eq!(read().await, [A, B]);
    assert_eq!(device.libraries_file(), file);

    // The library's order, then the ones it did not name; what it names is normalised.
    net.name(&["http://C.test:4673/", B]);
    assert_eq!(read().await, [C, B, A]);
    net.name(&[A]);
    assert_eq!(read().await, [A, C, B]);
    // Kept across a start.
    assert_eq!(device.core().state().libraries[0].addresses, [A, C, B]);

    // Eight at most, those named longest ago gone.
    let new: Vec<String> = (1..=6).map(|n| format!("http://n{n}.test")).collect();
    net.name(&new.iter().map(String::as_str).collect::<Vec<_>>());
    let expected: Vec<&str> = new.iter().map(String::as_str).chain([A, C]).collect();
    assert_eq!(read().await, expected);
    net.check();
    harness.stop().await;
}

#[tokio::test]
async fn an_upload_goes_on_at_the_new_address_from_where_it_was() {
    let harness = Harness::start().await;
    let library = Library(harness.base());
    let net = Net::new(&[(A, library.clone()), (B, library)]);
    net.name(&[A, B]);
    let device = Device::on(net.clone());
    let core = device.core();
    core.pair(link(&harness, &[A, B]).await, "Phone".into())
        .await
        .unwrap();
    let shell = watched(&core);
    connected(&shell).await;
    let path = device.dir.path().join("a.png");
    const CHUNK: usize = 64 * 1024;
    std::fs::write(&path, support::png_of_length(b"a", 3 * CHUNK)).unwrap();
    let queue = core.uploads();
    queue.set_upload_settings(UploadSettings {
        chunk: CHUNK,
        first_wait: Duration::from_millis(1),
        longest_wait: Duration::from_millis(4),
        tries: 5,
    });

    // The machine at the first address is gone at the second chunk.
    *net.patches.lock().unwrap() = Some(1);
    queue
        .add(
            vec![path.to_string_lossy().into_owned()],
            AddOptions::default(),
        )
        .unwrap();
    eventually("the item is added", || {
        let state = queue.state().rows.first()?.state.clone();
        assert!(!matches!(state, UploadRowState::Failed { .. }), "{state:?}");
        matches!(state, UploadRowState::Added { item: Some(_) }).then_some(())
    })
    .await;
    let patches: Vec<_> = net
        .log()
        .into_iter()
        .filter(|s| s.method == HttpMethod::Patch)
        .map(|s| (s.address, s.upload_offset.unwrap()))
        .collect();
    let at = |address: &str, chunks: usize| (address.to_owned(), (chunks * CHUNK).to_string());
    assert_eq!(patches, [at(A, 0), at(A, 1), at(B, 1), at(B, 2)]);
    net.check();
    harness.stop().await;
}

#[tokio::test]
async fn a_401_the_app_got_has_an_address_chosen_again() {
    let harness = Harness::start().await;
    let library = Library(harness.base());
    let net = Net::new(&[(A, library.clone()), (B, library)]);
    net.name(&[A, B]);
    let device = Device::on(net.clone());
    let core = device.core();
    core.pair(link(&harness, &[A, B]).await, "Phone".into())
        .await
        .unwrap();
    let shell = watched(&core);
    connected(&shell).await;

    // From an address that is not the one in use, it says nothing of that one.
    core.answered(format!("{B}/api/items/1/files/2"), 401);
    let blob = format!("b3:{}", "0".repeat(64));
    let request = core
        .active_client()
        .unwrap()
        .file_request(harness.add_item().await, &blob);
    assert!(is_for(&request, A), "{request:?}");
    net.put(A, Hoard("another".into()));
    core.answered(format!("{A}/api/items/1/files/2"), 401);
    eventually("the other address", || {
        (core.state().libraries[0].address == B).then_some(())
    })
    .await;
    net.check();
    harness.stop().await;
}

/// Waits until `client`'s device is revoked, which is done in the background.
async fn revoked(client: &ApiClient) {
    let deadline = tokio::time::Instant::now() + HANG;
    while !matches!(
        client.me().await,
        Err(ClientError::Refused { status: 401, .. })
    ) {
        assert!(tokio::time::Instant::now() < deadline, "not revoked");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the revoke; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_replaced_device_is_revoked_wherever_the_library_proves_itself() {
    let harness = Harness::start().await;
    let library = Library(harness.base());
    let net = Net::new(&[(A, library.clone()), (B, library)]);
    let device = Device::on(net.clone());
    let core = device.core();
    let one = core
        .pair(link(&harness, &[A]).await, "One".into())
        .await
        .unwrap();
    let old = ApiClient::paired(
        Arc::new(ReqwestHttpClient::new()),
        harness.base(),
        &one.id,
        &*device.secrets as &dyn SecretStore,
    )
    .unwrap();

    // The old entry's address is another machine's now, which claims to be the library.
    // The library is at the one only the new link names.
    net.put(A, Hoard(one.id.clone()));
    core.pair(link(&harness, &[B]).await, "Two".into())
        .await
        .unwrap();
    revoked(&old).await;
    let log = net.log();
    let asked = |address: &str| {
        log.iter()
            .any(|s| s.address == address && s.path == "/api/prove")
    };
    assert!(asked(A) && asked(B), "{log:?}");
    net.check();
    harness.stop().await;
}
