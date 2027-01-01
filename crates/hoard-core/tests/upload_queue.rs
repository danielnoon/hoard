//! The upload list view-model, against a real `hoard-server`, with faults and holds
//! injected by a wrapper around the real client.
//!
//! The server makes an item ready on its own soon after its commit. A test that needs an
//! item to stay processing has the tap answer the queue's reads of it as processing,
//! then lets go and sends the moment it checks.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionId, GridQuery, InviteRequest, Item, ItemId, Kind, NewCollection, NewTag, Role,
    SmartQuery,
};
use hoard_core::api::{ApiClient, GridPlace};
use hoard_core::http::testing::{At, GatedClient, HANG, RequestGate};
use hoard_core::http::{
    HttpClient, HttpError, HttpHeader, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead,
    OpenResponse, ResponseBody, StreamTimeouts,
};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::upload_queue::{
    AddError, AddOptions, BatchSummary, CollectionNode, CollectionTreeError, TagToAdd,
    UploadFailure, UploadListState, UploadListener, UploadQueue, UploadRowState,
};
use hoard_core::uploads::{UploadId, UploadSettings};
use tokio::sync::watch;

mod support;
use support::Harness;
use support::scratch::Scratch;

const SOON: Duration = HANG;

/// The bundled client behind a [`GatedClient`] the tests hold PATCHes and the making of
/// uploads with, with a way to fail PATCHes and a way to lose a commit's answer.
struct Tap {
    inner: Arc<GatedClient>,
    /// PATCHes from this number on (counting from 1) are lost before sending.
    fail_from: AtomicUsize,
    patches: AtomicUsize,
    /// The next commit is forwarded and its answer lost.
    lose_commit: AtomicBool,
    /// Each PATCH: its URL and its `upload-offset`.
    log: Mutex<Vec<(String, u64)>>,
    /// How many uploads were asked for.
    created: AtomicUsize,
    /// The ids of the uploads made.
    made: Mutex<Vec<String>>,
    /// The next commit is answered 503 without being sent.
    unavailable_commit: AtomicBool,
    /// The next commit is lost without being sent.
    drop_commit: AtomicBool,
    /// The next commit is answered `410 upload_expired` without being sent.
    expire_commit: AtomicBool,
    /// While set, a read of an item answers it as processing.
    hold_ready: AtomicBool,
    /// While not 0, a read of an item answers this status: 404 for an item purged, 410
    /// for one refused.
    gone: AtomicU16,
    /// The error code the body of a `gone` answer carries; none, an empty body.
    gone_code: Mutex<Option<&'static str>>,
    /// While not 0, a read of an item answers 503, and counts this down.
    fail_reads: AtomicUsize,
    /// The items read, in order, each time, with the event streams open as it began.
    reads: Mutex<Vec<(ItemId, usize)>>,
    /// Reads of items answered, or failed.
    answered: AtomicUsize,
    /// Commits answered.
    commits: AtomicUsize,
    /// While true, a commit's answer is held after the server gave it.
    hold_commit: watch::Sender<bool>,
    /// While true, opening the event stream waits.
    hold_open: watch::Sender<bool>,
    /// While true, the event stream's connection is lost, as when the network drops:
    /// the stream reconnects without the server stopping.
    cut: watch::Sender<bool>,
    /// Chunks the open event stream carries ahead of the server's next.
    injected: watch::Sender<VecDeque<String>>,
    /// While not 0, the event stream is refused with this status: 401 as for a revoked
    /// device.
    refuse_stream: AtomicU16,
    /// Event streams open.
    streams: Arc<AtomicUsize>,
    /// Event streams opened, ever.
    opened: AtomicUsize,
    /// Each chunk an event stream carried to the core, with how many item reads had
    /// begun when it did.
    chunks: Mutex<Vec<(String, usize)>>,
}

impl Tap {
    fn new(harness: &Harness) -> Arc<Tap> {
        Arc::new(Tap {
            inner: GatedClient::new(support::local(&harness.socket)),
            fail_from: AtomicUsize::new(usize::MAX),
            patches: AtomicUsize::new(0),
            lose_commit: AtomicBool::new(false),
            log: Mutex::default(),
            created: AtomicUsize::new(0),
            made: Mutex::default(),
            unavailable_commit: AtomicBool::new(false),
            drop_commit: AtomicBool::new(false),
            expire_commit: AtomicBool::new(false),
            hold_ready: AtomicBool::new(false),
            gone: AtomicU16::new(0),
            gone_code: Mutex::default(),
            fail_reads: AtomicUsize::new(0),
            reads: Mutex::default(),
            answered: AtomicUsize::new(0),
            commits: AtomicUsize::new(0),
            hold_commit: watch::Sender::new(false),
            hold_open: watch::Sender::new(false),
            cut: watch::Sender::new(false),
            injected: watch::Sender::default(),
            refuse_stream: AtomicU16::new(0),
            streams: Arc::default(),
            opened: AtomicUsize::new(0),
            chunks: Mutex::default(),
        })
    }

    /// The distinct items read, in the order first read.
    fn items_read(&self) -> Vec<ItemId> {
        let mut items = Vec::new();
        for (item, _) in self.reads.lock().unwrap().iter() {
            if !items.contains(item) {
                items.push(*item);
            }
        }
        items
    }

    /// Reads of items answer 410 with `code` from now on, as for an item refused.
    fn refuse_reads(&self, code: &'static str) {
        *self.gone_code.lock().unwrap() = Some(code);
        self.gone.store(410, Ordering::SeqCst);
    }

    /// Lets the held reads answer as the server does.
    fn release_ready(&self) {
        self.hold_ready.store(false, Ordering::SeqCst);
    }

    fn read_count(&self) -> usize {
        self.reads.lock().unwrap().len()
    }

    /// Reads an item, answering it as processing while `hold_ready` is set.
    async fn read_item(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        if self
            .fail_reads
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Ok(HttpResponse {
                head: HttpResponseHead {
                    status: 503,
                    headers: Vec::new(),
                },
                body: Vec::new(),
            });
        }
        let gone = self.gone.load(Ordering::SeqCst);
        if gone != 0 {
            let body = match *self.gone_code.lock().unwrap() {
                Some(code) => serde_json::to_vec(&serde_json::json!({
                    "code": code,
                    "message": "refused",
                }))
                .unwrap(),
                None => Vec::new(),
            };
            return Ok(HttpResponse {
                head: HttpResponseHead {
                    status: gone,
                    headers: Vec::new(),
                },
                body,
            });
        }
        let mut answer = self.inner.send(request, timeout).await?;
        if self.hold_ready.load(Ordering::SeqCst)
            && let Ok(mut read) = serde_json::from_slice::<serde_json::Value>(&answer.body)
        {
            read["processing"] = serde_json::Value::Bool(true);
            answer.body = serde_json::to_vec(&read).unwrap();
        }
        Ok(answer)
    }

    fn patched(&self) -> Vec<(String, u64)> {
        self.log.lock().unwrap().clone()
    }
}

/// Waits until `gate` is open.
async fn pass(gate: &watch::Sender<bool>) {
    let mut held = gate.subscribe();
    let _ = held.wait_for(|held| !held).await;
}

/// The item a `GET` of `path` reads, if it is one.
fn item_read(path: &str) -> Option<ItemId> {
    let (_, id) = path.rsplit_once("/api/items/")?;
    id.parse().ok()
}

type Chunk = Result<Option<Vec<u8>>, HttpError>;

/// An event stream's body, whose connection is lost when the tap's `cut` is set, which
/// carries the tap's `injected` chunks, and whose chunks the tap notes.
struct Cuttable {
    body: Arc<dyn ResponseBody>,
    /// The body's read under way. It is kept while an injected chunk is given: a read
    /// dropped part-way may lose bytes.
    under_way: tokio::sync::Mutex<Option<Pin<Box<dyn Future<Output = Chunk> + Send>>>>,
    cut: watch::Receiver<bool>,
    tap: Arc<Tap>,
}

#[async_trait::async_trait]
impl ResponseBody for Cuttable {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        let mut cut = self.cut.clone();
        let mut injected = self.tap.injected.subscribe();
        let mut under_way = self.under_way.lock().await;
        let read = under_way.get_or_insert_with(|| {
            let body = self.body.clone();
            Box::pin(async move { body.next_chunk().await })
        });
        let chunk = tokio::select! {
            biased;
            // The block lets go of the lock `wait_for` returns with, which `send_modify`
            // below needs.
            () = async { let _ = injected.wait_for(|queue| !queue.is_empty()).await; } => {
                let mut given = None;
                self.tap.injected.send_modify(|queue| given = queue.pop_front());
                Ok(given.map(String::into_bytes))
            }
            chunk = read => {
                *under_way = None;
                chunk
            }
            _ = cut.wait_for(|cut| *cut) => Err(HttpError::ConnectionLost {
                detail: "cut".into(),
            }),
        };
        if let Ok(Some(bytes)) = &chunk {
            let reads = self.tap.read_count();
            self.tap
                .chunks
                .lock()
                .unwrap()
                .push((String::from_utf8_lossy(bytes).into_owned(), reads));
        }
        chunk
    }

    fn release(&self) {
        self.body.release();
    }
}

