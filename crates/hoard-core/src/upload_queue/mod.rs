//! The upload list view-model: files, folders and pasted pictures going up one at a time
//! and committed as items (docs/design/interaction.md, "The upload list"; docs/design/
//! core.md, "Bindings").
//!
//! One model for the core's life. `add` hands what the user gave to a task that reads
//! folders and appends rows in the order of the calls; a second task, the worker, takes
//! the first waiting row, sends it with the core's [`Uploader`] and commits it, then hands
//! it to the waiter of its library (`wait`) until its item is ready. Each row keeps the
//! client of the library it was added to. Nothing is kept on disk.

use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;
use std::time::Instant;

use hoard_api::{
    CollectionId, CollectionKind, CollectionSummary, CollectionsQuery, CommitRequest, ItemId,
};
use tokio::sync::{Notify, mpsc, oneshot};

use crate::api::{ApiClient, ClientError};
use crate::events::shared::Key;
use crate::libraries::Shared;
use crate::listener::{ListenerError, Listeners};
use crate::runtime::{Core, Task, TaskFailed};
use crate::uploads::{
    FileSource, UploadError, UploadId, UploadMetadata, UploadSettings, UploadSource, Uploader,
};

mod estimate;
mod records;
mod wait;
mod walk;

use estimate::{Carried, Estimator};
pub use records::{
    AddError, AddOptions, BatchProgress, BatchSummary, CollectionNode, CollectionTreeError,
    Conversion, Measured, TagToAdd, UploadFailure, UploadListState, UploadRow, UploadRowState,
};
use records::{
    Settle, commit_may_have_arrived, failure_of_commit, failure_of_upload, state_of_commit,
    upload_is_gone,
};
use wait::{Waiters, Waiting};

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

/// A file's length and modification time.
type Fingerprint = (u64, Option<std::time::SystemTime>);

struct Row {
    id: u64,
    name: String,
    size: u64,
    state: UploadRowState,
    source: Source,
    options: Arc<AddOptions>,
    client: ApiClient,
    /// The library it was added to, and the device: the key of the stream its wait
    /// follows.
    library: Key,
    /// The item its commit named, while it waits for it to be ready, and the state it
    /// then settles in.
    waiting_for: Option<(ItemId, UploadRowState)>,
    /// The upload made for it on the server, until it is committed or gone.
    upload: Option<UploadId>,
    /// The length and modification time of the file the upload was made from.
    fingerprint: Option<Fingerprint>,
    /// A commit of it may have reached the server, though its answer did not.
    commit_lost: bool,
    /// Its upload was gone when it was tried again, so a lost commit used it up: the item
    /// the commit finds is that commit's own.
    reuploaded: bool,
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
            UploadRowState::Waiting
                | UploadRowState::Uploading { .. }
                | UploadRowState::Processing { .. }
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
    /// Files a folder's walk passed over.
    passed_over: u32,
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
    /// Bytes PATCHes carried in this batch, which the estimate is made from.
    wire: u64,
    /// What `seconds_left` was when last announced.
    last_left: Option<u64>,
    /// Calls of `add` whose rows are not appended yet.
    pending_adds: u32,
    /// Batches ended, not yet told.
    pending: Vec<BatchSummary>,
    settings: UploadSettings,
    /// The row the worker is on, and what stops it.
    current: Option<(u64, Arc<Notify>)>,
}

impl Data {
    fn busy(&self) -> bool {
        self.pending_adds > 0 || self.rows.iter().any(Row::unfinished)
    }

    /// Starts a batch unless one is running.
    fn begin(&mut self) {
        if self.batch.announced {
            self.start_batch();
        }
    }

