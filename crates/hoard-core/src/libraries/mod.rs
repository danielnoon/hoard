//! The paired libraries and the active one, kept on the device, and pairing from a link:
//! the first view-model, and the bindings' entry point, [`HoardCore`]
//! (docs/design/interaction.md, "Libraries and pairing"; docs/design/core.md).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::{Notify, watch};

use hoard_api::{DeviceChange, ErrorCode};

use crate::api::ClientError;
use crate::api::{ApiClient, DeviceToken};
use crate::events::shared::Streams;
use crate::grid::{GridError, GridModel};
use crate::http::{HttpClient, HttpError};
use crate::kept::Kept;
use crate::listener::{ListenerError, Listeners};
use crate::pairing;
use crate::query::{QueryEditor, TextUnits};
use crate::runtime::{Core, Task};
use crate::secrets::SecretStore;
use crate::sharing::{SharingError, SharingModel};
use crate::shell::{Place, ShellModel};
use crate::states::ItemStates;
use crate::upload_queue::UploadQueue;
use crate::viewer::{ItemViewer, ViewerError};

mod records;
mod store;

pub use records::{
    CodeKind, CodeLook, LibrariesState, LibraryEntry, LibraryError, LibraryRole, PairingError,
};
use store::{Store, Stored, StoredLibrary};

/// The `id` of the desktop's bundled library.
pub const BUNDLED_ID: &str = "bundled";

/// Told the libraries' state when it is first watched and after each change. Called on
/// a core thread, one call at a time, never with a lock of the view-model held, and in
/// order: a state may be skipped when changes come quickly, but an older one never
/// follows a newer.
#[uniffi::export(foreign)]
pub trait LibrariesListener: Send + Sync {
    fn on_change(&self, state: LibrariesState) -> Result<(), ListenerError>;
}

#[derive(Clone)]
struct Entry {
    record: LibraryEntry,
    device_id: i64,
}

#[derive(Clone)]
struct State {
    entries: Vec<Entry>,
    active: Option<String>,
    /// Counts the changes, from 1.
    version: u64,
}

impl State {
    fn view(&self) -> LibrariesState {
        LibrariesState {
            libraries: self.entries.iter().map(|e| e.record.clone()).collect(),
            active: self.active.clone(),
        }
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.record.id == id)
    }

    fn stored(&self) -> Stored {
        Stored {
            active: self.active.clone(),
            libraries: self
                .entries
                .iter()
                .filter(|e| !e.record.bundled)
                .map(|e| StoredLibrary {
                    base: e.record.id.clone(),
                    name: e.record.name.clone(),
                    user_name: e.record.user_name.clone(),
                    device_name: e.record.device_name.clone(),
                    device_id: e.device_id,
                    role: e.record.role.map(|r| r.stored().to_owned()),
                })
                .collect(),
        }
    }
}

/// The active library as the follower of it needs it.
pub(crate) struct Active {
    pub id: String,
    pub device_id: i64,
    pub name: String,
    pub user_name: String,
    /// `None` when no token is kept for it.
    pub client: Option<ApiClient>,
}

/// Which library is active, and as which device: a change of either is a change of
/// whom the follower talks to.
type ActiveKey = Option<(String, i64)>;

impl State {
    fn active_key(&self) -> ActiveKey {
        let entry = self.entry(self.active.as_deref()?)?;
        Some((entry.record.id.clone(), entry.device_id))
    }
}

pub(crate) struct Shared {
    http: Arc<dyn HttpClient>,
    secrets: Arc<dyn SecretStore>,
    bundled: Option<Arc<dyn HttpClient>>,
    store: Store,
    pub(crate) kept: Kept,
    /// The event streams the view-models of a library share.
    pub(crate) streams: Streams,
    /// The commands on items' states not yet answered, which its view-models share.
    pub(crate) states: Arc<ItemStates>,
    state: Mutex<State>,
    /// The key of the active library, sent at each change of it.
    active_key: watch::Sender<ActiveKey>,
    /// Held, never across an await or a listener call, by each step that changes the
    /// secret store and the state together, so that a token and its entry agree.
    commit_lock: Mutex<()>,
    listeners: Listeners<dyn LibrariesListener>,
    /// Wakes the notifier: the state changed, or a listener was added.
    wake: Notify,
}

