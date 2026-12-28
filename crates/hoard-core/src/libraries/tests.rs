//! What a slow disk and a slow secret store hold up: nothing but the work that waits for
//! them. The core of these tests has one worker thread, so whatever held it would leave the
//! core doing nothing else.

use std::sync::mpsc;
use std::time::Duration;

use hoard_api::API_VERSION;

use super::*;
use crate::filestore::before_saves;
use crate::http::testing::HANG;
use crate::http::{HttpRequest, HttpResponse, HttpResponseHead, OpenResponse, StreamTimeouts};
use crate::secrets::{MemorySecretStore, SecretStoreError};
use crate::shell::LastShown;

const ID: &str = "abababababababababababababababab";
const LINK: &str = "hoard://pair?to=http%3A%2F%2Fa.test&code=0123456789abcdef0123456789abcdef";
/// A library paired before, and its device.
const OLD: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";
const OLD_DEVICE: i64 = 7;

/// A library that pairs whoever asks.
struct Pairs;

#[async_trait::async_trait]
impl HttpClient for Pairs {
    async fn send(&self, request: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
        let body = if request.url.ends_with("/api/server-info") {
            serde_json::json!({
                "api_version": API_VERSION, "server_version": "1",
                "library_name": "lounge", "library_id": ID,
            })
        } else {
            assert!(request.url.ends_with("/api/codes/use"), "{}", request.url);
            serde_json::json!({
                "token": "ab".repeat(32),
                "user": {"id": 1, "name": "ann", "role": "admin", "sensitive_granted": false,
                    "owner": true, "created_at": 1},
                "device": {"id": 2, "user_id": 1, "name": "Phone", "local": false,
                    "shows_sensitive": false, "created_at": 1, "last_seen_at": null},
                "library_name": "lounge",
            })
        };
        Ok(HttpResponse {
            head: HttpResponseHead {
                status: 200,
                headers: Vec::new(),
            },
            body: body.to_string().into_bytes(),
        })
    }

    async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
        std::future::pending().await
    }
}

/// Holds the thread of each call that passes it until the test lets it go, or is over.
struct Hold {
    reached: tokio::sync::mpsc::UnboundedSender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

/// The test's side of a [`Hold`].
struct Holding {
    reached: tokio::sync::mpsc::UnboundedReceiver<()>,
    release: mpsc::Sender<()>,
}

fn hold() -> (Hold, Holding) {
    let (reached_tx, reached) = tokio::sync::mpsc::unbounded_channel();
    let (release, release_rx) = mpsc::channel();
    let hold = Hold {
        reached: reached_tx,
        release: Mutex::new(release_rx),
    };
    (hold, Holding { reached, release })
}

impl Hold {
    fn pass(&self) {
        let _ = self.reached.send(());
        let _ = self.release.lock().unwrap().recv();
    }
}

impl Holding {
    async fn reached(&mut self) {
        tokio::time::timeout(HANG, self.reached.recv())
            .await
            .expect("a call is held")
            .expect("the hold lives");
    }

    fn release(&self) {
        self.release.send(()).unwrap();
    }
}

/// A secret store each of whose calls is held.
struct Slow(MemorySecretStore, Hold);

impl SecretStore for Slow {
    fn get(&self, key: String) -> Result<Option<String>, SecretStoreError> {
        self.1.pass();
        self.0.get(key)
    }

    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError> {
        self.1.pass();
        self.0.set(key, secret)
    }