    /// The seconds left in the batch now.
    fn left(&self) -> Option<u64> {
        if !self.busy() {
            return None;
        }
        self.estimator
            .seconds_left(Instant::now(), self.batch.bytes.saturating_sub(self.sent()))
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
                    UploadRowState::Processing { .. } => row.size,
                    _ => 0,
                })
                .sum::<u64>()
    }

    fn start_batch(&mut self) {
        self.batch_no += 1;
        self.batch = Batch::default();
        self.estimator.reset();
        self.wire = 0;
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
        row.waiting_for = None;
        let size = row.size;
        if !matches!(state, UploadRowState::Failed { .. }) {
            row.upload = None;
            row.commit_lost = false;
            row.reuploaded = false;
        }
        self.count_done(size, &state);
        true
    }

    fn view(&self) -> UploadListState {
        let busy = self.busy();
        let sent = self.sent();
        let finishing = self.pending_adds == 0
            && self.batch.bytes > 0
            && sent == self.batch.bytes
            && self.rows.iter().any(|row| {
                row.batch == self.batch_no && matches!(row.state, UploadRowState::Processing { .. })
            });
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
                finishing,
                seconds_left: self.left(),
                passed_over: self.batch.passed_over,
            },
            busy,
        }
    }

    /// After any change: counts it and queues the end of the batch.
    fn changed(&mut self) {
        self.version += 1;
        self.last_left = self.left();
        if !self.busy() && !self.batch.announced {
            self.batch.announced = true;
            self.pending.push(BatchSummary {
                added: self.batch.added,
                already_held: self.batch.already_held,
                failed: self.batch.failed,
                cancelled: self.batch.cancelled,
                passed_over: self.batch.passed_over,
            });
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
        library: Key,
        paths: Vec<String>,
        options: Arc<AddOptions>,
    },
    Image {
        client: ApiClient,
        library: Key,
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
    fingerprint: Option<Fingerprint>,
    commit_lost: bool,
    reuploaded: bool,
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
    /// The waiter of each library with rows waiting for their items.
    waiters: Mutex<Waiters>,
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

    /// Appends rows for what `request` gave, in one change, and counts the files a
    /// folder's walk passed over in the batch they join.
    fn append(
        &self,
        client: &ApiClient,
        library: &Key,
        options: &Arc<AddOptions>,
        new: Vec<NewRow>,
        passed_over: u32,
    ) {
        self.change(|data| {
            data.pending_adds = data.pending_adds.saturating_sub(1);
            data.begin();
            data.batch.passed_over += passed_over;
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
                    library: library.clone(),
                    waiting_for: None,
                    upload: None,
                    fingerprint: None,
                    commit_lost: false,
                    reuploaded: false,
                    order,
                    batch,
                });
            }
        });
        self.work.notify_one();
    }

    /// Once a second, announces `seconds_left` when it changed with no other change,
    /// which is what happens when sending stalls.
    async fn tick(self: Arc<Self>) {
        let mut every = tokio::time::interval(Duration::from_secs(1));
        loop {
            every.tick().await;
            let mut data = self.data.lock().expect("upload lock");
            if data.busy() && data.left() != data.last_left {
                data.changed();
                drop(data);
                self.wake.notify_one();
            }
        }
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
            fingerprint: row.fingerprint,
            commit_lost: row.commit_lost,
            reuploaded: row.reuploaded,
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

    /// Notes how far a row has sent; `carried` bytes went over the wire since the last.
    fn note_sent(&self, id: u64, sent: u64, carried: u64) {
        self.change(|data| {
            if carried > 0 {
                data.wire += carried;
                data.estimator.record(Instant::now(), data.wire);
            }
            if let Some(row) = data.row_mut(id)
                && matches!(row.state, UploadRowState::Uploading { .. })
            {
                row.state = UploadRowState::Uploading { sent };
            }
        });
    }

    /// The upload is gone from the server: the row starts again with a new one.
    fn restart(&self, id: u64) -> bool {
        self.on_row(id, |row| {
            row.upload = None;
            row.reuploaded = true;
            row.state = UploadRowState::Uploading { sent: 0 };
        })
    }

    fn start_processing(&self, id: u64) -> bool {
        self.on_row(id, |row| {
            row.state = UploadRowState::Processing { conversion: None }
        })
    }

    /// A committed row waits for `item` to be ready, then settles in `then`. It stays
    /// `Processing`, and the worker goes on to the next row.
    fn wait_until_ready(self: &Arc<Self>, id: u64, item: ItemId, then: UploadRowState) {
        let mut key = None;
        self.on_row(id, |row| {
            row.waiting_for = Some((item, then));
            row.upload = None;
            row.commit_lost = false;
            row.reuploaded = false;
            key = Some((row.library.clone(), row.client.clone()));
        });
        if let Some((library, client)) = key {
            self.wait_for(
                library,
                Waiting {
                    row: id,
                    item,
                    client,
                    owed: false,
                },
            );
        }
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

    /// Forgets the upload a row holds and deletes it from the server, best effort, on a
    /// task that outlives the row.
    fn drop_upload(&self, id: u64, client: &ApiClient, upload: &UploadId) {
        self.keep_upload(id, None);
        let (client, upload) = (client.clone(), upload.clone());
        self.core.spawn_detached(async move {
            let _ = client.terminate_upload(&upload).await;
        });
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

/// A source that only has a length, which is all making an upload asks of it.
struct Length(u64);

#[async_trait::async_trait]
impl UploadSource for Length {
    fn length(&self) -> u64 {
        self.0
    }

    async fn read(&self, _: u64, _: usize) -> std::io::Result<Vec<u8>> {
        Err(std::io::Error::other("only a length"))
    }
}

/// Makes the upload for a row on a task of its own, which a cancel does not stop: when
/// the row was cancelled meanwhile, the upload it made is deleted.
async fn make_upload(
    inner: &Arc<Inner>,
    job: &Job,
    length: u64,
    metadata: UploadMetadata,
) -> Result<UploadId, UploadError> {
    let (answer, answered) = oneshot::channel();
    let (inner, client, settings, id) = (inner.clone(), job.client.clone(), job.settings, job.id);
    inner.core.clone().spawn_detached(async move {
        let uploader = Uploader::with_settings(client.clone(), settings);
        match uploader.create(&Length(length), &metadata).await {
            Ok(made) => {
                if inner.keep_upload(id, Some(made.clone())) {
                    let _ = answer.send(Ok(made));
                } else {
                    let _ = client.terminate_upload(&made).await;
                }
            }
            Err(error) => {
                let _ = answer.send(Err(error));
            }
        }
    });
    // Dropped when the row is cancelled: the task above goes on.
    answered.await.unwrap_or(Err(UploadError::Gone))
}

/// Sends a row's file and commits it, noting each step on the row. Each step is dropped
/// when the row is gone, which is how a cancel ends it.
async fn process(inner: &Arc<Inner>, job: Job) {
    let id = job.id;
    let mut fingerprint = None;
    let source: Box<dyn UploadSource> = match &job.source {
        Source::Path(path) => {
            let path = path.clone();
            let opened = tokio::task::spawn_blocking(move || FileSource::open(path)).await;
            match opened {
                Ok(Ok(file)) => {
                    fingerprint = Some(file.fingerprint());
                    Box::new(file)
                }
                // A file that cannot be opened is gone for good as far as the upload it
                // held goes: Try Again makes a new one.
                Ok(Err(_)) | Err(_) => {
                    if let Some(held) = &job.upload {
                        inner.drop_upload(id, &job.client, held);
                    }
                    return inner.fail(id, UploadFailure::Unreadable, false);
                }
            }
        }
        Source::Image(bytes) => Box::new(ImageSource(bytes.clone())),
    };
    let metadata = UploadMetadata {
        filename: Some(job.name.clone()),
        filetype: matches!(job.source, Source::Image(_)).then(|| "image/png".to_owned()),
    };
    let uploader = Uploader::with_settings(job.client.clone(), job.settings);
    let mut upload = job.upload.clone();
    // An upload made from the file as it was is no use once the file has changed since:
    // resuming it would mix old bytes and new.
    if let (Some(held), Some(now)) = (&job.upload, fingerprint)
        && job.fingerprint != Some(now)
    {
        inner.drop_upload(id, &job.client, held);
        upload = None;
    }
    let after_lost_commit = job.commit_lost;
    // Whether the upload a lost commit used was found gone, and a new one made.
    let mut reuploaded = job.reuploaded;
    let mut restarted = false;
    loop {
        let upload_id = match upload.take() {
            Some(upload_id) => upload_id,
            None => {
                inner.on_row(id, |row| row.fingerprint = fingerprint);
                match make_upload(inner, &job, source.length(), metadata.clone()).await {
                    Ok(upload_id) => upload_id,
                    Err(error) => {
                        let (reason, can_retry) = failure_of_upload(&error);
                        return inner.fail(id, reason, can_retry);
                    }
                }
            }
        };
        let carried = Mutex::new(Carried::default());
        let sent = uploader
            .send(&upload_id, &*source, &|progress| {
                let bytes = carried.lock().expect("carried lock").report(progress.sent);
                inner.note_sent(id, progress.sent, bytes)
            })
            .await;
        match sent {
            Ok(()) => {}
            // The commit that was lost used the upload up: upload again.
            Err(UploadError::Gone) if after_lost_commit && !restarted => {
                restarted = true;
                reuploaded = true;
                if !inner.restart(id) {
                    return;
                }
                continue;
            }
            Err(error) => {
                if error == UploadError::Gone {
                    inner.keep_upload(id, None);
                } else if matches!(error, UploadError::Source { .. }) {
                    // The file changed or cannot be read: what the server holds of it is
                    // no use, and Try Again makes a new upload.
                    inner.drop_upload(id, &job.client, &upload_id);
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
                let own = after_lost_commit && reuploaded;
                return match state_of_commit(&committed, own) {
                    Settle::Now(state) => inner.finish(id, state),
                    Settle::WhenReady { item, then } => inner.wait_until_ready(id, item, then),
                };
            }
            Err(error) if upload_is_gone(&error) => {
                if after_lost_commit && !restarted {
                    restarted = true;
                    reuploaded = true;
                    if !inner.restart(id) {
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
                let (reason, can_retry) = failure_of_commit(&error);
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
                library,
                paths,
                options,
            } => {
                let walked = tokio::task::spawn_blocking({
                    let paths = paths.clone();
                    move || walk::walk(&paths)
                })
                .await
                .unwrap_or_else(|_| walk::unreadable_all(&paths));
                let rows = walked
                    .found
                    .into_iter()
                    .map(|found| NewRow {
                        name: found.name,
                        size: found.size,
                        source: found.path.map(Source::Path),
                    })
                    .collect();
                inner.append(&client, &library, &options, rows, walked.passed_over);
            }
            Request::Image {
                client,
                library,
                name,
                png,
                options,
            } => {
                let row = NewRow {
                    name,
                    size: png.len() as u64,
                    source: Some(Source::Image(Arc::new(png))),
                };
                inner.append(&client, &library, &options, vec![row], 0);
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
    _ticker: Task,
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
            wire: 0,
            last_left: None,
            pending_adds: 0,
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
            waiters: Mutex::default(),
        });
        let (requests, receiver) = mpsc::unbounded_channel();
        Arc::new(UploadQueue {
            _announcer: core.spawn(inner.clone().announce()),
            _worker: core.spawn(work(inner.clone())),
            _adder: core.spawn(adding(inner.clone(), receiver)),
            _ticker: core.spawn(inner.clone().tick()),
            inner,
            requests,
        })
    }

    /// How uploads are sent, for tests that want small chunks and short waits. Applies
    /// from the next file.
    pub fn set_upload_settings(&self, settings: UploadSettings) {
        self.inner.data.lock().expect("upload lock").settings = settings;
    }

    /// Notes an add, which is busy until its rows are appended.
    fn pend(&self) {
        self.inner.change(|data| {
            data.begin();
            data.pending_adds += 1;
        });
    }

    /// The active library's client, and its key.
    fn client(&self) -> Result<(ApiClient, Key), AddError> {
        let active = self.inner.shared.active().ok_or(AddError::NoLibrary)?;
        let client = active.client.ok_or(AddError::NoLibrary)?;
        Ok((client, (active.id, active.device_id)))
    }
}

impl Drop for UploadQueue {
    fn drop(&mut self) {
        // The waiters hold the model: stop them with it, and start none after, as the
        // worker may still hand a row on before it is stopped.
        let stopped = self.inner.waiters.lock().expect("waiters lock").close();
        drop(stopped);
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
    /// names start with a dot left out, and those without a picture, video or sound
    /// extension passed over and counted. A path given on its own is always sent. Files
    /// go to the library active now.
    pub fn add(&self, paths: Vec<String>, options: AddOptions) -> Result<(), AddError> {
        let (client, library) = self.client()?;
        self.pend();
        let _ = self.requests.send(Request::Paths {
            client,
            library,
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
        let (client, library) = self.client()?;
        self.pend();
        let _ = self.requests.send(Request::Image {
            client,
            library,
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
            data.begin();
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

    /// Removes the rows that are added, already held or failed; the upload a failed row
    /// still holds is deleted from the server.
    pub fn forget_finished(&self) {
        let mut stale = Vec::new();
        self.inner.change(|data| {
            data.rows.retain(|row| {
                if row.unfinished() {
                    return true;
                }
                if matches!(row.state, UploadRowState::Failed { .. })
                    && let Some(upload) = &row.upload
                {
                    stale.push((row.client.clone(), upload.clone()));
                }
                false
            });
        });
        for (client, upload) in stale {
            self.inner.core.spawn_detached(async move {
                let _ = client.terminate_upload(&upload).await;
            });
        }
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

/// Counts the files and bytes of each of `paths`, by the walk an add reads folders with
/// (same rule for names starting with a dot, for symlinked folders and for files passed
/// over as not media). Reads the disk: call it off the main thread.
#[uniffi::export]
pub fn measure_paths(paths: Vec<String>) -> Vec<Measured> {
    paths
        .into_iter()
        .map(|path| {
            let found = walk::walk(std::slice::from_ref(&path)).found;
            Measured {
                folder: std::fs::metadata(&path).is_ok_and(|meta| meta.is_dir()),
                files: found.len() as u64,
                bytes: found.iter().map(|file| file.size).sum(),
                path,
            }
        })
        .collect()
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
/// is left out, and its children are not read: the server makes none there.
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
                // A smart collection holds none, and is not one to choose.
                CollectionKind::Smart | CollectionKind::Unknown => continue,
            }
            path.push(child.name);
            read_level(client, Some(child.id), path, out).await?;
            path.pop();
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Data {
        let mut data = Data {
            rows: Vec::new(),
            next_row: 1,
            next_order: 0,
            version: 1,
            batch_no: 0,
            batch: Batch::default(),
            estimator: Estimator::default(),
            wire: 0,
            last_left: None,
            pending_adds: 0,
            pending: Vec::new(),
            settings: UploadSettings::default(),
            current: None,
        };
        data.batch.announced = true;
        data
    }

    /// A platform that is never reached.
    struct Unused;

    #[async_trait::async_trait]
    impl crate::http::HttpClient for Unused {
        async fn send(
            &self,
            _: crate::http::HttpRequest,
            _: Duration,
        ) -> Result<crate::http::HttpResponse, crate::http::HttpError> {
            unreachable!()
        }

        async fn open(
            &self,
            _: crate::http::HttpRequest,
            _: crate::http::StreamTimeouts,
        ) -> Result<crate::http::OpenResponse, crate::http::HttpError> {
            unreachable!()
        }
    }

    #[test]
    fn finishing_is_every_byte_sent_a_row_processing_and_no_add_being_read() {
        let mut data = data();
        data.begin();
        data.batch.files = 1;
        data.batch.bytes = 100;
        data.rows.push(Row {
            id: 1,
            name: "a.bin".into(),
            size: 100,
            state: UploadRowState::Processing { conversion: None },
            source: Source::Path(PathBuf::new()),
            options: Arc::default(),
            client: ApiClient::anonymous(Arc::new(Unused), "http://x".into()),
            library: ("lib".into(), 1),
            waiting_for: None,
            upload: None,
            fingerprint: None,
            commit_lost: false,
            reuploaded: false,
            order: 0,
            batch: data.batch_no,
        });
        assert!(data.view().batch.finishing);
        // A folder still being read joins the batch: its bytes are not counted yet.
        data.pending_adds = 1;
        assert!(!data.view().batch.finishing);
        data.pending_adds = 0;
        data.settle(1, UploadRowState::Added { item: None });
        assert!(!data.view().batch.finishing);
    }

    #[test]
    fn rows_failing_or_leaving_change_the_bytes_to_send_not_the_rate() {
        let mut data = data();
        data.begin();
        data.batch.files = 1;
        data.batch.bytes = 1000;
        data.wire = 100;
        data.estimator.record(Instant::now(), 100);
        let wire = data.wire;
        // A failure counts its whole size as done, which is no bytes over the wire.
        data.count_done(
            1000,
            &UploadRowState::Failed {
                reason: UploadFailure::NoAnswer,
                can_retry: true,
            },
        );
        assert_eq!(data.sent(), 1000);
        assert_eq!(data.wire, wire);
        // A cancel takes the row's bytes from the batch and feeds nothing.
        data.batch.bytes -= 1000;
        assert_eq!(data.wire, wire);
    }
}
