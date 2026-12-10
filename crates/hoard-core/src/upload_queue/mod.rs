//! The upload list view-model: files, folders and pasted pictures going up one at a time
//! and committed as items (docs/design/interaction.md, "The upload list"; docs/design/
//! core.md, "Bindings").
//!
//! One model for the core's life. `add` hands what the user gave to a task that reads
//! folders and appends rows in the order of the calls; a second task, the worker, takes
//! the first waiting row, sends it with the core's [`Uploader`] and commits it. Each row
//! keeps the client of the library it was added to. Nothing is kept on disk.

use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Instant;

use hoard_api::{CollectionId, CollectionKind, CollectionSummary, CollectionsQuery, CommitRequest};
use tokio::sync::{Notify, mpsc};

use crate::api::{ApiClient, ClientError};
use crate::libraries::Shared;
use crate::listener::{ListenerError, Listeners};
use crate::runtime::{Core, Task, TaskFailed};
use crate::uploads::{
    FileSource, UploadError, UploadId, UploadMetadata, UploadSettings, UploadSource, Uploader,
};

mod estimate;
mod records;
mod walk;

use estimate::Estimator;
pub use records::{
    AddError, AddOptions, BatchProgress, BatchSummary, CollectionNode, CollectionTreeError,
    TagToAdd, UploadFailure, UploadListState, UploadRow, UploadRowState,
};
use records::{
    commit_may_have_arrived, failure_of_client, failure_of_upload, state_of_commit,
    upload_not_found,
};

/// The most collections one request asks for.
const PAGE: u32 = 500;

impl From<TaskFailed> for CollectionTreeError {
    fn from(failed: TaskFailed) -> Self {
        CollectionTreeError::Failed {
            detail: failed.to_string(),
        }
    }
}

/// Told the state when it is first watched and after each change, and each batch's end.
/// Called on a core thread, one call at a time, never with a lock of the view-model held.
/// A state may be skipped when changes come quickly, but an older one never follows a
/// newer.
#[uniffi::export(foreign)]
pub trait UploadListener: Send + Sync {
    fn on_change(&self, state: UploadListState) -> Result<(), ListenerError>;
    /// Once per batch, when nothing is left waiting, uploading or being processed; after
    /// the state that shows it.
    fn on_batch_finished(&self, batch: BatchSummary) -> Result<(), ListenerError>;
}

/// Where a row's bytes come from.
#[derive(Clone)]
enum Source {
    Path(PathBuf),
    /// A pasted picture, as PNG.
    Image(Arc<Vec<u8>>),
}

struct ImageSource(Arc<Vec<u8>>);

#[async_trait::async_trait]
impl UploadSource for ImageSource {
    fn length(&self) -> u64 {
        self.0.len() as u64
    }

    async fn read(&self, offset: u64, max: usize) -> std::io::Result<Vec<u8>> {
        let start = (offset as usize).min(self.0.len());
        let end = start.saturating_add(max).min(self.0.len());
        Ok(self.0[start..end].to_vec())
    }
}

struct Row {
    id: u64,
    name: String,
    size: u64,
    state: UploadRowState,
    source: Source,
    options: Arc<AddOptions>,
    client: ApiClient,
    /// The upload made for it on the server, until it is committed or gone.
    upload: Option<UploadId>,
    /// A commit of it may have reached the server, though its answer did not.
    commit_lost: bool,
    /// Its place in the queue: the first waiting row with the least goes first.
    order: u64,
    /// The batch it counts in.
    batch: u64,
}

impl Row {
    fn waiting(&self) -> bool {
        matches!(self.state, UploadRowState::Waiting)
    }

    fn unfinished(&self) -> bool {
        matches!(
            self.state,
            UploadRowState::Waiting | UploadRowState::Uploading { .. } | UploadRowState::Processing
        )
    }
}

#[derive(Default)]
struct Batch {
    files: u32,
    finished: u32,
    failed: u32,
    added: u32,
    already_held: u32,
    cancelled: u32,
    bytes: u64,
    /// The sizes of the rows finished or failed.
    done_bytes: u64,
    /// Whether `on_batch_finished` was queued for it.
    announced: bool,
}