/// A body with nothing in it.
struct Empty;

#[async_trait::async_trait]
impl ResponseBody for Empty {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        Ok(None)
    }

    fn release(&self) {}
}

/// Lets the core hold the tap and the test too.
struct Shared(Arc<Tap>);

#[async_trait::async_trait]
impl HttpClient for Shared {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let tap = &self.0;
        let path = request.url.split('?').next().unwrap_or("").to_owned();
        match request.method {
            HttpMethod::Patch => {
                let offset = request
                    .headers
                    .iter()
                    .find(|h| h.name == "upload-offset")
                    .and_then(|h| h.value.parse().ok())
                    .unwrap_or(0);
                tap.log.lock().unwrap().push((path, offset));
                let n = tap.patches.fetch_add(1, Ordering::SeqCst) + 1;
                if n >= tap.fail_from.load(Ordering::SeqCst) {
                    return Err(HttpError::ConnectionLost {
                        detail: "lost before sending".into(),
                    });
                }
            }
            HttpMethod::Post if path.ends_with("/api/uploads") => {
                tap.created.fetch_add(1, Ordering::SeqCst);
                let answer = tap.inner.send(request, timeout).await?;
                if let Some(location) = answer.head.headers.iter().find(|h| h.name == "location") {
                    let id = location.value.rsplit('/').next().unwrap().to_owned();
                    tap.made.lock().unwrap().push(id);
                }
                return Ok(answer);
            }
            HttpMethod::Post
                if path.ends_with("/api/items")
                    && tap.drop_commit.swap(false, Ordering::SeqCst) =>
            {
                return Err(HttpError::ConnectionLost {
                    detail: "lost before sending".into(),
                });
            }
            HttpMethod::Post
                if path.ends_with("/api/items")
                    && tap.expire_commit.swap(false, Ordering::SeqCst) =>
            {
                return Ok(HttpResponse {
                    head: hoard_core::http::HttpResponseHead {
                        status: 410,
                        headers: Vec::new(),
                    },
                    body: serde_json::to_vec(&serde_json::json!({
                        "code": "upload_expired",
                        "message": "the upload expired",
                    }))
                    .unwrap(),
                });
            }
            HttpMethod::Post
                if path.ends_with("/api/items")
                    && tap.unavailable_commit.swap(false, Ordering::SeqCst) =>
            {
                return Ok(HttpResponse {
                    head: hoard_core::http::HttpResponseHead {
                        status: 503,
                        headers: Vec::new(),
                    },
                    body: Vec::new(),
                });
            }
            HttpMethod::Post
                if path.ends_with("/api/items")
                    && tap.lose_commit.swap(false, Ordering::SeqCst) =>
            {
                let _ = tap.inner.send(request, timeout).await;
                return Err(HttpError::ConnectionLost {
                    detail: "the answer was lost".into(),
                });
            }
            HttpMethod::Post if path.ends_with("/api/items") => {
                let answer = tap.inner.send(request, timeout).await;
                pass(&tap.hold_commit).await;
                tap.commits.fetch_add(1, Ordering::SeqCst);
                return answer;
            }
            HttpMethod::Get if item_read(&path).is_some() => {
                let live = tap.streams.load(Ordering::SeqCst);
                tap.reads
                    .lock()
                    .unwrap()
                    .extend(item_read(&path).map(|item| (item, live)));
                let answer = tap.read_item(request, timeout).await;
                tap.answered.fetch_add(1, Ordering::SeqCst);
                return answer;
            }
            _ => {}
        }
        tap.inner.send(request, timeout).await
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        let tap = &self.0;
        pass(&tap.hold_open).await;
        let status = tap.refuse_stream.load(Ordering::SeqCst);
        if status != 0 {
            return Ok(OpenResponse {
                head: HttpResponseHead {
                    status,
                    headers: vec![HttpHeader::new("content-type", "application/json")],
                },
                body: Arc::new(Empty),
            });
        }
        let opened = tap.inner.open(request, timeouts).await?;
        tap.opened.fetch_add(1, Ordering::SeqCst);
        let opened = OpenResponse {
            head: opened.head,
            body: Arc::new(Cuttable {
                body: opened.body,
                under_way: Default::default(),
                cut: tap.cut.subscribe(),
                tap: tap.clone(),
            }),
        };
        Ok(support::counted(opened, &tap.streams))
    }
}

#[derive(Default)]
struct Recorder {
    states: Mutex<Vec<UploadListState>>,
    batches: Mutex<Vec<BatchSummary>>,
    /// The number of states told when each batch was.
    told_at: Mutex<Vec<usize>>,
}

impl UploadListener for Recorder {
    fn on_change(&self, state: UploadListState) -> Result<(), ListenerError> {
        self.states.lock().unwrap().push(state);
        Ok(())
    }

    fn on_batch_finished(&self, batch: BatchSummary) -> Result<(), ListenerError> {
        self.told_at
            .lock()
            .unwrap()
            .push(self.states.lock().unwrap().len());
        self.batches.lock().unwrap().push(batch);
        Ok(())
    }
}

struct Desktop {
    queue: Arc<UploadQueue>,
    tap: Arc<Tap>,
    owner: ApiClient,
    files: Scratch,
    // Last, so the core goes before its files.
    core: Arc<HoardCore>,
    _dir: Scratch,
}

fn settings() -> UploadSettings {
    UploadSettings {
        chunk: 64 * 1024,
        first_wait: Duration::from_millis(1),
        longest_wait: Duration::from_millis(4),
        tries: 5,
    }
}

/// A core with `harness` as its bundled library, made off the runtime's threads.
async fn desktop(harness: &Harness) -> Desktop {
    let dir = Scratch::new();
    let tap = Tap::new(harness);
    let (store, tcp, bundled) = (
        dir.path().join("device"),
        harness.tcp(),
        Arc::new(Shared(tap.clone())) as Arc<dyn HttpClient>,
    );
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(bundled),
            None,
        )
        .expect("a core starts")
    })
    .await
    .unwrap();
    let queue = core.uploads();
    queue.set_upload_settings(settings());
    Desktop {
        queue,
        tap,
        owner: harness.owner(),
        files: Scratch::new(),
        core,
        _dir: dir,
    }
}

/// A PNG of `length` bytes that differs with `seed`, so that no two files are one and the
/// server takes each as media.
fn bytes_of(seed: u8, length: usize) -> Vec<u8> {
    support::png_of_length(&[seed], length)
}

impl Desktop {
    /// Holds every PATCH of an upload before it is sent.
    fn hold_patches(&self) -> Arc<RequestGate> {
        self.tap.inner.hold(HttpMethod::Patch, "", At::Send)
    }

    /// Holds the making of every upload before it is sent.
    fn hold_creates(&self) -> Arc<RequestGate> {
        self.tap
            .inner
            .hold(HttpMethod::Post, "/api/uploads", At::Send)
    }

    /// Writes a file under the scratch folder and returns its path.
    fn file(&self, path: &str, seed: u8, length: usize) -> String {
        let path = self.files.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes_of(seed, length)).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn path(&self, path: &str) -> String {
        self.files.path().join(path).to_string_lossy().into_owned()
    }

