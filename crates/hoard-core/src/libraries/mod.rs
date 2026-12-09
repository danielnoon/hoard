//! The paired libraries and the active one, kept on the device, and pairing from a link:
//! the first view-model, and the bindings' entry point, [`HoardCore`]
//! (docs/design/interaction.md, "Libraries and pairing"; docs/design/core.md).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use hoard_api::DeviceChange;

use crate::api::ApiClient;
use crate::api::ClientError;
use crate::http::{HttpClient, HttpError};
use crate::listener::{ListenerError, Listeners};
use crate::pairing;
use crate::runtime::Core;
use crate::secrets::SecretStore;

mod records;
mod store;

pub use records::{
    CodeKind, CodeLook, LibrariesState, LibraryEntry, LibraryError, LibraryRole, PairingError,
};
use store::{Store, Stored, StoredLibrary};

/// The `id` of the desktop's bundled library.
pub const BUNDLED_ID: &str = "bundled";

/// Told of every change to the libraries. Called on a core thread, or on the caller's
/// for a synchronous command, and never with a lock of the view-model held.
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
                })
                .collect(),
        }
    }
}

struct Shared {
    http: Arc<dyn HttpClient>,
    secrets: Arc<dyn SecretStore>,
    bundled: Option<Arc<dyn HttpClient>>,
    store: Store,
    state: Mutex<State>,
    listeners: Listeners<dyn LibrariesListener>,
}

impl Shared {
    /// Applies `change` to a copy of the state, writes the store, and only then keeps
    /// the copy and tells the listeners once. A failed write changes nothing.
    fn commit<R>(&self, change: impl FnOnce(&mut State) -> R) -> Result<R, String> {
        let (result, view) = {
            let mut state = self.state.lock().expect("libraries lock");
            let mut next = state.clone();
            let result = change(&mut next);
            self.store
                .save(&next.stored())
                .map_err(|error| format!("the libraries could not be saved: {error}"))?;
            let view = next.view();
            *state = next;
            (result, view)
        };
        self.listeners.notify(|l| l.on_change(view.clone()));
        Ok(result)
    }

    fn entry(&self, id: &str) -> Result<Entry, LibraryError> {
        self.state
            .lock()
            .expect("libraries lock")
            .entry(id)
            .cloned()
            .ok_or(LibraryError::NotFound)
    }

    fn client(&self, entry: &Entry) -> Result<ApiClient, ClientError> {
        match (&self.bundled, entry.record.bundled) {
            (Some(local), true) => Ok(ApiClient::local(local.clone())),
            _ => ApiClient::paired(self.http.clone(), entry.record.id.clone(), &*self.secrets),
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
    core: Core,
    shared: Arc<Shared>,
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
        let core = Core::new().map_err(|error| LibraryError::Failed {
            detail: format!("the core's runtime did not start: {error}"),
        })?;
        let store = Store::new(PathBuf::from(store_dir));
        let stored = store.load().map_err(|error| LibraryError::Failed {
            detail: format!("the libraries could not be read: {error}"),
        })?;

        let mut entries = Vec::new();
        if let Some(local) = &bundled {
            let client = ApiClient::local(local.clone());
            let (info, me) = core
                .block_on(async move {
                    let info = client.server_info().await?;
                    let me = client.me().await?;
                    Ok::<_, ClientError>((info, me))
                })?
                .map_err(LibraryError::from)?;
            entries.push(Entry {
                record: LibraryEntry {
                    id: BUNDLED_ID.to_owned(),
                    name: info.library_name,
                    address: "http://localhost".to_owned(),
                    user_name: me.user.name,
                    device_name: me.device.name,
                    bundled: true,
                },
                device_id: me.device.id,
            });
        }
        entries.extend(stored.libraries.into_iter().map(|library| Entry {
            record: LibraryEntry {
                id: library.base.clone(),
                name: library.name,
                address: library.base,
                user_name: library.user_name,
                device_name: library.device_name,
                bundled: false,
            },
            device_id: library.device_id,
        }));
        let active = stored
            .active
            .filter(|id| entries.iter().any(|e| &e.record.id == id))
            .or_else(|| entries.first().map(|e| e.record.id.clone()));

        Ok(Arc::new(HoardCore {
            core,
            shared: Arc::new(Shared {
                http,
                secrets,
                bundled,
                store,
                state: Mutex::new(State { entries, active }),
                listeners: Listeners::default(),
            }),
        }))
    }

    pub fn state(&self) -> LibrariesState {
        self.shared.state.lock().expect("libraries lock").view()
    }

    /// Calls `listener` with the new state after each change. The id stops it.
    pub fn watch_libraries(&self, listener: Arc<dyn LibrariesListener>) -> u64 {
        self.shared.listeners.add(listener)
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
        self.core
            .run(async move {
                let link = pairing::parse(&link).map_err(PairingError::from)?;
                let paired =
                    pairing::pair(shared.http.clone(), &*shared.secrets, &link, device_name)
                        .await
                        .map_err(PairingError::from)?;
                let entry = Entry {
                    record: LibraryEntry {
                        id: link.at().to_owned(),
                        name: paired.library_name,
                        address: link.at().to_owned(),
                        user_name: paired.user.name,
                        device_name: paired.device.name,
                        bundled: false,
                    },
                    device_id: paired.device.id,
                };
                let record = entry.record.clone();
                shared
                    .commit(move |state| {
                        match state
                            .entries
                            .iter_mut()
                            .find(|e| e.record.id == entry.record.id)
                        {
                            Some(listed) => *listed = entry,
                            None => state.entries.push(entry),
                        }
                        state.active = Some(record.id.clone());
                        record
                    })
                    .map_err(|detail| PairingError::Failed { detail })
            })
            .await?
    }

    /// Makes another library the active one.
    pub fn switch(&self, id: String) -> Result<(), LibraryError> {
        self.shared.entry(&id)?;
        if self
            .shared
            .state
            .lock()
            .expect("libraries lock")
            .active
            .as_ref()
            == Some(&id)
        {
            return Ok(());
        }
        self.shared
            .commit(|state| state.active = Some(id))
            .map_err(saving)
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
                    .client(&entry)?
                    .change_this_device(DeviceChange {
                        name: Some(name),
                        shows_sensitive: None,
                    })
                    .await?;
                shared
                    .commit(|state| {
                        state
                            .entries
                            .iter_mut()
                            .find(|e| e.record.id == id)
                            .map(|listed| {
                                listed.record.device_name = device.name;
                                listed.record.clone()
                            })
                    })
                    .map_err(saving)?
                    .ok_or(LibraryError::NotFound)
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
                            | HttpError::ConnectionLost { .. },
                        )) => false,
                        Err(error) => return Err(error.into()),
                    },
                };
                shared
                    .secrets
                    .remove(pairing::token_key(&id))
                    .map_err(|error| LibraryError::Failed {
                        detail: error.to_string(),
                    })?;
                shared
                    .commit(|state| {
                        state.entries.retain(|e| e.record.id != id);
                        if state.active.as_deref() == Some(&id) {
                            state.active = state.entries.first().map(|e| e.record.id.clone());
                        }
                    })
                    .map_err(saving)?;
                Ok(revoked)
            })
            .await?
    }
}

impl HoardCore {
    /// A client for the active library, for the view-models that follow. `None` when
    /// there is none, or its token is missing.
    pub fn active_client(&self) -> Option<ApiClient> {
        let state = self.shared.state.lock().expect("libraries lock");
        let entry = state.entry(state.active.as_deref()?)?;
        self.shared.client(entry).ok()
    }
}