struct Data {
    rows: Vec<Row>,
    next_row: u64,
    next_order: u64,
    /// Counts the changes, from 1.
    version: u64,
    batch_no: u64,
    batch: Batch,
    estimator: Estimator,
    last_sent: u64,
    /// Batches ended, not yet told.
    pending: Vec<BatchSummary>,
    settings: UploadSettings,
    /// The row the worker is on, and what stops it.
    current: Option<(u64, Arc<Notify>)>,
}

impl Data {
    fn busy(&self) -> bool {
        self.rows.iter().any(Row::unfinished)
    }

    fn row_mut(&mut self, id: u64) -> Option<&mut Row> {
        self.rows.iter_mut().find(|row| row.id == id)
    }

    /// Bytes of the batch sent: those of the rows done, and how far the one on its way is.
    fn sent(&self) -> u64 {
        self.batch.done_bytes
            + self
                .rows
                .iter()
                .filter(|row| row.batch == self.batch_no)
                .map(|row| match row.state {
                    UploadRowState::Uploading { sent } => sent,
                    UploadRowState::Processing => row.size,
                    _ => 0,
                })
                .sum::<u64>()
    }

    fn start_batch(&mut self) {
        self.batch_no += 1;
        self.batch = Batch::default();
        self.estimator.reset();
        self.last_sent = 0;
        self.estimator.record(Instant::now(), 0);
    }

    /// Counts a row that is finished or failed.
    fn count_done(&mut self, size: u64, state: &UploadRowState) {
        self.batch.finished += 1;
        self.batch.done_bytes += size;
        match state {
            UploadRowState::Added { .. } => self.batch.added += 1,
            UploadRowState::AlreadyHeld { .. } => self.batch.already_held += 1,
            UploadRowState::Failed { .. } => self.batch.failed += 1,
            _ => {}
        }
    }

    /// Settles a row of the batch into `state`, which is not one of waiting, uploading
    /// or processing. `false` if the row is gone.
    fn settle(&mut self, id: u64, state: UploadRowState) -> bool {
        let Some(row) = self.row_mut(id) else {
            return false;
        };
        row.state = state.clone();
        let size = row.size;
        if !matches!(state, UploadRowState::Failed { .. }) {
            row.upload = None;
            row.commit_lost = false;
        }
        self.count_done(size, &state);
        true
    }

    fn view(&self) -> UploadListState {
        let busy = self.busy();
        let sent = self.sent();
        UploadListState {
            rows: self
                .rows
                .iter()
                .map(|row| UploadRow {
                    id: row.id,
                    name: row.name.clone(),
                    size: row.size,
                    state: row.state.clone(),
                })
                .collect(),
            batch: BatchProgress {
                files: self.batch.files,
                finished: self.batch.finished,
                failed: self.batch.failed,
                bytes: self.batch.bytes,
                sent,
                seconds_left: busy
                    .then(|| {
                        self.estimator
                            .seconds_left(self.batch.bytes.saturating_sub(sent))
                    })
                    .flatten(),
            },
            busy,
        }
    }

    /// After any change: counts it, feeds the estimate, and queues the end of the batch.
    fn changed(&mut self) {
        self.version += 1;
        let sent = self.sent();
        if sent != self.last_sent {
            self.last_sent = sent;
            self.estimator.record(Instant::now(), sent);
        }
        if !self.busy() && !self.batch.announced {
            self.batch.announced = true;
            if self.batch.files > 0 {
                self.pending.push(BatchSummary {
                    added: self.batch.added,
                    already_held: self.batch.already_held,
                    failed: self.batch.failed,
                    cancelled: self.batch.cancelled,
                });
            }
        }
    }
}

/// One file to become a row.
struct NewRow {
    name: String,
    size: u64,
    /// `None`: it could not be read.
    source: Option<Source>,
}

/// What the adding task is asked.
enum Request {
    Paths {
        client: ApiClient,
        paths: Vec<String>,
        options: Arc<AddOptions>,
    },
    Image {
        client: ApiClient,
        name: String,
        png: Vec<u8>,
        options: Arc<AddOptions>,
    },
}

/// What the worker needs of the row it took.
struct Job {
    id: u64,
    name: String,
    source: Source,
    options: Arc<AddOptions>,
    client: ApiClient,
    upload: Option<UploadId>,
    commit_lost: bool,
    settings: UploadSettings,
}

struct Inner {
    core: Arc<Core>,
    shared: Arc<Shared>,
    data: Mutex<Data>,
    listeners: Listeners<dyn UploadListener>,
    /// Wakes the notifier.
    wake: Notify,
    /// Wakes the worker.
    work: Notify,
}