impl Shared {
    /// Applies `change` to a copy of the state. It returns whether it changed anything
    /// and a result. A change is saved to the store first, then kept and announced to the
    /// listeners; a failed save changes nothing.
    fn commit<R>(&self, change: impl FnOnce(&mut State) -> (bool, R)) -> Result<R, String> {
        let result = {
            let mut state = self.state.lock().expect("libraries lock");
            let mut next = state.clone();
            let (changed, result) = change(&mut next);
            if !changed {
                return Ok(result);
            }
            next.version += 1;
            self.store
                .save(&next.stored())
                .map_err(|error| format!("the libraries could not be saved: {error}"))?;
            let key = next.active_key();
            *state = next;
            self.active_key.send_if_modified(|current| {
                let changed = *current != key;
                *current = key;
                changed
            });
            result
        };
        self.wake.notify_one();
        Ok(result)
    }

    /// Tells the listeners the latest state, one call at a time, for as long as the
    /// core lives.
    async fn announce(self: Arc<Self>) {
        loop {
            self.wake.notified().await;
            let (version, view) = {
                let state = self.state.lock().expect("libraries lock");
                (state.version, state.view())
            };
            self.listeners
                .notify(version, |listener| listener.on_change(view.clone()));
        }
    }

    /// Keeps the library's name, the user's name and the user's role, as the shell read
    /// them, for the library `key` names, each that is given and differs from the one
    /// kept. The shell reads the library's info and the user at different moments, so
    /// each call gives what it just read and `None` for the rest. An entry that is gone,
    /// or paired again as another device, is left alone. A failure to save is ignored:
    /// the next read tries again.
    pub(crate) fn note_identity(
        &self,
        key: &(String, i64),
        library_name: Option<&str>,
        user_name: Option<&str>,
        role: Option<LibraryRole>,
    ) {
        let _ = self.commit(|state| {
            let entry = state
                .entries
                .iter_mut()
                .find(|e| e.record.id == key.0 && e.device_id == key.1);
            let Some(entry) = entry else {
                return (false, ());
            };
            let mut changed = false;
            if let Some(name) = library_name
                && entry.record.name != name
            {
                entry.record.name = name.to_owned();
                changed = true;
            }
            if let Some(name) = user_name
                && entry.record.user_name != name
            {
                entry.record.user_name = name.to_owned();
                changed = true;
            }
            if let Some(role) = role
                && entry.record.role != Some(role)
            {
                entry.record.role = Some(role);
                changed = true;
            }
            (changed, ())
        });
    }

    fn entry(&self, id: &str) -> Result<Entry, LibraryError> {
        self.state
            .lock()
            .expect("libraries lock")
            .entry(id)
            .cloned()
            .ok_or(LibraryError::NotFound)
    }

    /// A receiver told when the active library, or the device it is used as, changes.
    pub(crate) fn watch_active(&self) -> watch::Receiver<ActiveKey> {
        self.active_key.subscribe()
    }

    /// The `id` of the active library, if there is one.
    pub(crate) fn active_id(&self) -> Option<String> {
        self.state.lock().expect("libraries lock").active.clone()
    }

    /// The active library, if there is one.
    pub(crate) fn active(&self) -> Option<Active> {
        // The secret store is called with the lock released: it is the platform's, and
        // may call back into the core.
        let entry = self.active_entry()?;
        Some(Active {
            id: entry.record.id.clone(),
            device_id: entry.device_id,
            name: entry.record.name.clone(),
            user_name: entry.record.user_name.clone(),
            client: self.client_noting(&entry).ok(),
        })
    }

    /// A copy of the active library's entry, if there is one.
    fn active_entry(&self) -> Option<Entry> {
        let state = self.state.lock().expect("libraries lock");
        state.entry(state.active.as_deref()?).cloned()
    }