    /// Waits until the state satisfies `ok`.
    async fn until(&self, what: &str, ok: impl Fn(&UploadListState) -> bool) -> UploadListState {
        let deadline = tokio::time::Instant::now() + SOON;
        loop {
            let state = self.queue.state();
            if ok(&state) {
                return state;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "no state with {what}; the last was {state:#?}"
            );
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces the queue's state; SOON bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Waits for `rows` rows and nothing busy.
    async fn settled(&self, rows: usize) -> UploadListState {
        self.until("the rows finished", |s| s.rows.len() == rows && !s.busy)
            .await
    }

    async fn item(&self, text: &str) -> Item {
        self.owner
            .item(text.parse::<ItemId>().unwrap())
            .await
            .unwrap()
    }
}

fn names(state: &UploadListState) -> Vec<&str> {
    state.rows.iter().map(|row| row.name.as_str()).collect()
}

fn added(state: &UploadRowState) -> &str {
    match state {
        UploadRowState::Added { item: Some(item) } => item,
        other => panic!("not added: {other:?}"),
    }
}

fn uploading(state: &UploadListState, name: &str) -> bool {
    state
        .rows
        .iter()
        .any(|r| r.name == name && matches!(r.state, UploadRowState::Uploading { .. }))
}

fn upload_of(url: &str) -> UploadId {
    UploadId::parse(url.rsplit('/').next().unwrap()).unwrap()
}

async fn gone(owner: &ApiClient, id: &UploadId) -> bool {
    let deadline = tokio::time::Instant::now() + SOON;
    while tokio::time::Instant::now() < deadline {
        if owner.upload_state(id).await.is_err() {
            return true;
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the upload is gone; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

#[tokio::test]
async fn files_and_a_folder_are_rows_in_order_and_become_items_in_the_inbox() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let two = desk.file("loose/two.bin", 1, 1000);
    let one = desk.file("loose/one.bin", 2, 150_000);
    desk.file("pics/z.png", 3, 100);
    desk.file("pics/b.png", 4, 200);
    desk.file("pics/a.png", 5, 300);
    desk.file("pics/.hidden.png", 6, 400);
    desk.file("pics/.hidden/x.png", 7, 500);
    desk.file("pics/nested/deep/c.png", 8, 600);
    desk.file("pics/nested/b.png", 9, 700);
    let recorder = Arc::new(Recorder::default());
    desk.queue.watch(recorder.clone());

    desk.queue
        .add(vec![two, one, desk.path("pics")], AddOptions::default())
        .unwrap();
    let state = desk.settled(7).await;
    assert_eq!(
        names(&state),
        [
            "two.bin", "one.bin", "a.png", "b.png", "b.png", "c.png", "z.png"
        ]
    );
    let sizes: Vec<u64> = state.rows.iter().map(|r| r.size).collect();
    assert_eq!(sizes, [1000, 150_000, 300, 200, 700, 600, 100]);
    for row in &state.rows {
        let item = desk.item(added(&row.state)).await;
        assert!(item.inbox, "{row:?}");
    }
    assert!(!state.busy);
    assert_eq!(state.batch.files, 7);
    assert_eq!(state.batch.finished, 7);
    assert_eq!(state.batch.failed, 0);
    assert_eq!(state.batch.sent, state.batch.bytes);
    assert_eq!(state.batch.seconds_left, None);
    // The batch ended once, after the state that shows it.
    let until = tokio::time::Instant::now() + SOON;
    while recorder.batches.lock().unwrap().is_empty() {
        assert!(tokio::time::Instant::now() < until);
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the recorder was told the batch ended; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        *recorder.batches.lock().unwrap(),
        [BatchSummary {
            added: 7,
            already_held: 0,
            failed: 0,
            cancelled: 0,
            passed_over: 0
        }]
    );
    let told_at = recorder.told_at.lock().unwrap()[0];
    assert!(!recorder.states.lock().unwrap()[told_at - 1].busy);
    harness.stop().await;
}

#[tokio::test]
async fn a_file_the_library_holds_is_already_held_with_the_first_item() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let first = desk.file("a.bin", 1, 5000);
    let copy = desk.path("copy.bin");
    std::fs::copy(&first, &copy).unwrap();
    desk.queue
        .add(vec![first, copy], AddOptions::default())
        .unwrap();
    let state = desk.settled(2).await;
    let item = added(&state.rows[0].state).to_owned();
    assert_eq!(
        state.rows[1].state,
        UploadRowState::AlreadyHeld { item: Some(item) }
    );
    harness.stop().await;
}

#[tokio::test]
async fn options_put_tags_and_a_collection_on_the_item() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let old = desk
        .owner
        .make_tag(NewTag {
            name: "old".into(),
            parent: None,
        })
        .await
        .unwrap();
    let shelf = desk
        .owner
        .make_collection(NewCollection {
            name: "Shelf".into(),
            parent: None,
            smart: None,
        })
        .await
        .unwrap();
    desk.queue
        .add(
            vec![desk.file("a.bin", 1, 500)],
            AddOptions {
                collections: vec![shelf.id.0],
                tags: vec![
                    TagToAdd::Existing { id: old.id.0 },
                    TagToAdd::New {
                        name: "fresh".into(),
                    },
                ],
                time_zone: Some("Europe/Berlin".into()),
            },
        )
        .unwrap();
    let state = desk.settled(1).await;
    let item = desk.item(added(&state.rows[0].state)).await;
    let mut tags: Vec<_> = item.tags.iter().map(|t| t.name.as_str()).collect();
    tags.sort();
    assert_eq!(tags, ["fresh", "old"]);
    assert_eq!(item.tags.iter().filter(|t| t.id == old.id).count(), 1);
    assert_eq!(item.collections.len(), 1);
    assert_eq!(item.collections[0].id, shelf.id);
    harness.stop().await;
}

#[tokio::test]
async fn a_pasted_picture_is_an_image_item_under_its_name() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let png = bytes_of(9, 3000);
    desk.queue
        .add_image("Pasted 12-00.png".into(), png, AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert_eq!(state.rows[0].name, "Pasted 12-00.png");
    let item = desk.item(added(&state.rows[0].state)).await;
    assert_eq!(item.kind, Kind::Image);
    assert_eq!(
        item.pages[0].versions[0].file_name.as_deref(),
        Some("Pasted 12-00.png")
    );
    harness.stop().await;
}

#[tokio::test]
async fn cancelling_a_waiting_row_removes_it_and_uploads_nothing_of_it() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let patch = desk.hold_patches();
    desk.queue
        .add(
            vec![desk.file("a.bin", 1, 1000), desk.file("b.bin", 2, 1000)],
            AddOptions::default(),
        )
        .unwrap();
    let state = desk
        .until("a is uploading", |s| uploading(s, "a.bin"))
        .await;
    let b = state.rows.iter().find(|r| r.name == "b.bin").unwrap().id;
    assert_eq!(state.rows[1].state, UploadRowState::Waiting);
    desk.queue.cancel(b);
    assert_eq!(names(&desk.queue.state()), ["a.bin"]);
    patch.open();
    let state = desk.settled(1).await;
    assert_eq!(state.batch.files, 1);
    assert_eq!(desk.tap.created.load(Ordering::SeqCst), 1);
    harness.stop().await;
}

#[tokio::test]
async fn cancelling_an_uploading_row_deletes_its_upload_and_cancel_all_leaves_finished_rows() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.queue
        .add(vec![desk.file("done.bin", 1, 1000)], AddOptions::default())
        .unwrap();
    desk.settled(1).await;

    let patch = desk.hold_patches();
    desk.queue
        .add(vec![desk.file("a.bin", 2, 1000)], AddOptions::default())
        .unwrap();
    let state = desk
        .until("a is uploading", |s| uploading(s, "a.bin"))
        .await;
    // The gate counts from the hold: done.bin's PATCH is not among them.
    patch.reached(1).await;
    let first = upload_of(&desk.tap.patched()[1].0);
    assert!(desk.owner.upload_state(&first).await.is_ok());
    let a = state.rows.iter().find(|r| r.name == "a.bin").unwrap().id;
    desk.queue.cancel(a);
    assert_eq!(names(&desk.queue.state()), ["done.bin"]);
    assert!(gone(&desk.owner, &first).await, "the upload is still there");
    // A row being processed or finished is not cancelled.
    desk.queue.cancel(state.rows[0].id);
    assert_eq!(names(&desk.queue.state()), ["done.bin"]);

    // Two more, one uploading and one waiting.
    desk.queue
        .add(
            vec![desk.file("b.bin", 3, 1000), desk.file("c.bin", 4, 1000)],
            AddOptions::default(),
        )
        .unwrap();
    desk.until("b is uploading and c waits", |s| {
        uploading(s, "b.bin") && s.rows.len() == 3
    })
    .await;
    patch.reached(2).await;
    let second = upload_of(&desk.tap.patched()[2].0);
    desk.queue.cancel_all();
    let state = desk.queue.state();
    assert_eq!(names(&state), ["done.bin"]);
    assert!(!state.busy);
    assert_eq!(state.batch.files, 0);
    assert!(gone(&desk.owner, &second).await);
    patch.open();
    harness.stop().await;
}