impl Inner {
    /// Changes the data under its lock, then announces the change.
    fn change<R>(&self, change: impl FnOnce(&mut Data) -> R) -> R {
        let mut data = self.data.lock().expect("upload lock");
        let result = change(&mut data);
        data.changed();
        drop(data);
        self.wake.notify_one();
        result
    }

    /// Tells the listeners, one call at a time, for as long as the model lives.
    async fn announce(self: Arc<Self>) {
        loop {
            self.wake.notified().await;
            let (version, view, ended) = {
                let mut data = self.data.lock().expect("upload lock");
                (data.version, data.view(), std::mem::take(&mut data.pending))
            };
            self.listeners
                .notify(version, |listener| listener.on_change(view.clone()));
            for summary in ended {
                self.listeners
                    .notify_all(|listener| listener.on_batch_finished(summary));
            }
        }
    }

    /// Appends rows for what `request` gave, in one change.
    fn append(&self, client: &ApiClient, options: &Arc<AddOptions>, new: Vec<NewRow>) {
        if new.is_empty() {
            return;
        }
        self.change(|data| {
            if !data.busy() {
                data.start_batch();
            }
            for new in new {
                let id = data.next_row;
                data.next_row += 1;
                let order = data.next_order;
                data.next_order += 1;
                let state = match new.source {
                    Some(_) => UploadRowState::Waiting,
                    None => UploadRowState::Failed {
                        reason: UploadFailure::Unreadable,
                        can_retry: false,
                    },
                };
                data.batch.files += 1;
                data.batch.bytes += new.size;
                if matches!(state, UploadRowState::Failed { .. }) {
                    data.count_done(new.size, &state);
                }
                let batch = data.batch_no;
                data.rows.push(Row {
                    id,
                    name: new.name,
                    size: new.size,
                    state,
                    source: new.source.unwrap_or(Source::Path(PathBuf::new())),
                    options: options.clone(),
                    client: client.clone(),
                    upload: None,
                    commit_lost: false,
                    order,
                    batch,
                });
            }
        });
        self.work.notify_one();
    }

    /// Takes the first waiting row to work on.
    fn take_next(&self) -> Option<(Job, Arc<Notify>)> {
        let mut data = self.data.lock().expect("upload lock");
        let settings = data.settings;
        let row = data
            .rows
            .iter_mut()
            .filter(|row| row.waiting())
            .min_by_key(|row| row.order)?;
        row.state = UploadRowState::Uploading { sent: 0 };
        let job = Job {
            id: row.id,
            name: row.name.clone(),
            source: row.source.clone(),
            options: row.options.clone(),
            client: row.client.clone(),
            upload: row.upload.clone(),
            commit_lost: row.commit_lost,
            settings,
        };
        let cancel = Arc::new(Notify::new());
        data.current = Some((job.id, cancel.clone()));
        data.changed();
        drop(data);
        self.wake.notify_one();
        Some((job, cancel))
    }

    /// Runs `update` on a row, if it is still there.
    fn on_row(&self, id: u64, update: impl FnOnce(&mut Row)) -> bool {
        self.change(|data| match data.row_mut(id) {
            Some(row) => {
                update(row);
                true
            }
            None => false,
        })
    }

    fn keep_upload(&self, id: u64, upload: Option<UploadId>) -> bool {
        self.on_row(id, |row| row.upload = upload)
    }

    fn note_sent(&self, id: u64, sent: u64) {
        self.on_row(id, |row| {
            if matches!(row.state, UploadRowState::Uploading { .. }) {
                row.state = UploadRowState::Uploading { sent };
            }
        });
    }

    fn start_processing(&self, id: u64) -> bool {
        self.on_row(id, |row| row.state = UploadRowState::Processing)
    }

    fn start_again(&self, id: u64) -> bool {
        self.on_row(id, |row| row.state = UploadRowState::Uploading { sent: 0 })
    }

    fn finish(&self, id: u64, state: UploadRowState) {
        self.change(|data| data.settle(id, state));
    }

    fn fail(&self, id: u64, reason: UploadFailure, can_retry: bool) {
        self.finish(id, UploadRowState::Failed { reason, can_retry });
    }