    fn remove(&self, key: String) -> Result<(), SecretStoreError> {
        self.1.pass();
        self.0.remove(key)
    }
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hoard-core-libraries-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn core_in(dir: &std::path::Path, secrets: Arc<dyn SecretStore>) -> Arc<HoardCore> {
    HoardCore::with_core(
        Core::of_one_worker(),
        Arc::new(Pairs),
        secrets,
        dir.to_string_lossy().into_owned(),
        None,
        None,
    )
    .unwrap()
}

/// Pairs with the library on the core, as an app does.
fn pairing(core: &Arc<HoardCore>) -> tokio::task::JoinHandle<Result<LibraryEntry, PairingError>> {
    let core = core.clone();
    tokio::spawn(async move { core.pair(LINK.to_owned(), "Phone".to_owned()).await })
}

/// The core gets other work done, begun after whatever was begun before this.
async fn does_other_work(core: &HoardCore) {
    tokio::time::timeout(HANG, core.parts().0.run(async {}))
        .await
        .expect("a worker is free")
        .unwrap();
}

/// What `read` gives, read on a thread of its own, which a lock held by a save would hold.
async fn reads<T: Send + 'static>(read: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || tx.send(read()));
    tokio::time::timeout(HANG, rx)
        .await
        .expect("a reader does not wait for the save")
        .unwrap()
}

#[tokio::test]
async fn a_secret_store_that_does_not_return_holds_up_only_the_pairing() {
    let (hold, mut holding) = hold();
    let dir = dir("secrets");
    let core = core_in(&dir, Arc::new(Slow(MemorySecretStore::new(), hold)));
    let paired = pairing(&core);
    // The token kept before is read, and the new one kept.
    for _ in 0..2 {
        holding.reached().await;
        does_other_work(&core).await;
        holding.release();
    }
    assert_eq!(paired.await.unwrap().unwrap().id, ID);
}

#[tokio::test]
async fn a_save_of_the_libraries_that_does_not_return_holds_up_only_who_changes_them() {
    let dir = dir("libraries");
    let file = serde_json::json!({"version": 2, "active": OLD, "libraries": [{
        "library_id": OLD, "addresses": ["http://b.test", "http://c.test"], "name": "attic",
        "user_name": "ann", "device_name": "Phone", "device_id": OLD_DEVICE, "role": "admin"
    }]});
    std::fs::write(dir.join("libraries.json"), file.to_string()).unwrap();
    let core = core_in(&dir, Arc::new(MemorySecretStore::new()));
    let (hold, mut holding) = hold();
    before_saves(&dir, move || hold.pass());

    let paired = pairing(&core);
    holding.reached().await;
    does_other_work(&core).await;
    let reader = core.clone();
    let state = reads(move || reader.state()).await;
    // Nothing is shown before it is saved.
    assert_eq!(state.active.as_deref(), Some(OLD));
    assert_eq!(state.libraries.len(), 1);

    // An address chosen meanwhile, which is not saved, waits its turn and is not lost.
    let (runtime, shared) = core.parts();
    let route = Route::new(
        runtime.clone(),
        Arc::new(Pairs),
        None,
        route::Paired {
            library_id: Some(OLD.to_owned()),
            device_id: OLD_DEVICE,
            token: DeviceToken::new("ab".repeat(32)),
        },
        (vec!["http://c.test".into()], "http://c.test".into()),
        |_| {},
    );
    let chosen = runtime.run(async move {
        shared.note_chosen(&(OLD.to_owned(), OLD_DEVICE), &route);
    });
    does_other_work(&core).await;
    holding.release();
    paired.await.unwrap().unwrap();
    chosen.await.unwrap();
    let state = core.state();
    assert_eq!(state.active.as_deref(), Some(ID));
    let old = state.libraries.iter().find(|library| library.id == OLD);
    assert_eq!(old.unwrap().address, "http://c.test");
}

#[tokio::test]
async fn a_save_of_what_is_kept_that_does_not_return_holds_up_only_who_changes_it() {
    let dir = dir("kept");
    let core = core_in(&dir, Arc::new(MemorySecretStore::new()));
    let (hold, mut holding) = hold();
    before_saves(&dir, move || hold.pass());
    let (runtime, shared) = core.parts();
    let shown = |position| LastShown {
        place: Place::All,
        position,
    };
    let keep = |library: &'static str| {
        let shared = shared.clone();
        runtime.run(async move { shared.kept.keep_last_shown(library, shown(3)) })
    };
    let first = keep("a");
    holding.reached().await;
    let second = keep("b");
    does_other_work(&core).await;
    let reader = shared.clone();
    assert_eq!(reads(move || reader.kept.last_shown("a")).await, None);
    holding.release();
    first.await.unwrap().unwrap();
    // The later change was made to what the earlier one left.
    holding.reached().await;
    holding.release();
    second.await.unwrap().unwrap();
    assert_eq!(shared.kept.last_shown("a"), Some(shown(3)));
    assert_eq!(shared.kept.last_shown("b"), Some(shown(3)));
}