#[tokio::test]
async fn a_row_that_gets_no_answer_fails_and_a_retry_resumes_it() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.fail_from.store(2, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 300_000)], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NoAnswer,
            can_retry: true
        }
    );
    assert_eq!(state.batch.failed, 1);
    assert_eq!(state.batch.finished, 1);
    let patches = desk.tap.patched().len();

    desk.tap.fail_from.store(usize::MAX, Ordering::SeqCst);
    desk.queue.retry(state.rows[0].id);
    let state = desk.settled(1).await;
    added(&state.rows[0].state);
    assert_eq!((state.batch.files, state.batch.failed), (1, 0));
    assert!(desk.tap.patched()[patches].1 > 0, "it began again at 0");
    // A row that is not failed is left as it is.
    desk.queue.retry(state.rows[0].id);
    assert_eq!(desk.queue.state(), state);
    harness.stop().await;
}

#[tokio::test]
async fn a_commit_whose_answer_is_lost_fails_and_a_retry_ends_with_the_item_it_made() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.lose_commit.store(true, Ordering::SeqCst);
    let mut notices = harness.notices();
    desk.queue
        .add(vec![desk.file("a.bin", 1, 5000)], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    // In the Inbox once it is ready.
    support::next_change(&mut notices).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NoAnswer,
            can_retry: true
        }
    );
    let range = desk
        .owner
        .grid(
            GridPlace::Inbox,
            GridQuery {
                offset: 0,
                limit: Some(10),
                sort: None,
                until: None,
                only: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(range.items.len(), 1);
    desk.queue.retry(state.rows[0].id);
    let state = desk.settled(1).await;
    assert_eq!(added(&state.rows[0].state), range.items[0].id.to_string());
    harness.stop().await;
}

#[tokio::test]
async fn adds_made_while_busy_are_one_batch_and_one_after_it_is_another() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desk.queue.watch(recorder.clone());
    let patch = desk.hold_patches();
    desk.queue
        .add(vec![desk.file("a.bin", 1, 100)], AddOptions::default())
        .unwrap();
    desk.until("a is uploading", |s| uploading(s, "a.bin"))
        .await;
    desk.queue
        .add(vec![desk.file("b.bin", 2, 200)], AddOptions::default())
        .unwrap();
    let state = desk.until("both rows", |s| s.rows.len() == 2).await;
    assert_eq!((state.batch.files, state.batch.bytes), (2, 300));
    patch.open();
    desk.settled(2).await;
    until_batches(&recorder, 1).await;

    desk.queue
        .add(vec![desk.file("c.bin", 3, 100)], AddOptions::default())
        .unwrap();
    let state = desk.settled(3).await;
    assert_eq!((state.batch.files, state.batch.bytes), (1, 100));
    until_batches(&recorder, 2).await;
    no_more_batches(&desk, &recorder, 2).await;
    let batches = recorder.batches.lock().unwrap().clone();
    assert_eq!(
        batches,
        [
            BatchSummary {
                added: 2,
                ..Default::default()
            },
            BatchSummary {
                added: 1,
                ..Default::default()
            }
        ]
    );
    harness.stop().await;
}

/// Rules out a batch beyond the first `n`, which `until_batches` has seen told. Leaves
/// the queue holding one file whose upload is held, so a test calls it last.
///
/// Sentinel: a change made after everything that could end a batch, and its state. A
/// batch is queued by the change that finishes its last row, and `announce`
/// (`upload_queue/mod.rs`) tells a wake's state and then the batches queued by the time
/// it took its snapshot, one wake after another. So `forget_finished` and the state with
/// no rows come first, to be sure the wake that told the `n`th batch is over (any further
/// batch queued before it was taken in that wake or an earlier one, and told in it). Then
/// a file is added with its upload held, which makes a state with one row in a later
/// wake: nothing queued before it is told after it.
async fn no_more_batches(desk: &Desktop, recorder: &Recorder, n: usize) {
    let create = desk.hold_creates();
    desk.queue.forget_finished();
    recorder_has(recorder, "no rows", |s| s.rows.is_empty()).await;
    desk.queue
        .add(
            vec![desk.file("sentinel.bin", 99, 100)],
            AddOptions::default(),
        )
        .unwrap();
    recorder_has(recorder, "the sentinel's row", |s| s.rows.len() == 1).await;
    assert_eq!(recorder.batches.lock().unwrap().len(), n);
    // Held until the queue goes with the test.
    drop(create);
}

/// Waits until the last state the listener was told satisfies `ok`.
async fn recorder_has(recorder: &Recorder, what: &str, ok: impl Fn(&UploadListState) -> bool) {
    let until = tokio::time::Instant::now() + SOON;
    while !recorder.states.lock().unwrap().last().is_some_and(&ok) {
        assert!(tokio::time::Instant::now() < until, "no state with {what}");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the listener's last state; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn forgetting_removes_what_is_finished_and_keeps_what_waits() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.queue
        .add(
            vec![desk.file("done.bin", 1, 100), desk.path("missing.bin")],
            AddOptions::default(),
        )
        .unwrap();
    let state = desk.settled(2).await;
    assert_eq!(
        state.rows[1].state,
        UploadRowState::Failed {
            reason: UploadFailure::Unreadable,
            can_retry: false
        }
    );
    assert_eq!(state.batch.failed, 1);
    let patch = desk.hold_patches();
    desk.queue
        .add(
            vec![desk.file("b.bin", 2, 100), desk.file("c.bin", 3, 100)],
            AddOptions::default(),
        )
        .unwrap();
    desk.until("c waits", |s| s.rows.len() == 4 && uploading(s, "b.bin"))
        .await;
    desk.queue.forget_finished();
    assert_eq!(names(&desk.queue.state()), ["b.bin", "c.bin"]);
    patch.open();
    desk.settled(2).await;
    desk.queue.forget_finished();
    assert!(desk.queue.state().rows.is_empty());
    harness.stop().await;
}

fn node(
    id: CollectionId,
    name: &str,
    parent: Option<CollectionId>,
    path: &[&str],
) -> CollectionNode {
    CollectionNode {
        id: id.0,
        name: name.into(),
        parent: parent.map(|p| p.0),
        path: path.iter().map(|s| s.to_string()).collect(),
    }
}

#[tokio::test]
async fn the_collection_tree_is_the_regular_collections_depth_first() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let make = |name: &str, parent: Option<CollectionId>, smart: bool| {
        let owner = desk.owner.clone();
        let new = NewCollection {
            name: name.into(),
            parent,
            smart: smart.then(|| SmartQuery {
                query: String::new(),
                sort: None,
            }),
        };
        async move { owner.make_collection(new).await.unwrap().id }
    };
    let a = make("A", None, false).await;
    let smart = make("Smart", None, true).await;
    let d = make("D", None, false).await;
    let b = make("B", Some(a), false).await;
    let c = make("C", Some(b), false).await;
    let e = make("E", Some(a), false).await;
    // The server refuses a collection under a smart one, so that case cannot be made.
    let nodes = desk.queue.collection_tree().await.unwrap();
    assert_eq!(
        nodes,
        [
            node(a, "A", None, &[]),
            node(b, "B", Some(a), &["A"]),
            node(c, "C", Some(b), &["A", "B"]),
            node(e, "E", Some(a), &["A"]),
            node(d, "D", None, &[]),
        ]
    );
    assert!(nodes.iter().all(|n| n.id != smart.0));
    harness.stop().await;
}

#[tokio::test]
async fn without_a_library_adding_and_the_tree_say_so() {
    let dir = Scratch::new();
    let store = dir.path().join("device");
    let harness = Harness::local_only(0).await;
    let tcp = harness.tcp();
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
    let queue = core.uploads();
    assert_eq!(
        queue.add(vec!["/nowhere".into()], AddOptions::default()),
        Err(AddError::NoLibrary)
    );
    assert_eq!(
        queue.add_image("a.png".into(), vec![1], AddOptions::default()),
        Err(AddError::NoLibrary)
    );
    assert_eq!(
        queue.collection_tree().await,
        Err(CollectionTreeError::NoLibrary)
    );
    assert!(queue.state().rows.is_empty());
    harness.stop().await;
}

async fn until_batches(recorder: &Recorder, n: usize) {
    let until = tokio::time::Instant::now() + SOON;
    while recorder.batches.lock().unwrap().len() < n {
        assert!(tokio::time::Instant::now() < until, "no batch {n}");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the recorder saw the batches; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_batch_of_cancelled_rows_still_ends_once() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desk.queue.watch(recorder.clone());
    let patch = desk.hold_patches();
    desk.queue
        .add(vec![desk.file("a.bin", 1, 100)], AddOptions::default())
        .unwrap();
    desk.until("a is uploading", |s| uploading(s, "a.bin"))
        .await;
    desk.queue.cancel_all();
    until_batches(&recorder, 1).await;
    no_more_batches(&desk, &recorder, 1).await;
    assert_eq!(
        *recorder.batches.lock().unwrap(),
        [BatchSummary {
            cancelled: 1,
            ..Default::default()
        }]
    );
    patch.open();
    harness.stop().await;
}

#[tokio::test]
async fn a_commit_refused_with_a_5xx_may_have_arrived_and_is_tried_again() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.unavailable_commit.store(true, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 100)], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NoAnswer,
            can_retry: true
        }
    );
    desk.queue.retry(state.rows[0].id);
    let state = desk.settled(1).await;
    added(&state.rows[0].state);
    harness.stop().await;
}