    /// Takes the worker off its row, when it is on `id`.
    fn release(&self, id: u64) {
        let mut data = self.data.lock().expect("upload lock");
        if data.current.as_ref().is_some_and(|(row, _)| *row == id) {
            data.current = None;
        }
    }

    /// Removes the rows among `ids` that are waiting or uploading; the worker is told to
    /// leave one it is on, and the uploads they made are deleted from the server.
    fn cancel_rows(&self, pick: impl Fn(&Row) -> bool) {
        let mut stale = Vec::new();
        self.change(|data| {
            let mut kept = Vec::new();
            for row in std::mem::take(&mut data.rows) {
                let mine = matches!(
                    row.state,
                    UploadRowState::Waiting | UploadRowState::Uploading { .. }
                ) && pick(&row);
                if !mine {
                    kept.push(row);
                    continue;
                }
                data.batch.files -= 1;
                data.batch.bytes -= row.size;
                data.batch.cancelled += 1;
                if let Some((current, cancel)) = &data.current
                    && *current == row.id
                {
                    cancel.notify_one();
                }
                if let Some(upload) = row.upload {
                    stale.push((row.client, upload));
                }
            }
            data.rows = kept;
        });
        for (client, upload) in stale {
            self.core.spawn_detached(async move {
                let _ = client.terminate_upload(&upload).await;
            });
        }
    }
}

/// Runs `work` until it ends or `cancel` is told; `None` when cancelled. Without tokio's
/// select, which the Android build does not have.
async fn unless_cancelled<F: Future>(work: F, cancel: &Notify) -> Option<F::Output> {
    let mut work = pin!(work);
    let mut cancelled = pin!(cancel.notified());
    std::future::poll_fn(|cx| {
        if cancelled.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        work.as_mut().poll(cx).map(Some)
    })
    .await
}

/// The worker: one row at a time, for as long as the model lives.
async fn work(inner: Arc<Inner>) {
    loop {
        let Some((job, cancel)) = inner.take_next() else {
            inner.work.notified().await;
            continue;
        };
        let id = job.id;
        let _ = unless_cancelled(process(&inner, job), &cancel).await;
        inner.release(id);
    }
}

/// Sends a row's file and commits it, noting each step on the row. Each step is dropped
/// when the row is gone, which is how a cancel ends it.
async fn process(inner: &Inner, job: Job) {
    let id = job.id;
    let source: Box<dyn UploadSource> = match &job.source {
        Source::Path(path) => match FileSource::open(path) {
            Ok(file) => Box::new(file),
            Err(_) => return inner.fail(id, UploadFailure::Unreadable, false),
        },
        Source::Image(bytes) => Box::new(ImageSource(bytes.clone())),
    };
    let metadata = UploadMetadata {
        filename: Some(job.name.clone()),
        filetype: matches!(job.source, Source::Image(_)).then(|| "image/png".to_owned()),
    };
    let uploader = Uploader::with_settings(job.client.clone(), job.settings);
    let mut upload = job.upload;
    let after_lost_commit = job.commit_lost;
    let mut restarted = false;
    loop {
        let upload_id = match upload.take() {
            Some(upload_id) => upload_id,
            None => match uploader.create(&*source, &metadata).await {
                Ok(upload_id) => {
                    if !inner.keep_upload(id, Some(upload_id.clone())) {
                        return;
                    }
                    upload_id
                }
                Err(error) => {
                    let (reason, can_retry) = failure_of_upload(&error);
                    return inner.fail(id, reason, can_retry);
                }
            },
        };
        let sent = uploader
            .send(&upload_id, &*source, &|progress| {
                inner.note_sent(id, progress.sent)
            })
            .await;
        match sent {
            Ok(()) => {}
            // The commit that was lost made the upload into its item: upload again, to
            // find that item.
            Err(UploadError::Gone) if after_lost_commit && !restarted => {
                restarted = true;
                if !inner.keep_upload(id, None) || !inner.start_again(id) {
                    return;
                }
                continue;
            }
            Err(error) => {
                if error == UploadError::Gone {
                    inner.keep_upload(id, None);
                }
                let (reason, can_retry) = failure_of_upload(&error);
                return inner.fail(id, reason, can_retry);
            }
        }
        if !inner.start_processing(id) {
            return;
        }
        let request = CommitRequest {
            uploads: vec![upload_id.to_string()],
            tags: job.options.tags.iter().map(TagToAdd::choice).collect(),
            collections: job
                .options
                .collections
                .iter()
                .map(|c| CollectionId(*c))
                .collect(),
            time_zone: job.options.time_zone.clone(),
        };
        match job.client.commit(request).await {
            Ok(committed) => {
                return inner.finish(id, state_of_commit(&committed, after_lost_commit));
            }
            Err(error) if upload_not_found(&error) => {
                if after_lost_commit && !restarted {
                    restarted = true;
                    if !inner.keep_upload(id, None) || !inner.start_again(id) {
                        return;
                    }
                    continue;
                }
                inner.keep_upload(id, None);
                return inner.fail(id, UploadFailure::Interrupted, true);
            }
            Err(error) => {
                if commit_may_have_arrived(&error) {
                    inner.on_row(id, |row| row.commit_lost = true);
                }
                let (reason, can_retry) = failure_of_client(&error);
                return inner.fail(id, reason, can_retry);
            }
        }
    }
}

