//! The upload list view-model, against a real `hoard-server`, with faults and holds
//! injected by a wrapper around the real client.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{CollectionId, GridQuery, Item, ItemId, Kind, NewCollection, NewTag, SmartQuery};
use hoard_core::api::{ApiClient, GridPlace};
use hoard_core::http::testing::{At, GatedClient, RequestGate};
use hoard_core::http::{
    HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, OpenResponse, ReqwestHttpClient,
    StreamTimeouts,
};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::upload_queue::{
    AddError, AddOptions, BatchSummary, CollectionNode, CollectionTreeError, TagToAdd,
    UploadFailure, UploadListState, UploadListener, UploadQueue, UploadRowState,
};
use hoard_core::uploads::{UploadId, UploadSettings};

mod support;
use support::Harness;
use support::scratch::Scratch;

const SOON: Duration = Duration::from_secs(10);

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
}

impl Tap {
    fn new(harness: &Harness) -> Arc<Tap> {
        Arc::new(Tap {
            inner: GatedClient::new(Arc::new(ReqwestHttpClient::unix_socket(&harness.socket))),
            fail_from: AtomicUsize::new(usize::MAX),
            patches: AtomicUsize::new(0),
            lose_commit: AtomicBool::new(false),
            log: Mutex::default(),
            created: AtomicUsize::new(0),
            made: Mutex::default(),
            unavailable_commit: AtomicBool::new(false),
            drop_commit: AtomicBool::new(false),
        })
    }

    fn patched(&self) -> Vec<(String, u64)> {
        self.log.lock().unwrap().clone()
    }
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
            _ => {}
        }
        tap.inner.send(request, timeout).await
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.0.inner.open(request, timeouts).await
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
    _core: Arc<HoardCore>,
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
        _core: core,
        _dir: dir,
    }
}

/// Bytes that differ with `seed`, so that no two files are one.
fn bytes_of(seed: u8, length: usize) -> Vec<u8> {
    (0..length)
        .map(|i| (i * 7 + i / 251) as u8 ^ seed.wrapping_mul(37))
        .collect()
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
        UploadRowState::Added { item } => item,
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
    for _ in 0..200 {
        if owner.upload_state(id).await.is_err() {
            return true;
        }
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
    desk.file("pics/z.bin", 3, 10);
    desk.file("pics/b.bin", 4, 20);
    desk.file("pics/a.bin", 5, 30);
    desk.file("pics/.hidden.bin", 6, 40);
    desk.file("pics/.hidden/x.bin", 7, 50);
    desk.file("pics/nested/deep/c.bin", 8, 60);
    desk.file("pics/nested/b.bin", 9, 70);
    let recorder = Arc::new(Recorder::default());
    desk.queue.watch(recorder.clone());

    desk.queue
        .add(vec![two, one, desk.path("pics")], AddOptions::default())
        .unwrap();
    let state = desk.settled(7).await;
    assert_eq!(
        names(&state),
        [
            "two.bin", "one.bin", "a.bin", "b.bin", "b.bin", "c.bin", "z.bin"
        ]
    );
    let sizes: Vec<u64> = state.rows.iter().map(|r| r.size).collect();
    assert_eq!(sizes, [1000, 150_000, 30, 20, 70, 60, 10]);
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
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        *recorder.batches.lock().unwrap(),
        [BatchSummary {
            added: 7,
            already_held: 0,
            failed: 0,
            cancelled: 0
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
    let range = desk
        .owner
        .grid(
            GridPlace::Inbox,
            GridQuery {
                offset: 0,
                limit: 10,
                sort: None,
                until: None,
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
            vec![desk.file("sentinel.bin", 99, 10)],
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
    desk.file("pics/b.bin", 2, 100);
    desk.file("pics/c.bin", 3, 100);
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
