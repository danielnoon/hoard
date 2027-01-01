//! Background work: rows of the `jobs` table, worked by async tasks
//! (docs/design/server.md, "Jobs").
//!
//! A job is enqueued with [`enqueue`] in the transaction of the change that needs it, so
//! the two commit together or not at all. Each kind of job is a type implementing [`Job`],
//! registered once in [`kinds`]. [`Jobs`] works them: it claims due jobs up to each kind's
//! limit, retries failures, publishes [`Event`]s, and after a crash finds the jobs that
//! were cut off.

mod clock;
mod runner;
mod steps;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::Transaction;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::{broadcast, watch};

use crate::blobs::BlobStore;
use crate::db::{self, Database};
use crate::events::{Events, Notice};
use crate::probe::Programs;
use crate::thumbnails::Thumbnails;

pub use runner::{Jobs, Runner};

pub(crate) use clock::Clock;
use steps::Steps;

/// A job's ID: its row's, never reused.
pub type JobId = i64;

/// The longest a failed job waits before it is tried again.
pub const MAX_RETRY_DELAY: Duration = Duration::from_secs(60 * 60);

/// How long past the stop deadline a step a job began ([`Context::step`]) may take to
/// finish before it is cut off.
pub const STEP_GRACE: Duration = Duration::from_secs(3);

/// A kind of job. The value is the job itself: it is stored as JSON in its row when
/// enqueued, and rebuilt from there to run, maybe after a restart.
///
/// A job may run more than once: after a crash, or when the server stopped before its end
/// was written down. Its effects have to be the same when it runs again.
pub trait Job: Serialize + DeserializeOwned + Send + 'static {
    /// The name its rows carry. Never changed once a release has used it.
    const KIND: &'static str;
    /// How many jobs of this kind may run at once.
    const CONCURRENCY: usize = 1;
    /// How many attempts a job gets, a first one included, before it is failed for good.
    const MAX_ATTEMPTS: u32 = 5;
    /// How long a job waits after its first failed attempt; each later wait is twice the
    /// one before, up to [`MAX_RETRY_DELAY`].
    const FIRST_RETRY: Duration = Duration::from_secs(10);

    /// Does the work. A failure says whether it is worth trying again; a panic is
    /// treated as one that is.
    fn run(self, context: Context) -> impl Future<Output = Result<(), Failure>> + Send;

    /// Writes in the transaction that ends this job, after its own row is written, on
    /// success and on failing for good alike, which `outcome` tells; never on a retry or
    /// a requeue. What it answers is published on the event hub, in order, once that
    /// transaction has committed. If the write fails it is tried again without running the job again,
    /// so this may be called several times for one ending. When every try fails, the job
    /// runs again after the next stop or start, unless the server crashes first while the
    /// job was at its last attempt: recovery then fails it, without calling this, and the
    /// ready sweep ends its item ([`crate::items::ready::sweep`]).
    fn ended(&self, tx: &Transaction<'_>, outcome: Outcome) -> Result<Vec<Notice>, db::Error> {
        let _ = (tx, outcome);
        Ok(Vec::new())
    }
}

/// How a job ended, for [`Job::ended`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It succeeded: its row is gone.
    Succeeded,
    /// It failed for good: its row is marked failed.
    Failed,
}

/// Every kind of job the server works, one line each. A kind that is not here is never
/// run: its jobs are failed.
pub fn kinds() -> Kinds {
    Kinds::new()
        .add::<crate::probe::Probe>()
        .add::<crate::convert::Convert>()
        .add::<crate::thumbnails::MakeThumbnails>()
        .add::<crate::purge::Purge>()
        .add::<crate::reconcile::Reconcile>()
}

/// Enqueues `job` in the caller's transaction. It becomes due when the transaction
/// commits, and the runner is woken then; if the transaction rolls back, it never existed.
pub fn enqueue<J: Job>(tx: &Transaction, job: &J) -> Result<JobId, db::Error> {
    let payload = serde_json::to_string(job)
        .map_err(|error| db::Error::ToSqlConversionFailure(Box::new(error)))?;
    tx.execute(
        "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES (?1, ?2, ?3, ?3)",
        (J::KIND, payload, now_ms()),
    )?;
    Ok(tx.last_insert_rowid())
}

/// Enqueues `job` as [`enqueue`] does, unless a job of its kind is queued or running
/// already: then nothing is written and this is `None`. One that failed for good is not in
/// the way.
pub fn enqueue_unless_pending<J: Job>(
    tx: &Transaction,
    job: &J,
) -> Result<Option<JobId>, db::Error> {
    let pending: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM jobs WHERE kind = ?1 AND state IN ('queued', 'running'))",
        [J::KIND],
        |row| row.get(0),
    )?;
    if pending {
        return Ok(None);
    }
    enqueue(tx, job).map(Some)
}