/// Reads folders and appends rows, for each request in the order made.
async fn adding(inner: Arc<Inner>, mut requests: mpsc::UnboundedReceiver<Request>) {
    while let Some(request) = requests.recv().await {
        match request {
            Request::Paths {
                client,
                paths,
                options,
            } => {
                let found = tokio::task::spawn_blocking(move || walk::walk(&paths))
                    .await
                    .unwrap_or_default();
                let rows = found
                    .into_iter()
                    .map(|found| NewRow {
                        name: found.name,
                        size: found.size,
                        source: found.path.map(Source::Path),
                    })
                    .collect();
                inner.append(&client, &options, rows);
            }
            Request::Image {
                client,
                name,
                png,
                options,
            } => {
                let row = NewRow {
                    name,
                    size: png.len() as u64,
                    source: Some(Source::Image(Arc::new(png))),
                };
                inner.append(&client, &options, vec![row]);
            }
        }
    }
}

/// The upload list view-model.
#[derive(uniffi::Object)]
pub struct UploadQueue {
    // Stop the tasks when the model is dropped, before the runtime goes.
    _announcer: Task,
    _worker: Task,
    _adder: Task,
    inner: Arc<Inner>,
    requests: mpsc::UnboundedSender<Request>,
}

impl UploadQueue {
    pub(crate) fn new(core: Arc<Core>, shared: Arc<Shared>) -> Arc<UploadQueue> {
        let mut data = Data {
            rows: Vec::new(),
            next_row: 1,
            next_order: 0,
            version: 1,
            batch_no: 0,
            batch: Batch::default(),
            estimator: Estimator::default(),
            last_sent: 0,
            pending: Vec::new(),
            settings: UploadSettings::default(),
            current: None,
        };
        data.batch.announced = true;
        let inner = Arc::new(Inner {
            core: core.clone(),
            shared,
            data: Mutex::new(data),
            listeners: Listeners::default(),
            wake: Notify::new(),
            work: Notify::new(),
        });
        let (requests, receiver) = mpsc::unbounded_channel();
        Arc::new(UploadQueue {
            _announcer: core.spawn(inner.clone().announce()),
            _worker: core.spawn(work(inner.clone())),
            _adder: core.spawn(adding(inner.clone(), receiver)),
            inner,
            requests,
        })
    }

    /// How uploads are sent, for tests that want small chunks and short waits. Applies
    /// from the next file.
    pub fn set_upload_settings(&self, settings: UploadSettings) {
        self.inner.data.lock().expect("upload lock").settings = settings;
    }

    fn client(&self) -> Result<ApiClient, AddError> {
        self.inner
            .shared
            .active()
            .and_then(|active| active.client)
            .ok_or(AddError::NoLibrary)
    }
}

#[uniffi::export]
impl UploadQueue {
    pub fn state(&self) -> UploadListState {
        self.inner.data.lock().expect("upload lock").view()
    }

    /// Calls `listener` with the current state, then with each change and each batch's
    /// end. The id stops it.
    pub fn watch(&self, listener: Arc<dyn UploadListener>) -> u64 {
        let id = self.inner.listeners.add(listener);
        self.inner.wake.notify_one();
        id
    }

    pub fn unwatch(&self, id: u64) {
        self.inner.listeners.remove(id);
    }