#[tokio::test]
async fn existing_after_a_lost_commit_is_added_only_if_the_upload_was_used_up() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let first = desk.file("a.bin", 1, 100);
    let copy = desk.path("copy.bin");
    std::fs::copy(&first, &copy).unwrap();
    desk.queue.add(vec![first], AddOptions::default()).unwrap();
    let state = desk.settled(1).await;
    let item = added(&state.rows[0].state).to_owned();

    // The commit never reached the server: the upload is still there, and the item the
    // file is in is another's.
    desk.tap.drop_commit.store(true, Ordering::SeqCst);
    desk.queue.add(vec![copy], AddOptions::default()).unwrap();
    let state = desk.settled(2).await;
    assert!(matches!(
        state.rows[1].state,
        UploadRowState::Failed {
            reason: UploadFailure::NoAnswer,
            ..
        }
    ));
    desk.queue.retry(state.rows[1].id);
    let state = desk.settled(2).await;
    assert_eq!(
        state.rows[1].state,
        UploadRowState::AlreadyHeld { item: Some(item) }
    );
    assert_eq!(desk.tap.created.load(Ordering::SeqCst), 2);
    harness.stop().await;
}

#[tokio::test]
async fn an_add_being_read_is_busy_and_joins_the_batch() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.file("pics/b.png", 2, 100);
    desk.file("pics/c.png", 3, 100);
    let a = desk.file("a.bin", 1, 100);
    let pics = desk.path("pics");
    let recorder = Arc::new(Recorder::default());
    // a.bin's upload is held, so the batch cannot end while pics is added.
    let create = desk.hold_creates();
    desk.queue.add(vec![a], AddOptions::default()).unwrap();
    assert!(desk.queue.state().busy);
    desk.queue.watch(recorder.clone());
    create.reached(1).await;
    desk.queue.add(vec![pics], AddOptions::default()).unwrap();
    let state = desk.until("all three rows", |s| s.rows.len() == 3).await;
    assert!(state.busy);
    assert_eq!(state.batch.files, 3);
    create.open();
    desk.until("all three done", |s| s.rows.len() == 3 && !s.busy)
        .await;
    until_batches(&recorder, 1).await;
    // Busy from the first call to the end.
    {
        let states = recorder.states.lock().unwrap();
        let (last, before) = states.split_last().unwrap();
        assert!(before.iter().all(|s| s.busy), "{before:#?}");
        assert!(!last.busy);
    }
    no_more_batches(&desk, &recorder, 1).await;
    assert_eq!(
        *recorder.batches.lock().unwrap(),
        [BatchSummary {
            added: 3,
            ..Default::default()
        }]
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_cancel_while_the_upload_is_being_made_deletes_it() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let create = desk.hold_creates();
    desk.queue
        .add(vec![desk.file("a.bin", 1, 100)], AddOptions::default())
        .unwrap();
    let state = desk
        .until("a is uploading", |s| uploading(s, "a.bin"))
        .await;
    create.reached(1).await;
    desk.queue.cancel(state.rows[0].id);
    assert!(desk.queue.state().rows.is_empty());
    create.open();
    desk.until("the upload is made", |_| {
        !desk.tap.made.lock().unwrap().is_empty()
    })
    .await;
    let made = UploadId::parse(&desk.tap.made.lock().unwrap()[0]).unwrap();
    assert!(gone(&desk.owner, &made).await, "the upload is still there");
    assert!(desk.tap.patched().is_empty());
    harness.stop().await;
}

/// Whether `state` has `n` rows, each processing.
fn all_processing(state: &UploadListState, n: usize) -> bool {
    state.rows.len() == n
        && state
            .rows
            .iter()
            .all(|row| matches!(row.state, UploadRowState::Processing { .. }))
}

/// Tells the event streams that `items` changed, as the server does when it makes an
/// item ready.
fn announce(harness: &Harness, items: Vec<ItemId>) {
    harness
        .state
        .events
        .items_changed(hoard_server::events::ItemsChange {
            items,
            many: false,
            places: vec![hoard_api::Place::All, hoard_api::Place::Inbox],
            device: None,
            hidden: false,
        });
}

/// Waits until the server has made an item ready, and returns it.
async fn made_ready(owner: &ApiClient, notices: &mut hoard_server::events::Subscription) -> ItemId {
    loop {
        for item in support::next_change(notices).await {
            if !owner.item(item).await.unwrap().processing {
                return item;
            }
        }
    }
}

#[tokio::test]
async fn a_committed_row_is_processing_until_its_item_is_ready_and_the_worker_goes_on() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desk.queue.watch(recorder.clone());
    desk.tap.hold_ready.store(true, Ordering::SeqCst);
    desk.queue
        .add(
            vec![desk.file("a.bin", 1, 1000), desk.file("b.bin", 2, 2000)],
            AddOptions::default(),
        )
        .unwrap();
    // b was sent and committed while a waited for its item.
    let state = desk
        .until("both committed and read", |s| {
            all_processing(s, 2)
                && desk.tap.commits.load(Ordering::SeqCst) == 2
                && desk.tap.items_read().len() == 2
        })
        .await;
    assert!(state.busy);
    assert!(state.batch.finishing);
    assert_eq!(state.batch.sent, state.batch.bytes);
    assert_eq!(state.batch.finished, 0);
    // One stream for the library while its rows wait.
    desk.until("the stream is open", |_| {
        desk.tap.streams.load(Ordering::SeqCst) == 1
    })
    .await;
    // A processing row is neither cancelled nor forgotten.
    desk.queue.cancel(state.rows[0].id);
    desk.queue.cancel_all();
    desk.queue.forget_finished();
    let now = desk.queue.state();
    assert_eq!(now.rows, state.rows);
    assert_eq!(now.batch.files, 2);
    assert!(recorder.batches.lock().unwrap().is_empty());

    desk.tap.release_ready();
    let items = desk.tap.items_read();
    announce(&harness, items.clone());
    let state = desk.settled(2).await;
    for (row, item) in state.rows.iter().zip(&items) {
        assert_eq!(
            row.state,
            UploadRowState::Added {
                item: Some(item.to_string())
            }
        );
    }
    assert!(!state.batch.finishing);
    until_batches(&recorder, 1).await;
    assert_eq!(
        *recorder.batches.lock().unwrap(),
        [BatchSummary {
            added: 2,
            ..Default::default()
        }]
    );
    // The batch ended after a state with nothing finishing.
    let told_at = recorder.told_at.lock().unwrap()[0];
    let before = recorder.states.lock().unwrap()[told_at - 1].clone();
    assert!(!before.busy && !before.batch.finishing);
    // None waits: the stream is closed.
    desk.until("the stream is closed", |_| {
        desk.tap.streams.load(Ordering::SeqCst) == 0
    })
    .await;
    harness.stop().await;
}

#[tokio::test]
async fn a_copy_of_a_processing_item_waits_for_it_then_is_already_held() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let first = desk.file("a.bin", 1, 5000);
    let copy = desk.path("copy.bin");
    std::fs::copy(&first, &copy).unwrap();
    desk.tap.hold_ready.store(true, Ordering::SeqCst);
    desk.queue
        .add(vec![first, copy], AddOptions::default())
        .unwrap();
    // Both rows wait for one item.
    desk.until("both committed and the item read", |s| {
        all_processing(s, 2)
            && desk.tap.commits.load(Ordering::SeqCst) == 2
            && desk.tap.items_read().len() == 1
    })
    .await;
    let items = desk.tap.items_read();
    desk.tap.release_ready();
    announce(&harness, items.clone());
    let state = desk.settled(2).await;
    let item = Some(items[0].to_string());
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Added { item: item.clone() }
    );
    assert_eq!(state.rows[1].state, UploadRowState::AlreadyHeld { item });
    harness.stop().await;
}

#[tokio::test]
async fn an_item_ready_before_the_subscription_settles_from_the_read_after_the_commit() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let mut notices = harness.notices();
    // The stream never connects, so no moment but the first read comes.
    desk.tap.hold_open.send_replace(true);
    desk.tap.hold_commit.send_replace(true);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 1000)], AddOptions::default())
        .unwrap();
    let item = made_ready(&desk.owner, &mut notices).await;
    desk.tap.hold_commit.send_replace(false);
    let state = desk.settled(1).await;
    assert_eq!(added(&state.rows[0].state), item.to_string());
    assert_eq!(desk.tap.items_read(), [item]);
    assert_eq!(desk.tap.read_count(), 1);
    assert_eq!(desk.tap.streams.load(Ordering::SeqCst), 0);
    desk.tap.hold_open.send_replace(false);
    harness.stop().await;
}