/// Why an attempt failed.
#[derive(Debug)]
pub struct Failure {
    reason: Reason,
    message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reason {
    Retry,
    Permanent,
    Stopped,
}

impl Failure {
    /// A failure that may not happen again, such as a network error: the job is tried
    /// again later, while it has attempts left.
    pub fn retry(message: impl fmt::Display) -> Failure {
        Failure {
            reason: Reason::Retry,
            message: message.to_string(),
        }
    }

    /// A failure that would happen every time, such as a file that is not an image: the
    /// job is failed at once.
    pub fn permanent(message: impl fmt::Display) -> Failure {
        Failure {
            reason: Reason::Permanent,
            message: message.to_string(),
        }
    }

    /// Whether the job is failed at once rather than tried again.
    pub fn is_permanent(&self) -> bool {
        self.reason == Reason::Permanent
    }

    /// Whether the job gave up because the server is stopping ([`Failure::stopped`]).
    pub(crate) fn is_stopped(&self) -> bool {
        self.reason == Reason::Stopped
    }

    /// The job gave up because the server is stopping ([`Context::is_stopping`]). It
    /// goes back to the queue and the attempt does not count. Returned when the server is
    /// not stopping, it is a failure to retry.
    pub fn stopped() -> Failure {
        Failure {
            reason: Reason::Stopped,
            message: "gave up because the server is stopping".into(),
        }
    }
}

impl From<db::Error> for Failure {
    /// A database error is worth retrying: the database may be busy or full.
    fn from(error: db::Error) -> Self {
        Failure::retry(error)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message.fmt(f)
    }
}

/// What a running job is given.
#[derive(Clone, Debug)]
pub struct Context {
    id: JobId,
    kind: &'static str,
    attempt: u32,
    database: Database,
    blobs: BlobStore,
    thumbnails: Thumbnails,
    hub: Events,
    programs: Programs,
    events: broadcast::Sender<Event>,
    /// When the runner must be done by, once it is stopping.
    stop: watch::Receiver<Option<Instant>>,
    steps: Steps,
}

impl Context {
    pub fn id(&self) -> JobId {
        self.id
    }

    /// Which attempt this is, counting from 1.
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    pub fn database(&self) -> &Database {
        &self.database
    }

    /// The library's blob store.
    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// The library's thumbnails.
    pub fn thumbnails(&self) -> &Thumbnails {
        &self.thumbnails
    }

    /// The names of the programs a job is to run. Only `probe` takes them from here so
    /// far; `convert` and `thumbnails` find theirs on the `PATH`.
    pub fn programs(&self) -> Programs {
        self.programs
    }

    /// The server's event hub, for a job that changes what clients show. Such a change is
    /// published with `device: None`, unless the job acts for a device, as `purge` does
    /// for the one that asked.
    pub fn events(&self) -> &Events {
        &self.hub
    }

    /// Publishes how far the job has got: `done` of `total`, in units of its kind's
    /// choosing. Nothing is stored; a job that runs again starts from nothing.
    pub fn progress(&self, done: u64, total: u64) {
        // An error means nobody is subscribed.
        let _ = self.events.send(Event {
            id: self.id,
            kind: self.kind,
            happened: Happened::Progress { done, total },
        });
    }

    /// Whether the server is stopping. A job that can stop part-way returns
    /// [`Failure::stopped`] then; one still running at the deadline is dropped.
    pub fn is_stopping(&self) -> bool {
        self.stop.borrow().is_some()
    }

    /// Completes once the server is stopping.
    pub async fn stopping(&self) {
        let mut stop = self.stop.clone();
        // An error means the runner is gone, which stops the job anyway.
        let _ = stop.wait_for(Option::is_some).await;
    }

    /// Runs `step` in a task of its own, so that a job dropped at the stop deadline still
    /// finishes the step it began: a write with the files it removes or the notice it
    /// publishes, say. The stop waits for it up to [`STEP_GRACE`] past the deadline, then
    /// drops it at its next await. A panic in it resumes here; one that was cut off is
    /// [`Failure::stopped`].
    pub async fn step<T, F>(&self, step: F) -> Result<T, Failure>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, Failure>> + Send + 'static,
    {
        match self.steps.spawn(step).await {
            Ok(Some(done)) => done,
            Ok(None) => Err(Failure::stopped()),
            Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
            // Only a runtime that is shutting down cancels the task.
            Err(_) => Err(Failure::stopped()),
        }
    }
}

#[cfg(test)]
impl Context {
    /// A context for running one job directly in a unit test, as job 1 at its first
    /// attempt: what it reports arrives on the receiver, and sending `Some` on the sender
    /// tells it the server is stopping.
    pub(crate) fn for_test(
        database: Database,
        blobs: BlobStore,
        thumbnails: Thumbnails,
        hub: Events,
    ) -> (
        Context,
        broadcast::Receiver<Event>,
        watch::Sender<Option<Instant>>,
    ) {
        let (events, received) = broadcast::channel(4096);
        let (stop, stopping) = watch::channel(None);
        let context = Context {
            id: 1,
            kind: "test",
            attempt: 1,
            database,
            blobs,
            thumbnails,
            hub,
            programs: Programs::default(),
            events,
            stop: stopping,
            steps: Steps::new(),
        };
        (context, received, stop)
    }