    /// Adds files and folders, in any mix; returns at once. Folders are read through on a
    /// blocking thread before their rows appear, the files of each by name, those whose
    /// names start with a dot left out. Files go to the library active now.
    pub fn add(&self, paths: Vec<String>, options: AddOptions) -> Result<(), AddError> {
        let client = self.client()?;
        let _ = self.requests.send(Request::Paths {
            client,
            paths,
            options: Arc::new(options),
        });
        Ok(())
    }

    /// Adds a pasted picture: its bytes, as PNG, under the name the app gives it.
    pub fn add_image(
        &self,
        name: String,
        png: Vec<u8>,
        options: AddOptions,
    ) -> Result<(), AddError> {
        let client = self.client()?;
        let _ = self.requests.send(Request::Image {
            client,
            name,
            png,
            options: Arc::new(options),
        });
        Ok(())
    }

    /// Removes a waiting row, or one being sent, whose upload is deleted from the server.
    /// A row in any other state is left.
    pub fn cancel(&self, row: u64) {
        self.inner.cancel_rows(|r| r.id == row);
    }

    /// Cancels every waiting and uploading row.
    pub fn cancel_all(&self) {
        self.inner.cancel_rows(|_| true);
    }

    /// Puts a failed row that can be tried again at the end of the queue.
    pub fn retry(&self, row: u64) {
        let moved = self.inner.change(|data| {
            let Some(index) = data.rows.iter().position(|r| {
                r.id == row
                    && matches!(
                        r.state,
                        UploadRowState::Failed {
                            can_retry: true,
                            ..
                        }
                    )
            }) else {
                return false;
            };
            if !data.busy() {
                data.start_batch();
            }
            let order = data.next_order;
            data.next_order += 1;
            let batch_no = data.batch_no;
            let (size, before) = (data.rows[index].size, data.rows[index].batch);
            if before == batch_no {
                data.batch.finished -= 1;
                data.batch.failed -= 1;
                data.batch.done_bytes -= size;
            } else {
                data.batch.files += 1;
                data.batch.bytes += size;
            }
            let row = &mut data.rows[index];
            row.state = UploadRowState::Waiting;
            row.order = order;
            row.batch = batch_no;
            true
        });
        if moved {
            self.inner.work.notify_one();
        }
    }

    /// Removes the rows that are added, already held or failed.
    pub fn forget_finished(&self) {
        self.inner.change(|data| data.rows.retain(Row::unfinished));
    }

    /// The active library's regular collections, read whole: depth first, each level in
    /// its manual order.
    pub async fn collection_tree(&self) -> Result<Vec<CollectionNode>, CollectionTreeError> {
        let client = self
            .inner
            .shared
            .active()
            .and_then(|active| active.client)
            .ok_or(CollectionTreeError::NoLibrary)?;
        self.inner
            .core
            .run(async move {
                let mut out = Vec::new();
                read_level(&client, None, &mut Vec::new(), &mut out).await?;
                Ok::<_, CollectionTreeError>(out)
            })
            .await?
    }
}

/// Every collection under `parent`, a page at a time on one snapshot.
async fn children(
    client: &ApiClient,
    parent: Option<CollectionId>,
) -> Result<Vec<CollectionSummary>, ClientError> {
    let mut all = Vec::new();
    let mut until = None;
    loop {
        let range = client
            .collections(CollectionsQuery {
                parent,
                offset: all.len() as u32,
                limit: PAGE,
                until,
            })
            .await?;
        until = range.until;
        let got = range.collections.len();
        all.extend(range.collections);
        if got == 0 || all.len() as u64 >= range.total {
            return Ok(all);
        }
    }
}

/// Adds the regular collections under `parent`, and theirs, to `out`. A smart collection
/// is read through but left out.
fn read_level<'a>(
    client: &'a ApiClient,
    parent: Option<CollectionId>,
    path: &'a mut Vec<String>,
    out: &'a mut Vec<CollectionNode>,
) -> std::pin::Pin<Box<dyn Future<Output = Result<(), CollectionTreeError>> + Send + 'a>> {
    Box::pin(async move {
        for child in children(client, parent).await? {
            match child.kind {
                CollectionKind::Regular => out.push(CollectionNode {
                    id: child.id.0,
                    name: child.name.clone(),
                    parent: parent.map(|p| p.0),
                    path: path.clone(),
                }),
                CollectionKind::Smart => {}
                CollectionKind::Unknown => continue,
            }
            path.push(child.name);
            read_level(client, Some(child.id), path, out).await?;
            path.pop();
        }
        Ok(())
    })
}