    /// [`Shared::client`], and a library found to hold no token is marked as needing to
    /// be paired again. Called with no lock held.
    fn client_noting(&self, entry: &Entry) -> Result<ApiClient, ClientError> {
        let client = self.client(entry);
        if matches!(client, Err(ClientError::NotPaired)) && !entry.record.needs_pairing {
            let _ = self.commit(|state| {
                match state
                    .entries
                    .iter_mut()
                    .find(|e| e.record.id == entry.record.id && e.device_id == entry.device_id)
                {
                    Some(listed) if !listed.record.needs_pairing => {
                        listed.record.needs_pairing = true;
                        (true, ())
                    }
                    _ => (false, ()),
                }
            });
        }
        client
    }

    /// The answer to a request the app sent itself, for the library whose address `url`
    /// is under.
    fn answered(&self, url: &str, status: u16) {
        let key = {
            let state = self.state.lock().expect("libraries lock");
            state
                .entries
                .iter()
                .filter(|e| is_under(url, &e.record.address))
                // One library may be served under a path of another's address.
                .max_by_key(|e| e.record.address.len())
                .map(|e| (e.record.id.clone(), e.device_id))
        };
        if let Some(key) = key {
            self.streams.answers(key).note(status);
        }
    }

    fn client(&self, entry: &Entry) -> Result<ApiClient, ClientError> {
        let client = match (&self.bundled, entry.record.bundled) {
            (Some(local), true) => ApiClient::local(local.clone()),
            _ => ApiClient::paired(self.http.clone(), entry.record.id.clone(), &*self.secrets)?,
        };
        let key = (entry.record.id.clone(), entry.device_id);
        Ok(client.telling(self.streams.answers(key)))
    }
}

/// `address` as a client that leaves out a scheme's own port writes it.
fn without_default_port(address: &str) -> String {
    let (scheme, rest) = address.split_once("://").unwrap_or(("", address));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let port = match scheme {
        "http" => ":80",
        "https" => ":443",
        _ => return address.to_owned(),
    };
    format!(
        "{scheme}://{}{path}",
        host.strip_suffix(port).unwrap_or(host)
    )
}

/// Whether `url` is under the library's `address`, with the scheme's own port written in
/// either or not.
fn is_under(url: &str, address: &str) -> bool {
    without_default_port(url)
        .strip_prefix(&without_default_port(address))
        .is_some_and(|path| path.starts_with('/'))
}

#[cfg(test)]
mod address_tests {
    use super::is_under;

    #[test]
    fn a_url_is_under_its_librarys_address_with_the_default_port_written_or_not() {
        for (url, address) in [
            ("http://10.0.0.5:4673/api/me", "http://10.0.0.5:4673"),
            ("http://10.0.0.5/api/me", "http://10.0.0.5:80"),
            ("http://10.0.0.5:80/api/me", "http://10.0.0.5:80"),
            ("https://h.example/api/me", "https://h.example:443"),
            ("http://[fd00::1]/api/me", "http://[fd00::1]:80"),
            ("http://h/lib/api/me", "http://h:80/lib"),
        ] {
            assert!(is_under(url, address), "{url} {address}");
        }
        for (url, address) in [
            ("http://10.0.0.5:4673/api/me", "http://10.0.0.5:467"),
            ("http://10.0.0.5:8080/api/me", "http://10.0.0.5:80"),
            ("https://h/api/me", "https://h:80"),
            ("https://h/api/me", "http://h:80"),
            ("http://10.0.0.50/api/me", "http://10.0.0.5:80"),
        ] {
            assert!(!is_under(url, address), "{url} {address}");
        }
    }
}

fn saving(detail: String) -> LibraryError {
    LibraryError::Failed { detail }
}

/// The bindings' entry point: the core, with the platform's HTTP client and secret
/// store, holding the paired libraries.
#[derive(uniffi::Object)]
pub struct HoardCore {
    // Stops the notifier when the core is dropped, before the runtime goes.
    _announcer: Task,
    core: Arc<Core>,
    shared: Arc<Shared>,
    /// The bundled library's sharing, when there is one.
    sharing: Option<Arc<SharingModel>>,
    shell: Arc<ShellModel>,
    uploads: Arc<UploadQueue>,
}