#[tokio::test]
async fn an_item_purged_while_processing_leaves_its_row_added_with_no_item() {
    let state = gone_while_processing(404).await;
    assert_eq!(state, UploadRowState::Added { item: None });
}

#[tokio::test]
async fn an_item_refused_for_a_reason_this_build_does_not_know_fails_its_row() {
    // The tap's 410 has an empty body: no code.
    let state = gone_while_processing(410).await;
    assert!(
        matches!(
            state,
            UploadRowState::Failed {
                reason: UploadFailure::Refused { status: 410, .. },
                can_retry: false
            }
        ),
        "{state:?}"
    );
}

/// A committed row whose item, while processing, comes to answer `status`: the state it
/// ends in.
async fn gone_while_processing(status: u16) -> UploadRowState {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.hold_ready.store(true, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 1000)], AddOptions::default())
        .unwrap();
    desk.until("committed and read, and the stream open", |s| {
        all_processing(s, 1)
            && desk.tap.items_read().len() == 1
            && desk.tap.streams.load(Ordering::SeqCst) == 1
    })
    .await;
    // Reads of it answer `status` from now on, the next at the stream's drop.
    desk.tap.gone.store(status, Ordering::SeqCst);
    desk.tap.cut.send_replace(true);
    let state = desk.settled(1).await;
    assert_eq!(state.batch.finished, 1);
    desk.tap.cut.send_replace(false);
    harness.stop().await;
    state.rows[0].state.clone()
}

#[tokio::test]
async fn a_waiting_row_settles_once_the_stream_reconnects() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let mut notices = harness.notices();
    desk.tap.hold_ready.store(true, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 1000)], AddOptions::default())
        .unwrap();
    desk.until("committed and read, and the stream open", |s| {
        all_processing(s, 1)
            && desk.tap.read_count() >= 1
            && desk.tap.streams.load(Ordering::SeqCst) == 1
    })
    .await;
    // The server made it ready and said so; the queue was told it is processing.
    let item = made_ready(&desk.owner, &mut notices).await;
    // The stream's next attempt to connect waits, so it makes no `Retrying` after the
    // one for the drop.
    desk.tap.hold_open.send_replace(true);
    let before = desk.tap.read_count();
    // The connection is lost; the server goes on.
    desk.tap.cut.send_replace(true);
    // The read at the drop (begun with no stream open) and every read before it are
    // answered, held, before the hold is let go.
    desk.until("the read at the drop answered", |_| {
        let reads = desk.tap.reads.lock().unwrap();
        reads[before..].iter().any(|(_, live)| *live == 0)
            && desk.tap.answered.load(Ordering::SeqCst) == reads.len()
    })
    .await;
    desk.tap.release_ready();
    desk.tap.cut.send_replace(false);
    assert_eq!(
        desk.queue.state().rows[0].state,
        UploadRowState::Processing { conversion: None }
    );
    let (reads, opened) = (
        desk.tap.read_count(),
        desk.tap.opened.load(Ordering::SeqCst),
    );
    // Now the stream reconnects, and its read settles the row.
    desk.tap.hold_open.send_replace(false);
    let state = desk.settled(1).await;
    assert_eq!(added(&state.rows[0].state), item.to_string());
    assert!(desk.tap.read_count() > reads);
    assert_eq!(desk.tap.opened.load(Ordering::SeqCst), opened + 1);
    harness.stop().await;
}

#[tokio::test]
async fn a_stream_refused_as_revoked_fails_the_waiting_rows() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.hold_ready.store(true, Ordering::SeqCst);
    desk.tap.refuse_stream.store(401, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 1000)], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::DeviceRevoked,
            can_retry: false
        }
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_row_waits_through_a_stream_refused_otherwise() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.hold_ready.store(true, Ordering::SeqCst);
    desk.tap.refuse_stream.store(403, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 1000)], AddOptions::default())
        .unwrap();
    // The first read is made as the row is handed over, and the second at the refusal.
    let state = desk
        .until("read at the refusal, or settled", |s| {
            desk.tap.answered.load(Ordering::SeqCst) >= 2
                || s.rows
                    .iter()
                    .any(|row| matches!(row.state, UploadRowState::Failed { .. }))
        })
        .await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Processing { conversion: None }
    );
    assert_eq!(desk.tap.opened.load(Ordering::SeqCst), 0);
    // The server takes the stream, and the item is ready.
    desk.tap.release_ready();
    desk.tap.refuse_stream.store(0, Ordering::SeqCst);
    let state = desk.settled(1).await;
    added(&state.rows[0].state);
    harness.stop().await;
}

/// Whether the event stream carried a chunk holding `event` and `item`, and the queue has
/// answered a read of an item begun after it: the queue has done with what the event
/// asked, as it handles the stream's updates one after another.
fn told_and_read(tap: &Tap, event: &str, item: ItemId) -> bool {
    let item = item.to_string();
    let reads = tap.read_count();
    let chunks = tap.chunks.lock().unwrap();
    chunks
        .iter()
        .any(|(chunk, before)| chunk.contains(event) && chunk.contains(&item) && reads > *before)
        && tap.answered.load(Ordering::SeqCst) == reads
}

/// Tells the event streams that `item` was refused, as the server does.
fn refuse(harness: &Harness, item: ItemId, reason: hoard_api::RefusalReason) {
    harness
        .state
        .events
        .item_refused(hoard_server::events::Refusal {
            item,
            reason,
            device: None,
            hidden: false,
        });
}

/// Adds `files` with reads of their items held as processing, and waits until the
/// server has made the first one's item ready and the queue has done with every notice
/// of it the stream may carry: none is left to come. Answers the item.
///
/// Whether the server's own notice reaches the stream depends on when the stream
/// connected, so the test sends one of its own after it, naming a marker too, and waits
/// for the queue to have read the item after that one: the stream carries notices in
/// the order published.
async fn held_until_ready(harness: &Harness, desk: &Desktop, files: Vec<String>) -> ItemId {
    let mut notices = harness.notices();
    desk.tap.hold_ready.store(true, Ordering::SeqCst);
    let rows = files.len();
    desk.queue.add(files, AddOptions::default()).unwrap();
    desk.until("committed, read, and the stream open", |s| {
        all_processing(s, rows)
            && desk.tap.read_count() >= 1
            && desk.tap.streams.load(Ordering::SeqCst) == 1
    })
    .await;
    let item = desk.tap.items_read()[0];
    while made_ready(&desk.owner, &mut notices).await != item {}
    let marker = ItemId::new_v7(1, [7; 10]);
    announce(harness, vec![item, marker]);
    desk.until("the marked notice read", |_| {
        told_and_read(&desk.tap, "items_changed", marker)
    })
    .await;
    item
}

const NOTES: &[u8] = b"Notes to self: nothing here is a picture or a sound.\n";

#[tokio::test]
async fn a_text_file_given_on_its_own_is_sent_and_fails_as_not_media() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let notes = desk.path("notes.txt");
    std::fs::write(&notes, NOTES.repeat(20)).unwrap();
    desk.queue.add(vec![notes], AddOptions::default()).unwrap();
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NotMedia,
            can_retry: false
        }
    );
    assert_eq!((state.batch.finished, state.batch.failed), (1, 1));
    assert_eq!(state.batch.passed_over, 0);
    harness.stop().await;
}

#[tokio::test]
async fn a_refusal_the_stream_tells_fails_the_row_with_its_reason_without_a_reconnect() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let item = held_until_ready(&harness, &desk, vec![desk.file("a.png", 1, 1000)]).await;
    let opened = desk.tap.opened.load(Ordering::SeqCst);
    // From now on its reads answer 410, and only the stream's notice makes one.
    desk.tap.refuse_reads("not_media");
    refuse(&harness, item, hoard_api::RefusalReason::NotMedia);
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NotMedia,
            can_retry: false
        }
    );
    assert_eq!((state.batch.finished, state.batch.failed), (1, 1));
    assert_eq!(desk.tap.opened.load(Ordering::SeqCst), opened);
    assert!(told_and_read(&desk.tap, "item_refused", item));
    harness.stop().await;
}