    /// The same context at its `attempt`th attempt, running `programs`.
    #[cfg(unix)]
    pub(crate) fn at_attempt(self, attempt: u32, programs: Programs) -> Context {
        Context {
            attempt,
            programs,
            ..self
        }
    }
}

/// Something that happened to a job, published to [`Jobs::subscribe`]rs once it is
/// written down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: JobId,
    pub kind: &'static str,
    pub happened: Happened,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Happened {
    /// An attempt began.
    Started { attempt: u32 },
    /// The job reported how far it has got.
    Progress { done: u64, total: u64 },
    /// It succeeded; its row is gone.
    Succeeded,
    /// It failed and will be tried again, not before `at` (milliseconds since the Unix
    /// epoch).
    Retrying { at: i64, error: String },
    /// It failed for good.
    Failed { error: String },
    /// The server stopped while it ran; it is back in the queue.
    Requeued,
}

/// The kinds of job a runner works, each with its settings.
#[derive(Clone, Default)]
pub struct Kinds {
    kinds: BTreeMap<&'static str, Kind>,
}

type RunFuture = Pin<Box<dyn Future<Output = Result<(), Failure>> + Send>>;

type Ended = fn(&str, &Transaction<'_>, Outcome) -> Result<Vec<Notice>, db::Error>;

#[derive(Clone, Copy)]
struct Kind {
    name: &'static str,
    concurrency: usize,
    max_attempts: u32,
    first_retry: Duration,
    run: fn(String, Context) -> RunFuture,
    /// [`Job::ended`], given the payload again, since running consumed the job.
    ended: Ended,
}

impl Kinds {
    pub fn new() -> Kinds {
        Kinds::default()
    }

    /// Adds `J`. Registering a kind twice, or one that could never run, is a bug.
    pub fn add<J: Job>(mut self) -> Kinds {
        assert!(J::CONCURRENCY > 0, "the job kind {} can never run", J::KIND);
        assert!(
            J::MAX_ATTEMPTS > 0,
            "the job kind {} can never run",
            J::KIND
        );
        let kind = Kind {
            name: J::KIND,
            concurrency: J::CONCURRENCY,
            max_attempts: J::MAX_ATTEMPTS,
            first_retry: J::FIRST_RETRY,
            run: run_erased::<J>,
            ended: ended_erased::<J>,
        };
        if self.kinds.insert(J::KIND, kind).is_some() {
            panic!("the job kind {} is registered twice", J::KIND);
        }
        self
    }

    fn get(&self, name: &str) -> Option<Kind> {
        self.kinds.get(name).copied()
    }

    fn iter(&self) -> impl Iterator<Item = Kind> + '_ {
        self.kinds.values().copied()
    }

    /// The kinds' names as a JSON array, for SQLite's `json_each`.
    fn names_json(&self) -> String {
        serde_json::to_string(&self.kinds.keys().collect::<Vec<_>>())
            .expect("a list of strings serialises")
    }
}

impl fmt::Debug for Kinds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.kinds.keys()).finish()
    }
}

fn run_erased<J: Job>(payload: String, context: Context) -> RunFuture {
    Box::pin(async move {
        let job: J = serde_json::from_str(&payload).map_err(|error| {
            Failure::permanent(format!("the job's payload does not parse: {error}"))
        })?;
        job.run(context).await
    })
}

/// A payload that no longer parses has nothing to end: that is logged, and changes
/// nothing.
fn ended_erased<J: Job>(
    payload: &str,
    tx: &Transaction<'_>,
    outcome: Outcome,
) -> Result<Vec<Notice>, db::Error> {
    match serde_json::from_str::<J>(payload) {
        Ok(job) => job.ended(tx, outcome),
        Err(error) => {
            tracing::error!(
                kind = J::KIND,
                "the job's payload does not parse, so its ending writes nothing: {error}"
            );
            Ok(Vec::new())
        }
    }
}

/// How long a job waits after its `attempt`th attempt failed.
fn retry_delay(first: Duration, attempt: u32) -> Duration {
    let factor = 1u32
        .checked_shl(attempt.saturating_sub(1))
        .unwrap_or(u32::MAX);
    first.saturating_mul(factor).min(MAX_RETRY_DELAY)
}

/// Milliseconds since the Unix epoch, the schema's time.
fn now_ms() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}