#[uniffi::export]
impl HoardCore {
    /// Loads the libraries kept in `store_dir`. `bundled` is the desktop's client bound
    /// to the local socket: when given, its server is read now and listed first.
    #[uniffi::constructor]
    pub fn new(
        http: Arc<dyn HttpClient>,
        secrets: Arc<dyn SecretStore>,
        store_dir: String,
        bundled: Option<Arc<dyn HttpClient>>,
    ) -> Result<Arc<HoardCore>, LibraryError> {
        if store_dir.is_empty() {
            return Err(LibraryError::Failed {
                detail: "no store directory was given".to_owned(),
            });
        }
        let core = Core::new()
            .map(Arc::new)
            .map_err(|error| LibraryError::Failed {
                detail: format!("the core's runtime did not start: {error}"),
            })?;
        let kept = Kept::load(PathBuf::from(&store_dir)).map_err(|error| LibraryError::Failed {
            detail: format!("what the device keeps could not be read: {error}"),
        })?;
        let store = Store::new(PathBuf::from(store_dir));
        let stored = store.load().map_err(|error| LibraryError::Failed {
            detail: format!("the libraries could not be read: {error}"),
        })?;

        let mut entries = Vec::new();
        if let Some(local) = &bundled {
            let client = ApiClient::local(local.clone());
            // Blocking on the runtime panics on a thread that is running async tasks;
            // that is told as a failure, not let through (a blocking thread is fine).
            // The panic hook still prints tokio's message to stderr in the refused case.
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                core.block_on(async move {
                    let info = client.server_info().await?;
                    let me = client.me().await?;
                    Ok::<_, ClientError>((info, me))
                })
            }))
            .map_err(|_| LibraryError::Failed {
                detail: "HoardCore::new was called inside an async runtime".to_owned(),
            })?;
            let (info, me) = read?.map_err(|error| LibraryError::NoAnswer {
                detail: error.to_string(),
            })?;
            entries.push(Entry {
                record: LibraryEntry {
                    id: BUNDLED_ID.to_owned(),
                    name: info.library_name,
                    address: "http://localhost".to_owned(),
                    user_name: me.user.name,
                    device_name: me.device.name,
                    bundled: true,
                    role: Some(me.user.role.into()),
                    needs_pairing: false,
                },
                device_id: me.device.id,
            });
        }
        // The secret store is asked here, with no lock held. A store that fails now may
        // answer later, so only a store that answers "nothing" says pairing is needed.
        let mut listed = std::collections::HashSet::new();
        for library in stored.libraries {
            // A base listed twice is kept once, the first.
            if !listed.insert(library.base.clone()) {
                continue;
            }
            let needs_pairing = matches!(secrets.get(pairing::token_key(&library.base)), Ok(None));
            entries.push(Entry {
                record: LibraryEntry {
                    id: library.base.clone(),
                    name: library.name,
                    address: library.base,
                    user_name: library.user_name,
                    device_name: library.device_name,
                    bundled: false,
                    role: library.role.as_deref().map(LibraryRole::from_stored),
                    needs_pairing,
                },
                device_id: library.device_id,
            });
        }
        let active = stored
            .active
            .filter(|id| entries.iter().any(|e| &e.record.id == id))
            .or_else(|| entries.first().map(|e| e.record.id.clone()));

        let state = State {
            entries,
            active,
            version: 1,
        };
        let shared = Arc::new(Shared {
            http,
            secrets,
            bundled,
            store,
            kept,
            streams: Streams::default(),
            states: Arc::default(),
            active_key: watch::channel(state.active_key()).0,
            state: Mutex::new(state),
            commit_lock: Mutex::new(()),
            listeners: Listeners::default(),
            wake: Notify::new(),
        });
        let announcer = core.spawn(shared.clone().announce());
        let bundled_device = shared
            .state
            .lock()
            .expect("libraries lock")
            .entry(BUNDLED_ID)
            .map(|entry| entry.device_id);
        let sharing = shared
            .bundled
            .clone()
            .zip(bundled_device)
            .map(|(local, device)| {
                SharingModel::new(
                    core.clone(),
                    ApiClient::local(local),
                    shared.clone(),
                    (BUNDLED_ID.to_owned(), device),
                )
            });
        let shell = ShellModel::new(core.clone(), shared.clone());
        let uploads = UploadQueue::new(core.clone(), shared.clone());
        Ok(Arc::new(HoardCore {
            _announcer: announcer,
            core,
            shared,
            sharing,
            shell,
            uploads,
        }))
    }

    pub fn state(&self) -> LibrariesState {
        self.shared.state.lock().expect("libraries lock").view()
    }

    /// Calls `listener` with the current state, then with each change. The id stops it.
    pub fn watch_libraries(&self, listener: Arc<dyn LibrariesListener>) -> u64 {
        let id = self.shared.listeners.add(listener);
        self.shared.wake.notify_one();
        id
    }

    /// Told by the app of the answer to a request it sent itself: one the core made and
    /// the app's own HTTP client sent, such as a thumbnail's or a player's. `url` is the
    /// request's and `status` the answer's. It says that the library at that address
    /// answers, as an answer to one of the core's own requests does; an address of no
    /// library here is ignored.
    pub fn answered(&self, url: String, status: u16) {
        self.shared.answered(&url, status);
    }

    pub fn unwatch_libraries(&self, id: u64) {
        self.shared.listeners.remove(id);
    }

    /// What the link would do, asking the library: it uses nothing up.
    pub async fn look(&self, link: String) -> Result<CodeLook, PairingError> {
        let http = self.shared.http.clone();
        self.core
            .run(async move {
                let link = pairing::parse(&link)?;
                let looked = pairing::look(http, &link).await?;
                Ok::<_, ClientError>(CodeLook::new(link.at().to_owned(), looked.code))
            })
            .await?
            .map_err(PairingError::from)
    }

    /// Pairs this device with the library the link names, and makes it active. A
    /// library already listed at that address is replaced.
    pub async fn pair(
        &self,
        link: String,
        device_name: String,
    ) -> Result<LibraryEntry, PairingError> {
        let shared = self.shared.clone();
        let core = self.core.clone();
        self.core
            .run(async move {
                let link = pairing::parse(&link).map_err(PairingError::from)?;
                // The token is kept below, with the entry, not by `pairing::pair`.
                let capture = CapturedToken::default();
                let paired = pairing::pair(shared.http.clone(), &capture, &link, device_name)
                    .await
                    .map_err(PairingError::from)?;
                let (key, token) =
                    capture
                        .0
                        .lock()
                        .expect("capture lock")
                        .take()
                        .ok_or_else(|| PairingError::Failed {
                            detail: "no token was kept".to_owned(),
                        })?;
                let entry = Entry {
                    record: LibraryEntry {
                        id: link.at().to_owned(),
                        name: paired.library_name,
                        address: link.at().to_owned(),
                        user_name: paired.user.name,
                        device_name: paired.device.name,
                        bundled: false,
                        role: Some(paired.user.role.into()),
                        needs_pairing: false,
                    },
                    device_id: paired.device.id,
                };
                let record = entry.record.clone();

                let _together = shared.commit_lock.lock().expect("commit lock");
                let failed = |detail: String| PairingError::Storage { detail };
                let before = shared
                    .secrets
                    .get(key.clone())
                    .map_err(|error| failed(error.to_string()))?;
                shared
                    .secrets
                    .set(key.clone(), token)
                    .map_err(|error| failed(error.to_string()))?;
                let committed = shared.commit(move |state| {
                    let replaced = match state
                        .entries
                        .iter_mut()
                        .find(|e| e.record.id == entry.record.id)
                    {
                        Some(listed) => Some(std::mem::replace(listed, entry).device_id),
                        None => {
                            state.entries.push(entry);
                            None
                        }
                    };
                    state.active = Some(record.id.clone());
                    (true, (record, replaced))
                });
                match committed {
                    Ok((record, replaced)) => {
                        // The device the old token stood for is no use now: revoke it,
                        // best effort, and let the pairing stand whatever comes of it.
                        if let (Some(old_device), Some(old_token)) = (replaced, before) {
                            let client = ApiClient::with_token(
                                shared.http.clone(),
                                record.id.clone(),
                                DeviceToken::new(old_token),
                            );
                            core.spawn_detached(async move {
                                let _ = client.revoke_my_device(old_device).await;
                            });
                        }
                        Ok(record)
                    }
                    Err(detail) => {
                        // The token and the entry must name the same device.
                        let _ = match before {
                            Some(before) => shared.secrets.set(key, before),
                            None => shared.secrets.remove(key),
                        };
                        Err(failed(detail))
                    }
                }
            })
            .await?
    }

    /// The sharing of the bundled library; `NotBundled` without one. The same model each
    /// time.
    pub fn sharing(&self) -> Result<Arc<SharingModel>, SharingError> {
        self.sharing.clone().ok_or(SharingError::NotBundled)
    }

    /// The shell: the active library's name, user, abilities, Inbox count and
    /// top-level collections, and the place last shown. The same model each time.
    pub fn shell(&self) -> Arc<ShellModel> {
        self.shell.clone()
    }

    /// A grid of `place` in the active library, which it keeps for its life: it does not
    /// follow a switch, so the app makes a new one. `utc_offset_minutes` is where the
    /// device is, for the dates of a smart collection's query and of a search. Every
    /// position in a query text that the grid reports is in `units`, the app's string
    /// unit. It starts reading at once.
    pub fn grid(
        &self,
        place: Place,
        utc_offset_minutes: i32,
        units: TextUnits,
    ) -> Result<Arc<GridModel>, GridError> {
        let active = self.shared.active().ok_or(GridError::NoLibrary)?;
        let client = active.client.ok_or(GridError::NoLibrary)?;
        Ok(GridModel::new(
            self.core.clone(),
            self.shared.clone(),
            active.id,
            active.device_id,
            client,
            place,
            (utc_offset_minutes, units),
        ))
    }

    /// A viewer of one item of the active library, by its id: no grid, so no position and
    /// no previous or next. It starts reading at once.
    pub fn viewer(&self, item: String) -> Result<Arc<ItemViewer>, ViewerError> {
        let id = item.parse().map_err(|_| ViewerError::NotAnItem)?;
        let active = self.shared.active().ok_or(ViewerError::NoLibrary)?;
        let client = active.client.ok_or(ViewerError::NoLibrary)?;
        Ok(ItemViewer::of(
            self.core.clone(),
            self.shared.clone(),
            (active.id, active.device_id),
            client,
            id,
        ))
    }

    /// The upload list: files going up and committed as items. The same model each time.
    pub fn uploads(&self) -> Arc<UploadQueue> {
        self.uploads.clone()
    }

    /// An editor of query texts whose positions are in `units`: the app's string unit.
    /// It follows the active library with no state of its own.
    pub fn query_editor(&self, units: TextUnits) -> Arc<QueryEditor> {
        QueryEditor::new(self.core.clone(), self.shared.clone(), units)
    }

    /// Makes another library the active one.
    pub fn switch(&self, id: String) -> Result<(), LibraryError> {
        self.shared
            .commit(|state| {
                if state.entry(&id).is_none() {
                    return (false, Err(LibraryError::NotFound));
                }
                let changed = state.active.as_ref() != Some(&id);
                state.active = Some(id);
                (changed, Ok(()))
            })
            .map_err(saving)?
    }

    /// Renames this device in the library, which keeps the name too.
    pub async fn rename_this_device(
        &self,
        id: String,
        name: String,
    ) -> Result<LibraryEntry, LibraryError> {
        let shared = self.shared.clone();
        self.core
            .run(async move {
                let entry = shared.entry(&id)?;
                let device = shared
                    .client_noting(&entry)?
                    .change_this_device(DeviceChange {
                        name: Some(name),
                        shows_sensitive: None,
                    })
                    .await
                    .map_err(|error| match error {
                        ClientError::Refused {
                            code: ErrorCode::InvalidRequest | ErrorCode::NameTaken,
                            ..
                        } => LibraryError::NameRefused,
                        other => other.into(),
                    })?;
                shared
                    .commit(
                        |state| match state.entries.iter_mut().find(|e| e.record.id == id) {
                            Some(listed) => {
                                listed.record.device_name = device.name;
                                (true, Ok(listed.record.clone()))
                            }
                            None => (false, Err(LibraryError::NotFound)),
                        },
                    )
                    .map_err(saving)?
            })
            .await?
    }

    /// Revokes this device in the library when it can be reached, and forgets the
    /// library and its token either way. `true` if the device was revoked.
    pub async fn forget(&self, id: String) -> Result<bool, LibraryError> {
        let shared = self.shared.clone();
        self.core
            .run(async move {
                let entry = shared.entry(&id)?;
                if entry.record.bundled {
                    return Err(LibraryError::CannotForget);
                }
                let revoked = match shared.client(&entry) {
                    // No token is kept: nothing there to revoke.
                    Err(ClientError::NotPaired) => false,
                    Err(error) => return Err(error.into()),
                    Ok(client) => match client.revoke_my_device(entry.device_id).await {
                        Ok(()) => true,
                        // Already revoked.
                        Err(ClientError::Refused { status: 401, .. }) => true,
                        Err(ClientError::Http(
                            HttpError::Connect { .. }
                            | HttpError::Timeout { .. }
                            | HttpError::ConnectionLost { .. }
                            | HttpError::Unexpected { .. },
                        )) => false,
                        Err(error) => return Err(error.into()),
                    },
                };

                let _together = shared.commit_lock.lock().expect("commit lock");
                // The entry first, then its token. A library paired again while the
                // revoke waited belongs to another device now: leave it as it is.
                let removed = shared
                    .commit(|state| {
                        let same = state
                            .entry(&id)
                            .is_some_and(|e| e.device_id == entry.device_id);
                        if same {
                            state.entries.retain(|e| e.record.id != id);
                            if state.active.as_deref() == Some(&id) {
                                state.active = state.entries.first().map(|e| e.record.id.clone());
                            }
                        }
                        (same, same)
                    })
                    .map_err(saving)?;
                if removed {
                    // A failure is no error here: the entry is harmless, and is
                    // overwritten if the library is paired again.
                    let _ = shared.kept.forget(&id);
                    shared
                        .secrets
                        .remove(pairing::token_key(&id))
                        .map_err(|error| LibraryError::Failed {
                            detail: error.to_string(),
                        })?;
                }
                Ok(revoked)
            })
            .await?
    }
}

/// A [`SecretStore`] that keeps nothing but the one secret set, for `pairing::pair`,
/// which stores a token; the core stores it itself, with the entry.
#[derive(Default)]
struct CapturedToken(Mutex<Option<(String, String)>>);

impl SecretStore for CapturedToken {
    fn get(&self, _: String) -> Result<Option<String>, crate::secrets::SecretStoreError> {
        Ok(None)
    }

    fn set(&self, key: String, secret: String) -> Result<(), crate::secrets::SecretStoreError> {
        *self.0.lock().expect("capture lock") = Some((key, secret));
        Ok(())
    }

    fn remove(&self, _: String) -> Result<(), crate::secrets::SecretStoreError> {
        Ok(())
    }
}

impl HoardCore {
    /// The core's runtime and shared state, for the shell's tests.
    #[cfg(test)]
    pub(crate) fn parts(&self) -> (Arc<Core>, Arc<Shared>) {
        (self.core.clone(), self.shared.clone())
    }

    /// A client for the active library, for the view-models that follow. `None` when
    /// there is none, or its token is missing.
    pub fn active_client(&self) -> Option<ApiClient> {
        let entry = self.shared.active_entry()?;
        self.shared.client_noting(&entry).ok()
    }
}