#[tokio::test]
async fn a_copy_waiting_on_a_refused_item_fails_the_same_way() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let first = desk.file("a.png", 1, 1000);
    let copy = desk.path("copy.png");
    std::fs::copy(&first, &copy).unwrap();
    let item = held_until_ready(&harness, &desk, vec![first, copy]).await;
    desk.until("both committed", |_| {
        desk.tap.commits.load(Ordering::SeqCst) == 2
    })
    .await;
    assert_eq!(desk.tap.items_read(), [item]);
    desk.tap.refuse_reads("not_convertible");
    refuse(&harness, item, hoard_api::RefusalReason::NotConvertible);
    let state = desk.settled(2).await;
    for row in &state.rows {
        assert_eq!(
            row.state,
            UploadRowState::Failed {
                reason: UploadFailure::NotConvertible,
                can_retry: false
            }
        );
    }
    assert_eq!(state.batch.failed, 2);
    harness.stop().await;
}

#[tokio::test]
async fn a_row_whose_item_was_refused_while_the_stream_was_down_learns_why_when_it_connects() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    held_until_ready(&harness, &desk, vec![desk.file("a.png", 1, 1000)]).await;
    // The stream's next attempt to connect waits, so it makes no `Retrying` after the
    // one for the drop.
    desk.tap.hold_open.send_replace(true);
    let before = desk.tap.read_count();
    desk.tap.cut.send_replace(true);
    // The read at the drop is answered, as processing.
    desk.until("the read at the drop answered", |_| {
        let reads = desk.tap.reads.lock().unwrap();
        reads[before..].iter().any(|(_, live)| *live == 0)
            && desk.tap.answered.load(Ordering::SeqCst) == reads.len()
    })
    .await;
    // Refused meanwhile: the notice is not seen.
    desk.tap.refuse_reads("not_media");
    desk.tap.cut.send_replace(false);
    assert_eq!(
        desk.queue.state().rows[0].state,
        UploadRowState::Processing { conversion: None }
    );
    let opened = desk.tap.opened.load(Ordering::SeqCst);
    desk.tap.hold_open.send_replace(false);
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NotMedia,
            can_retry: false
        }
    );
    assert_eq!(desk.tap.opened.load(Ordering::SeqCst), opened + 1);
    harness.stop().await;
}

#[tokio::test]
async fn a_reset_on_a_stream_that_never_dropped_reads_the_row_of_a_refused_item() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    held_until_ready(&harness, &desk, vec![desk.file("a.png", 1, 1000)]).await;
    let opened = desk.tap.opened.load(Ordering::SeqCst);
    // No notice tells of the refusal: only a read learns it.
    desk.tap.refuse_reads("not_media");
    desk.tap
        .injected
        .send_modify(|queue| queue.push_back("data: {\"type\":\"reset\"}\n\n".into()));
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NotMedia,
            can_retry: false
        }
    );
    assert_eq!(desk.tap.opened.load(Ordering::SeqCst), opened);
    harness.stop().await;
}

#[tokio::test]
async fn a_row_waits_on_its_own_library_after_another_becomes_active() {
    let (harness, other) = (Harness::local_only(0).await, Harness::start().await);
    let desk = desktop(&harness).await;
    let item = held_until_ready(&harness, &desk, vec![desk.file("a.png", 1, 1000)]).await;
    let link = other
        .owner()
        .invite(InviteRequest {
            name: "Ada".into(),
            role: Role::Viewer,
        })
        .await
        .unwrap()
        .link;
    let paired = desk.core.pair(link, "Phone".into()).await.unwrap();
    assert_eq!(desk.core.state().active, Some(paired.id));
    // A notice that names the item makes the row read it, from the library it is in:
    // the other has no such item.
    let marker = ItemId::new_v7(3, [3; 10]);
    announce(&harness, vec![item, marker]);
    desk.until("the marked notice read", |_| {
        told_and_read(&desk.tap, "items_changed", marker)
    })
    .await;
    assert_eq!(
        desk.queue.state().rows[0].state,
        UploadRowState::Processing { conversion: None }
    );
    desk.tap.release_ready();
    announce(&harness, vec![item]);
    let state = desk.settled(1).await;
    assert_eq!(added(&state.rows[0].state), item.to_string());
    harness.stop().await;
    other.stop().await;
}

#[tokio::test]
async fn a_conversions_progress_shows_on_each_row_waiting_on_its_item_only() {
    use hoard_core::upload_queue::Conversion;
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let first = desk.file("a.png", 1, 1000);
    let copy = desk.path("copy.png");
    std::fs::copy(&first, &copy).unwrap();
    let other = desk.file("b.png", 2, 1000);
    let item = held_until_ready(&harness, &desk, vec![first, copy, other]).await;
    desk.until("all committed and both items read", |_| {
        desk.tap.commits.load(Ordering::SeqCst) == 3 && desk.tap.items_read().len() == 2
    })
    .await;
    let converting = |done| {
        harness
            .state
            .events
            .converting(hoard_server::events::Conversion {
                item,
                page: 1,
                done,
                total: 60_000,
                hidden: false,
            })
    };
    let at = |done_ms| UploadRowState::Processing {
        conversion: Some(Conversion {
            done_ms,
            total_ms: 60_000,
        }),
    };
    let reads_of_item = || {
        desk.tap
            .reads
            .lock()
            .unwrap()
            .iter()
            .filter(|(read, _)| *read == item)
            .count()
    };
    let reads = reads_of_item();
    converting(15_000);
    let state = desk
        .until("the item's rows converting", |s| {
            s.rows[0].state == at(15_000) && s.rows[1].state == at(15_000)
        })
        .await;
    assert_eq!(
        state.rows[2].state,
        UploadRowState::Processing { conversion: None }
    );
    converting(45_000);
    desk.until("further on", |s| {
        s.rows[0].state == at(45_000) && s.rows[1].state == at(45_000)
    })
    .await;
    // A conversion's progress is set with no read of the item.
    assert_eq!(reads_of_item(), reads);
    desk.tap.release_ready();
    announce(&harness, desk.tap.items_read());
    let state = desk.settled(3).await;
    assert_eq!(
        state.rows[1].state,
        UploadRowState::AlreadyHeld {
            item: Some(item.to_string())
        }
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_folders_walk_takes_its_pictures_and_counts_what_it_passed_over() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.file("pics/a.png", 1, 100);
    std::fs::write(desk.path("pics/notes.txt"), NOTES).unwrap();
    desk.queue
        .add(vec![desk.path("pics")], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert_eq!(names(&state), ["a.png"]);
    added(&state.rows[0].state);
    assert_eq!(state.batch.files, 1);
    assert_eq!(state.batch.passed_over, 1);
    harness.stop().await;
}

#[tokio::test]
async fn a_read_that_fails_after_a_refusal_is_owed_until_the_next_update_of_any_kind() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let item = held_until_ready(&harness, &desk, vec![desk.file("a.png", 1, 1000)]).await;
    desk.tap.refuse_reads("not_media");
    // Every read fails until the test says otherwise, so that a stray update (a job
    // event, a connection change) arriving before the next notice cannot make the owed
    // read succeed early; the server never tells the refusal again.
    const MANY: usize = usize::MAX / 2;
    desk.tap.fail_reads.store(MANY, Ordering::SeqCst);
    refuse(&harness, item, hoard_api::RefusalReason::NotMedia);
    desk.until("the refusal's read answered", |_| {
        told_and_read(&desk.tap, "item_refused", item)
    })
    .await;
    assert!(
        desk.tap.fail_reads.load(Ordering::SeqCst) < MANY,
        "the refusal's read failed"
    );
    assert_eq!(
        desk.queue.state().rows[0].state,
        UploadRowState::Processing { conversion: None }
    );
    // Reads work again; a notice of something else is the next update: the owed read is
    // made.
    desk.tap.fail_reads.store(0, Ordering::SeqCst);
    announce(&harness, vec![ItemId::new_v7(2, [9; 10])]);
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NotMedia,
            can_retry: false
        }
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_copy_joining_an_item_being_converted_shows_its_progress_at_once() {
    use hoard_core::upload_queue::Conversion;
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let first = desk.file("a.png", 1, 1000);
    let item = held_until_ready(&harness, &desk, vec![first.clone()]).await;
    let at = UploadRowState::Processing {
        conversion: Some(Conversion {
            done_ms: 15_000,
            total_ms: 60_000,
        }),
    };
    harness
        .state
        .events
        .converting(hoard_server::events::Conversion {
            item,
            page: 1,
            done: 15_000,
            total: 60_000,
            hidden: false,
        });
    desk.until("the row converting", |s| s.rows[0].state == at)
        .await;
    let copy = desk.path("copy.png");
    std::fs::copy(&first, &copy).unwrap();
    desk.queue.add(vec![copy], AddOptions::default()).unwrap();
    desk.until("the copy converting too", |s| {
        s.rows.len() == 2 && s.rows[1].state == at
    })
    .await;
    desk.tap.release_ready();
    announce(&harness, vec![item]);
    let state = desk.settled(2).await;
    assert_eq!(
        state.rows[1].state,
        UploadRowState::AlreadyHeld {
            item: Some(item.to_string())
        }
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_folder_of_nothing_but_text_ends_a_batch_that_says_what_it_passed_over() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desk.queue.watch(recorder.clone());
    std::fs::create_dir_all(desk.path("notes")).unwrap();
    std::fs::write(desk.path("notes/a.txt"), NOTES).unwrap();
    std::fs::write(desk.path("notes/b.txt"), NOTES).unwrap();
    desk.queue
        .add(vec![desk.path("notes")], AddOptions::default())
        .unwrap();
    until_batches(&recorder, 1).await;
    assert_eq!(
        *recorder.batches.lock().unwrap(),
        [BatchSummary {
            passed_over: 2,
            ..Default::default()
        }]
    );
    let state = desk.queue.state();
    assert!(state.rows.is_empty());
    assert_eq!(state.batch.passed_over, 2);
    harness.stop().await;
}

#[tokio::test]
async fn what_is_passed_over_sums_across_a_batch_and_starts_again_at_zero() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let recorder = Arc::new(Recorder::default());
    desk.queue.watch(recorder.clone());
    std::fs::create_dir_all(desk.path("x")).unwrap();
    std::fs::create_dir_all(desk.path("y")).unwrap();
    std::fs::write(desk.path("x/a.txt"), NOTES).unwrap();
    std::fs::write(desk.path("y/b.txt"), NOTES).unwrap();
    std::fs::write(desk.path("y/c.txt"), NOTES).unwrap();
    // a.png's upload is held, so the batch cannot end while the folders are added.
    let create = desk.hold_creates();
    desk.queue
        .add(vec![desk.file("a.png", 1, 100)], AddOptions::default())
        .unwrap();
    create.reached(1).await;
    desk.queue
        .add(vec![desk.path("x")], AddOptions::default())
        .unwrap();
    desk.queue
        .add(vec![desk.path("y")], AddOptions::default())
        .unwrap();
    desk.until("both folders counted", |s| s.batch.passed_over == 3)
        .await;
    create.open();
    desk.settled(1).await;
    until_batches(&recorder, 1).await;
    desk.queue
        .add(vec![desk.file("b.png", 2, 100)], AddOptions::default())
        .unwrap();
    let state = desk.settled(2).await;
    assert_eq!(state.batch.passed_over, 0);
    until_batches(&recorder, 2).await;
    assert_eq!(
        *recorder.batches.lock().unwrap(),
        [
            BatchSummary {
                added: 1,
                passed_over: 3,
                ..Default::default()
            },
            BatchSummary {
                added: 1,
                ..Default::default()
            }
        ]
    );
    harness.stop().await;
}

#[tokio::test]
async fn forgetting_a_failed_row_deletes_the_upload_it_holds() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.fail_from.store(2, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 300_000)], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert!(matches!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NoAnswer,
            ..
        }
    ));
    let made = desk.tap.made.lock().unwrap().clone();
    assert_eq!(made.len(), 1);
    let upload = UploadId::parse(&made[0]).unwrap();
    assert!(desk.owner.upload_state(&upload).await.is_ok());
    desk.queue.forget_finished();
    assert!(desk.queue.state().rows.is_empty());
    assert!(
        gone(&desk.owner, &upload).await,
        "the upload is still there"
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_commit_answered_upload_expired_after_a_lost_commit_uploads_again() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.drop_commit.store(true, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 5000)], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NoAnswer,
            can_retry: true
        }
    );
    desk.tap.expire_commit.store(true, Ordering::SeqCst);
    desk.queue.retry(state.rows[0].id);
    let state = desk.settled(1).await;
    added(&state.rows[0].state);
    assert_eq!(desk.tap.created.load(Ordering::SeqCst), 2);
    harness.stop().await;
}

#[tokio::test]
async fn a_commit_answered_upload_expired_fails_the_row_and_a_retry_makes_a_new_upload() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.expire_commit.store(true, Ordering::SeqCst);
    desk.queue
        .add(vec![desk.file("a.bin", 1, 5000)], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::Interrupted,
            can_retry: true
        }
    );
    desk.queue.retry(state.rows[0].id);
    let state = desk.settled(1).await;
    added(&state.rows[0].state);
    assert_eq!(desk.tap.created.load(Ordering::SeqCst), 2);
    harness.stop().await;
}

#[tokio::test]
async fn a_file_rewritten_during_its_upload_fails_its_row_and_a_retry_sends_the_new_bytes() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    let patch = desk.hold_patches();
    let path = desk.file("a.png", 1, 200_000);
    desk.queue
        .add(vec![path.clone()], AddOptions::default())
        .unwrap();
    // The first chunk is read and held at its PATCH: rewrite the file before the second
    // is read, with another modification time, so the clock's resolution does not matter.
    patch.reached(1).await;
    std::fs::write(&path, bytes_of(2, 200_000)).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .unwrap();
    drop(file);
    patch.open();
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::Unreadable,
            can_retry: true
        }
    );
    let made = desk.tap.made.lock().unwrap().clone();
    assert_eq!(made.len(), 1);
    assert!(
        gone(&desk.owner, &UploadId::parse(&made[0]).unwrap()).await,
        "the upload is still there"
    );

    desk.queue.retry(state.rows[0].id);
    let state = desk.settled(1).await;
    let item = added(&state.rows[0].state).to_owned();
    assert_eq!(desk.tap.created.load(Ordering::SeqCst), 2);
    // The item holds only the new bytes: a copy of them is that item.
    let copy = desk.path("copy.png");
    std::fs::write(&copy, bytes_of(2, 200_000)).unwrap();
    desk.queue.add(vec![copy], AddOptions::default()).unwrap();
    let state = desk.settled(2).await;
    assert_eq!(
        state.rows[1].state,
        UploadRowState::AlreadyHeld { item: Some(item) }
    );
    harness.stop().await;
}

#[tokio::test]
async fn trying_again_over_a_file_changed_since_the_give_up_sends_the_new_bytes_afresh() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.fail_from.store(2, Ordering::SeqCst);
    let path = desk.file("a.png", 1, 300_000);
    desk.queue
        .add(vec![path.clone()], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    assert!(matches!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::NoAnswer,
            can_retry: true
        }
    ));
    let old = UploadId::parse(&desk.tap.made.lock().unwrap()[0]).unwrap();
    assert!(desk.owner.upload_state(&old).await.is_ok());

    // The same length, other bytes, another modification time set outright.
    std::fs::write(&path, bytes_of(2, 300_000)).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .unwrap();
    drop(file);
    desk.tap.fail_from.store(usize::MAX, Ordering::SeqCst);
    desk.queue.retry(state.rows[0].id);
    let state = desk.settled(1).await;
    let item = added(&state.rows[0].state).to_owned();
    assert_eq!(desk.tap.created.load(Ordering::SeqCst), 2);
    assert!(
        gone(&desk.owner, &old).await,
        "the old upload is still there"
    );
    let copy = desk.path("copy.png");
    std::fs::write(&copy, bytes_of(2, 300_000)).unwrap();
    desk.queue.add(vec![copy], AddOptions::default()).unwrap();
    let state = desk.settled(2).await;
    assert_eq!(
        state.rows[1].state,
        UploadRowState::AlreadyHeld { item: Some(item) }
    );
    harness.stop().await;
}

#[tokio::test]
async fn trying_again_over_a_deleted_file_fails_the_row_and_deletes_its_upload() {
    let harness = Harness::local_only(0).await;
    let desk = desktop(&harness).await;
    desk.tap.fail_from.store(2, Ordering::SeqCst);
    let path = desk.file("a.png", 1, 300_000);
    desk.queue
        .add(vec![path.clone()], AddOptions::default())
        .unwrap();
    let state = desk.settled(1).await;
    let old = UploadId::parse(&desk.tap.made.lock().unwrap()[0]).unwrap();
    assert!(desk.owner.upload_state(&old).await.is_ok());
    std::fs::remove_file(&path).unwrap();
    desk.queue.retry(state.rows[0].id);
    let state = desk.settled(1).await;
    assert_eq!(
        state.rows[0].state,
        UploadRowState::Failed {
            reason: UploadFailure::Unreadable,
            can_retry: false
        }
    );
    assert!(gone(&desk.owner, &old).await, "the upload is still there");
    harness.stop().await;
}
