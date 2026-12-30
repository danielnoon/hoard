//! The runner's behaviour, provoked: retries, panics, crashes and stops.
//!
//! Test kinds look up what to do in a [`Script`] that the test registers under a number
//! carried in the job's payload, since a job is rebuilt from its row.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, broadcast, mpsc, watch};

use super::*;
use crate::db::{self, Database};
use crate::events::Events;
use crate::scratch::{HANG, Scratch};
use crate::thumbnails::Thumbnails;

/// What one attempt of a scripted job does.
#[derive(Clone, Debug)]
enum Step {
    Succeed,
    /// Reports each progress, then succeeds.
    Progress(Vec<(u64, u64)>),
    Retry(&'static str),
    Permanent(&'static str),
    Panic(&'static str),
    /// Waits for the script's gate, then succeeds.
    Gate,
    /// Never finishes, even when asked to stop.
    Hang,
    /// Gives up with `Failure::stopped` once the runner is stopping.
    StopWhenAsked,
    /// Finishes with success once the runner is stopping, as a job that is nearly done.
    SucceedWhenAsked,
    /// Returns `Failure::stopped` at once.
    StoppedAnyway,
    /// Runs [`Context::step`], which waits for the script's gate and notes in the script's
    /// `apart` how far it got.
    Apart,
    /// Runs a [`Context::step`] that panics.
    PanicApart(&'static str),
}

/// How far the step of a [`Step::Apart`] got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Apart {
    NotBegun,
    Waiting,
    Finished,
    Cut,
}

/// Notes a step dropped while it waited.
struct NoteCut(Arc<Script>);

impl Drop for NoteCut {
    fn drop(&mut self) {
        self.0.apart.send_if_modified(|apart| {
            let cut = *apart == Apart::Waiting;
            if cut {
                *apart = Apart::Cut;
            }
            cut
        });
    }
}

/// One attempt that began.
#[derive(Debug)]
struct Run {
    label: String,
    id: JobId,
    attempt: u32,
}

#[derive(Debug)]
struct Script {
    steps: Mutex<VecDeque<Step>>,
    runs: mpsc::UnboundedSender<Run>,
    gate: Semaphore,
    apart: watch::Sender<Apart>,
    running: AtomicUsize,
    most_running: AtomicUsize,
}

static SCRIPTS: LazyLock<Mutex<HashMap<u64, Arc<Script>>>> = LazyLock::new(Default::default);

/// A script registered for one test, and the attempts its jobs begin.
struct Scripted {
    number: u64,
    script: Arc<Script>,
    runs: mpsc::UnboundedReceiver<Run>,
}

impl Scripted {
    fn new(steps: impl IntoIterator<Item = Step>) -> Scripted {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let (runs, received) = mpsc::unbounded_channel();
        let script = Arc::new(Script {
            steps: Mutex::new(steps.into_iter().collect()),
            runs,
            gate: Semaphore::new(0),
            apart: watch::Sender::new(Apart::NotBegun),
            running: AtomicUsize::new(0),
            most_running: AtomicUsize::new(0),
        });
        SCRIPTS.lock().unwrap().insert(number, script.clone());
        Scripted {
            number,
            script,
            runs: received,
        }
    }

    fn job<J: From<(u64, &'static str)>>(&self, label: &'static str) -> J {
        J::from((self.number, label))
    }

    /// The next attempt to begin.
    async fn next_run(&mut self) -> Run {
        tokio::time::timeout(HANG, self.runs.recv())
            .await
            .expect("an attempt began")
            .unwrap()
    }

    /// Fails if an attempt has begun that the test has not read. Asked only where no
    /// attempt can be on its way: the job's row has failed, or a sentinel has run.
    fn nothing_more_ran(&mut self) {
        if let Ok(run) = self.runs.try_recv() {
            panic!("an attempt began: {run:?}");
        }
    }

    fn open_gate(&self) {
        self.script.gate.add_permits(1000);
    }

    fn most_running(&self) -> usize {
        self.script.most_running.load(Ordering::SeqCst)
    }
}

async fn run_script(number: u64, label: String, context: Context) -> Result<(), Failure> {
    let script = SCRIPTS.lock().unwrap()[&number].clone();
    let step = script
        .steps
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or(Step::Succeed);
    let running = script.running.fetch_add(1, Ordering::SeqCst) + 1;
    script.most_running.fetch_max(running, Ordering::SeqCst);
    script
        .runs
        .send(Run {
            label,
            id: context.id(),
            attempt: context.attempt(),
        })
        .unwrap();
    let outcome = match step {
        Step::Succeed => Ok(()),
        Step::Progress(reports) => {
            for (done, total) in reports {
                context.progress(done, total);
            }
            Ok(())
        }
        Step::Retry(message) => Err(Failure::retry(message)),
        Step::Permanent(message) => Err(Failure::permanent(message)),
        Step::Panic(message) => {
            script.running.fetch_sub(1, Ordering::SeqCst);
            panic!("{message}");
        }
        Step::Gate => {
            script.gate.acquire().await.unwrap().forget();
            Ok(())
        }
        Step::Hang => std::future::pending().await,
        Step::SucceedWhenAsked => {
            context.stopping().await;
            Ok(())
        }
        Step::StopWhenAsked => {
            context.stopping().await;
            Err(Failure::stopped())
        }
        Step::StoppedAnyway => Err(Failure::stopped()),
        Step::PanicApart(message) => context.step(async move { panic!("{message}") }).await,
        Step::Apart => {
            let script = script.clone();
            context
                .step(async move {
                    let noted = NoteCut(script.clone());
                    script.apart.send_replace(Apart::Waiting);
                    script.gate.acquire().await.unwrap().forget();
                    script.apart.send_replace(Apart::Finished);
                    drop(noted);
                    Ok(())
                })
                .await
        }
    };
    script.running.fetch_sub(1, Ordering::SeqCst);
    outcome
}

macro_rules! scripted_kind {
    ($name:ident, $kind:literal, concurrency $concurrency:expr, attempts $attempts:expr) => {
        #[derive(Debug, Serialize, Deserialize)]
        struct $name {
            script: u64,
            label: String,
        }

        impl From<(u64, &'static str)> for $name {
            fn from((script, label): (u64, &'static str)) -> Self {
                $name {
                    script,
                    label: label.into(),
                }
            }
        }

        impl Job for $name {
            const KIND: &'static str = $kind;
            const CONCURRENCY: usize = $concurrency;
            const MAX_ATTEMPTS: u32 = $attempts;
            const FIRST_RETRY: Duration = Duration::from_millis(40);

            fn run(self, context: Context) -> impl Future<Output = Result<(), Failure>> + Send {
                run_script(self.script, self.label, context)
            }
        }
    };
}

scripted_kind!(Plain, "plain", concurrency 1, attempts 3);
scripted_kind!(Wide, "wide", concurrency 2, attempts 3);
scripted_kind!(Twice, "twice", concurrency 1, attempts 2);
scripted_kind!(Unregistered, "unregistered", concurrency 1, attempts 3);

/// What one ending of an [`Ending`] job does in its write.
#[derive(Clone, Debug)]
enum End {
    /// Notes the job's label in `endings` and answers a change naming [`ENDED`].
    Answer,
    /// Fails the write.
    Fail,
}

/// The item an [`End::Answer`] names.
const ENDED: hoard_api::ItemId = hoard_api::ItemId(uuid::Uuid::from_u128(0xe17d));

/// The endings each script's [`Ending`] jobs take, in order; [`End::Answer`] when none is
/// left.
static ENDS: LazyLock<Mutex<HashMap<u64, VecDeque<End>>>> = LazyLock::new(Default::default);

/// A kind with an ending, which runs as its script says and ends as [`ENDS`] says. Its
/// ending also records the state of its own row as the ending's write sees it.
#[derive(Debug, Serialize, Deserialize)]
struct Ending {
    script: u64,
    label: String,
}

impl From<(u64, &'static str)> for Ending {
    fn from((script, label): (u64, &'static str)) -> Self {
        Ending {
            script,
            label: label.into(),
        }
    }
}

impl Job for Ending {
    const KIND: &'static str = "ending";
    const MAX_ATTEMPTS: u32 = 2;
    const FIRST_RETRY: Duration = Duration::from_millis(40);

    fn run(self, context: Context) -> impl Future<Output = Result<(), Failure>> + Send {
        run_script(self.script, self.label, context)
    }

    fn ended(
        &self,
        tx: &rusqlite::Transaction<'_>,
        outcome: super::Outcome,
    ) -> Result<Option<crate::events::Notice>, db::Error> {
        let end = ENDS
            .lock()
            .unwrap()
            .get_mut(&self.script)
            .and_then(VecDeque::pop_front)
            .unwrap_or(End::Answer);
        match end {
            End::Fail => {
                tx.execute("INSERT INTO no_such_table VALUES (1)", [])?;
                unreachable!("the table does not exist")
            }
            End::Answer => {
                // The job's own row, as this write sees it: gone or failed.
                let state: Option<String> = tx
                    .query_row(
                        "SELECT state FROM jobs WHERE json_extract(payload, '$.label') = ?1 \
                         AND json_extract(payload, '$.script') = ?2",
                        (&self.label, self.script as i64),
                        |row| row.get(0),
                    )
                    .optional()?;
                tx.execute_batch("CREATE TABLE IF NOT EXISTS endings (label TEXT, state TEXT)")?;
                tx.execute(
                    "INSERT INTO endings (label, state) VALUES (?1, ?2)",
                    (&self.label, state),
                )?;
                // A notice of each kind: a refusal for a failure, to tell them apart.
                Ok(Some(match outcome {
                    super::Outcome::Succeeded => {
                        crate::events::Notice::Items(crate::events::ItemsChange {
                            items: vec![ENDED],
                            many: false,
                            places: vec![hoard_api::Place::All],
                            device: Some(7),
                            hidden: false,
                        })
                    }
                    super::Outcome::Failed => {
                        crate::events::Notice::Refused(crate::events::Refusal {
                            item: ENDED,
                            reason: hoard_api::RefusalReason::NotConvertible,
                            device: Some(7),
                            hidden: false,
                        })
                    }
                }))
            }
        }
    }
}

fn kinds() -> Kinds {
    Kinds::new()
        .add::<Plain>()
        .add::<Wide>()
        .add::<Twice>()
        .add::<Ending>()
}

fn open(scratch: &Scratch) -> Database {
    Database::open(&scratch.path().join(db::FILE)).unwrap()
}

/// What jobs are given besides the database: a blob store in the scratch directory and a
/// hub nobody listens to.
fn services(scratch: &Scratch) -> (crate::blobs::BlobStore, Thumbnails, Events) {
    (
        crate::blobs::BlobStore::open(scratch.path()).unwrap(),
        Thumbnails::open(scratch.path()).unwrap(),
        Events::new(),
    )
}

async fn start(scratch: &Scratch, database: &Database) -> Jobs {
    start_with_hub(scratch, database).await.0
}

/// Started jobs, and the hub their endings publish on.
async fn start_with_hub(scratch: &Scratch, database: &Database) -> (Jobs, Events) {
    let (blobs, thumbnails, events) = services(scratch);
    let jobs = Jobs::recover(database.clone(), kinds(), blobs, thumbnails, events.clone())
        .await
        .unwrap()
        .start();
    (jobs, events)
}

/// Started jobs that read the time from `clock`.
async fn start_with_clock(scratch: &Scratch, database: &Database, clock: &Clock) -> Jobs {
    let (blobs, thumbnails, events) = services(scratch);
    Jobs::recover(database.clone(), kinds(), blobs, thumbnails, events)
        .await
        .unwrap()
        .with_clock(clock.clone())
        .start()
}

/// Started jobs whose stop gives the steps they began `grace`.
async fn start_with_grace(scratch: &Scratch, database: &Database, grace: Duration) -> Jobs {
    let (blobs, thumbnails, events) = services(scratch);
    Jobs::recover(database.clone(), kinds(), blobs, thumbnails, events)
        .await
        .unwrap()
        .with_grace(grace)
        .start()
}

/// Waits until the step of `script`'s [`Step::Apart`] has begun.
async fn step_waits(script: &Scripted) {
    let mut apart = script.script.apart.subscribe();
    tokio::time::timeout(HANG, apart.wait_for(|apart| *apart == Apart::Waiting))
        .await
        .expect("the step began")
        .unwrap();
}

/// How many rows of `kind` are in `state`.
async fn rows_of(database: &Database, kind: &str, state: &str) -> usize {
    rows(database)
        .await
        .iter()
        .filter(|row| row.kind == kind && row.state == state)
        .count()
}

async fn enqueue<J: Job>(database: &Database, job: J) -> JobId {
    database
        .write(move |tx| super::enqueue(tx, &job))
        .await
        .unwrap()
}

#[derive(Debug, PartialEq)]
struct Row {
    id: JobId,
    kind: String,
    state: String,
    attempts: u32,
    last_error: Option<String>,
    failed: bool,
}

async fn rows(database: &Database) -> Vec<Row> {
    database
        .read(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, kind, state, attempts, last_error, failed_at IS NOT NULL
                 FROM jobs ORDER BY id",
            )?;
            statement
                .query_map([], |row| {
                    Ok(Row {
                        id: row.get(0)?,
                        kind: row.get(1)?,
                        state: row.get(2)?,
                        attempts: row.get(3)?,
                        last_error: row.get(4)?,
                        failed: row.get(5)?,
                    })
                })?
                .collect::<Result<Vec<_>, db::Error>>()
        })
        .await
        .unwrap()
}

/// The next event.
async fn next_event(events: &mut broadcast::Receiver<Event>) -> Event {
    tokio::time::timeout(HANG, events.recv())
        .await
        .expect("an event arrived")
        .unwrap()
}

/// Events until one for `id` is `last`, which is returned with the ones for `id` before it.
async fn events_until(
    events: &mut broadcast::Receiver<Event>,
    id: JobId,
    last: fn(&Happened) -> bool,
) -> Vec<Happened> {
    let mut seen = Vec::new();
    loop {
        let event = next_event(events).await;
        if event.id != id {
            continue;
        }
        let done = last(&event.happened);
        seen.push(event.happened);
        if done {
            return seen;
        }
    }
}

/// [`events_until`] for jobs that read the time from the manual `clock`: at each retry of
/// `id`, moves the clock to when it is due.
async fn events_until_retried(
    events: &mut broadcast::Receiver<Event>,
    clock: &Clock,
    id: JobId,
    last: fn(&Happened) -> bool,
) -> Vec<Happened> {
    let mut seen = Vec::new();
    loop {
        let happened = events_until(events, id, |_| true).await.remove(0);
        if let Happened::Retrying { at, .. } = happened {
            clock.advance(Duration::from_millis((at - clock.now()) as u64));
        }
        let done = last(&happened);
        seen.push(happened);
        if done {
            return seen;
        }
    }
}

fn succeeded(happened: &Happened) -> bool {
    matches!(happened, Happened::Succeeded)
}

fn failed(happened: &Happened) -> bool {
    matches!(happened, Happened::Failed { .. })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_enqueued_in_a_write_that_commits_runs_and_its_row_goes() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([Step::Succeed]);
    let id = enqueue(&database, script.job::<Plain>("a")).await;
    let run = script.next_run().await;
    assert_eq!((run.label.as_str(), run.id, run.attempt), ("a", id, 1));
    events_until(&mut events, id, succeeded).await;
    assert_eq!(rows(&database).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_enqueued_in_a_write_that_rolls_back_never_runs() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let _jobs = start(&scratch, &database).await;
    let mut script = Scripted::new([]);
    let job: Plain = script.job("rolled back");
    database
        .write(move |tx| {
            super::enqueue(tx, &job)?;
            Err::<(), _>(db::Error::QueryReturnedNoRows)
        })
        .await
        .unwrap_err();
    // A job committed after it is the first to run: the rolled-back one never existed.
    let sentinel: Plain = script.job("sentinel");
    enqueue(&database, sentinel).await;
    assert_eq!(script.next_run().await.label, "sentinel");
    script.nothing_more_ran();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscriber_sees_a_job_start_progress_and_succeed_in_order() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let script = Scripted::new([Step::Progress(vec![(1, 3), (2, 3), (3, 3)])]);
    let id = enqueue(&database, script.job::<Plain>("progress")).await;
    assert_eq!(
        events_until(&mut events, id, succeeded).await,
        [
            Happened::Started { attempt: 1 },
            Happened::Progress { done: 1, total: 3 },
            Happened::Progress { done: 2, total: 3 },
            Happened::Progress { done: 3, total: 3 },
            Happened::Succeeded,
        ]
    );
    // Every event names the job's kind.
    let mut more = Scripted::new([Step::Succeed]);
    enqueue(&database, more.job::<Plain>("kind")).await;
    more.next_run().await;
    assert_eq!(next_event(&mut events).await.kind, Plain::KIND);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retryable_failure_is_retried_after_doubling_delays() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([
        Step::Retry("busy"),
        Step::Retry("still busy"),
        Step::Succeed,
    ]);
    let id = enqueue(&database, script.job::<Plain>("flaky")).await;
    let start = clock.now();
    let retrying = |happened: &Happened| matches!(happened, Happened::Retrying { .. });
    let mut errors = Vec::new();
    // The time stands still, so each retry is due its delay after the one before.
    let mut due = start;
    for (attempt, delay) in [(1, Plain::FIRST_RETRY), (2, Plain::FIRST_RETRY * 2)] {
        assert_eq!(script.next_run().await.attempt, attempt);
        let seen = events_until(&mut events, id, retrying).await;
        let Some(Happened::Retrying { at, error }) = seen.last() else {
            unreachable!("it ended with a retry")
        };
        due += delay.as_millis() as i64;
        assert_eq!(*at, due);
        errors.push(error.clone());
        // A moment before it is due, another job runs, and this one has not.
        clock.advance(Duration::from_millis((due - 1 - clock.now()) as u64));
        let mut sentinel = Scripted::new([Step::Succeed]);
        enqueue(&database, sentinel.job::<Wide>("sentinel")).await;
        sentinel.next_run().await;
        assert_eq!(rows_of(&database, "plain", "queued").await, 1);
        script.nothing_more_ran();
        clock.advance(Duration::from_millis(1));
    }
    assert_eq!(script.next_run().await.attempt, 3);
    events_until(&mut events, id, succeeded).await;
    assert_eq!(errors, ["busy", "still busy"]);
    assert_eq!(rows(&database).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_whose_attempts_are_used_is_failed_with_its_last_error() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([Step::Retry("one"), Step::Retry("two"), Step::Retry("three")]);
    let id = enqueue(&database, script.job::<Plain>("hopeless")).await;
    let seen = events_until_retried(&mut events, &clock, id, failed).await;
    assert_eq!(
        seen.last(),
        Some(&Happened::Failed {
            error: "three".into()
        })
    );
    for _ in 0..3 {
        script.next_run().await;
    }
    // Failed for good: its row cannot be claimed again.
    script.nothing_more_ran();
    assert_eq!(
        rows(&database).await,
        [Row {
            id,
            kind: "plain".into(),
            state: "failed".into(),
            attempts: 3,
            last_error: Some("three".into()),
            failed: true,
        }]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_permanent_failure_is_not_retried() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([Step::Permanent("not an image")]);
    let id = enqueue(&database, script.job::<Plain>("broken")).await;
    events_until(&mut events, id, failed).await;
    script.next_run().await;
    // Failed at once: its row cannot be claimed again.
    script.nothing_more_ran();
    let rows = rows(&database).await;
    assert_eq!((rows[0].state.as_str(), rows[0].attempts), ("failed", 1));
    assert_eq!(rows[0].last_error.as_deref(), Some("not an image"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panic_is_a_retryable_failure_and_the_runner_carries_on() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([Step::Panic("a bug in a job"), Step::Succeed]);
    let id = enqueue(&database, script.job::<Plain>("buggy")).await;
    let seen = events_until_retried(&mut events, &clock, id, succeeded).await;
    assert!(
        seen.iter().any(|happened| matches!(
            happened,
            Happened::Retrying { error, .. } if error.contains("a bug in a job")
        )),
        "{seen:?}"
    );
    assert_eq!(script.next_run().await.attempt, 1);
    assert_eq!(script.next_run().await.attempt, 2);
    let next = enqueue(&database, script.job::<Plain>("after")).await;
    assert_eq!(script.next_run().await.id, next);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_more_jobs_of_a_kind_run_at_once_than_its_limit() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let _jobs = start(&scratch, &database).await;
    let mut wide = Scripted::new(vec![Step::Gate; 5]);
    let mut narrow = Scripted::new(vec![Step::Gate; 2]);
    for _ in 0..5 {
        enqueue(&database, wide.job::<Wide>("wide")).await;
    }
    for _ in 0..2 {
        enqueue(&database, narrow.job::<Plain>("narrow")).await;
    }
    // Two of the wide kind and one of the other start, and no more.
    wide.next_run().await;
    wide.next_run().await;
    narrow.next_run().await;
    // A job of a third kind, enqueued after them all, is claimed by a pass that saw
    // them all. It having begun, the rows say how many of the others were claimed.
    let mut sentinel = Scripted::new([Step::Succeed]);
    enqueue(&database, sentinel.job::<Twice>("sentinel")).await;
    sentinel.next_run().await;
    assert_eq!(rows_of(&database, "wide", "running").await, 2);
    assert_eq!(rows_of(&database, "wide", "queued").await, 3);
    assert_eq!(rows_of(&database, "plain", "running").await, 1);
    assert_eq!(rows_of(&database, "plain", "queued").await, 1);
    wide.open_gate();
    narrow.open_gate();
    for _ in 0..3 {
        wide.next_run().await;
    }
    narrow.next_run().await;
    assert_eq!(wide.most_running(), 2);
    assert_eq!(narrow.most_running(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_cut_off_by_a_crash_runs_again_and_the_attempt_counts() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut script = Scripted::new([Step::Hang, Step::Succeed]);
    let id = enqueue(&database, script.job::<Plain>("cut off")).await;
    assert_eq!(script.next_run().await.attempt, 1);
    // Dropped without being stopped, as a crash would leave it.
    drop(jobs);
    let rows_after_crash = rows(&database).await;
    assert_eq!(
        (
            rows_after_crash[0].state.as_str(),
            rows_after_crash[0].attempts
        ),
        ("running", 1)
    );
    let jobs = start(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let run = script.next_run().await;
    assert_eq!((run.id, run.attempt), (id, 2));
    events_until(&mut events, id, succeeded).await;
    assert_eq!(rows(&database).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_cut_off_by_as_many_crashes_as_its_attempts_is_failed() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let mut script = Scripted::new([Step::Hang, Step::Hang]);
    let id = enqueue(&database, script.job::<Twice>("crashes the server")).await;
    for attempt in 1..=2 {
        let jobs = start(&scratch, &database).await;
        assert_eq!(script.next_run().await.attempt, attempt);
        drop(jobs);
    }
    // Starting fails the row before it returns, so nothing has been claimed.
    let _jobs = start(&scratch, &database).await;
    let rows = rows(&database).await;
    assert_eq!((rows[0].id, rows[0].state.as_str()), (id, "failed"));
    assert_eq!(rows[0].attempts, 2);
    assert!(
        rows[0]
            .last_error
            .as_deref()
            .unwrap()
            .contains("interrupted"),
        "{:?}",
        rows[0].last_error
    );
    // A job enqueued now is the next to run, the failed one never again.
    let mut sentinel = Scripted::new([Step::Succeed]);
    enqueue(&database, sentinel.job::<Plain>("sentinel")).await;
    sentinel.next_run().await;
    script.nothing_more_ran();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_finishes_within_the_stop_deadline_completes() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([Step::SucceedWhenAsked]);
    let id = enqueue(&database, script.job::<Plain>("nearly done")).await;
    script.next_run().await;
    // The job returns only once the stop has begun, and counts itself running until it
    // does. The stop's own future reads that when the stop ends: it waited for the job,
    // which a stop that gave up would not.
    let script_running = script.script.clone();
    let stopping = tokio::spawn(async move {
        jobs.stop(HANG).await.unwrap();
        script_running.running.load(Ordering::SeqCst)
    });
    assert_eq!(
        stopping.await.unwrap(),
        0,
        "the stop did not wait for the job"
    );
    events_until(&mut events, id, succeeded).await;
    assert_eq!(rows(&database).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_still_running_at_the_stop_deadline_is_requeued_with_its_attempt_refunded() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([Step::Hang, Step::Succeed]);
    let id = enqueue(&database, script.job::<Plain>("long")).await;
    script.next_run().await;
    // A test of the stop deadline itself: a job that never returns is given 200 ms.
    let started = Instant::now();
    jobs.stop(Duration::from_millis(200)).await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert_eq!(
        events_until(&mut events, id, |h| matches!(h, Happened::Requeued)).await,
        [Happened::Started { attempt: 1 }, Happened::Requeued]
    );
    let rows_after_stop = rows(&database).await;
    assert_eq!(
        (
            rows_after_stop[0].state.as_str(),
            rows_after_stop[0].attempts
        ),
        ("queued", 0)
    );
    let _jobs = start(&scratch, &database).await;
    assert_eq!(script.next_run().await.attempt, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_gives_up_when_asked_to_stop_is_requeued_at_once() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut script = Scripted::new([Step::StopWhenAsked]);
    enqueue(&database, script.job::<Plain>("polite")).await;
    script.next_run().await;
    // An hour's deadline, which the job's giving up must not wait for: [`HANG`] is far
    // shorter.
    tokio::time::timeout(HANG, jobs.stop(Duration::from_secs(3600)))
        .await
        .expect("the stop did not wait for the deadline")
        .unwrap();
    let rows = rows(&database).await;
    assert_eq!((rows[0].state.as_str(), rows[0].attempts), ("queued", 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_of_a_kind_no_one_registered_is_failed() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let script = Scripted::new([]);
    // One queued before the start, one after.
    let before = enqueue(&database, script.job::<Unregistered>("before")).await;
    let jobs = start(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let after = enqueue(&database, script.job::<Unregistered>("after")).await;
    // A job of a known kind enqueued after it is worked, so the unknown one was seen.
    let mut known = Scripted::new([Step::Succeed]);
    let id = enqueue(&database, known.job::<Plain>("known")).await;
    known.next_run().await;
    events_until(&mut events, id, succeeded).await;
    let rows = rows(&database).await;
    for (row, id) in rows.iter().zip([before, after]) {
        assert_eq!((row.id, row.state.as_str()), (id, "failed"), "{row:?}");
        assert!(
            row.last_error.as_deref().unwrap().contains("unregistered"),
            "{row:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_of_a_kind_no_one_registered_is_failed_while_every_kind_is_busy() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let (blobs, thumbnails, events) = services(&scratch);
    let _jobs = Jobs::recover(
        database.clone(),
        Kinds::new().add::<Plain>(),
        blobs,
        thumbnails,
        events,
    )
    .await
    .unwrap()
    .start();
    let mut busy = Scripted::new([Step::Hang]);
    enqueue(&database, busy.job::<Plain>("busy")).await;
    busy.next_run().await;
    let script = Scripted::new([]);
    let id = enqueue(&database, script.job::<Unregistered>("unknown")).await;
    let deadline = Instant::now() + HANG;
    loop {
        let rows = rows(&database).await;
        let row = rows.iter().find(|row| row.id == id).unwrap();
        if row.state == "failed" {
            break;
        }
        assert!(Instant::now() < deadline, "still {row:?}");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the unknown job failed; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_says_it_stopped_when_nothing_is_stopping_is_retried() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([Step::StoppedAnyway, Step::Succeed]);
    let id = enqueue(&database, script.job::<Plain>("confused")).await;
    let seen = events_until_retried(&mut events, &clock, id, succeeded).await;
    assert!(
        seen.iter()
            .any(|happened| matches!(happened, Happened::Retrying { .. })),
        "{seen:?}"
    );
    assert_eq!(script.next_run().await.attempt, 1);
    assert_eq!(script.next_run().await.attempt, 2);
}

#[test]
fn retries_wait_twice_as_long_each_time_up_to_an_hour() {
    let first = Duration::from_secs(10);
    assert_eq!(retry_delay(first, 1), Duration::from_secs(10));
    assert_eq!(retry_delay(first, 2), Duration::from_secs(20));
    assert_eq!(retry_delay(first, 4), Duration::from_secs(80));
    assert_eq!(retry_delay(first, 9), Duration::from_secs(2560));
    assert_eq!(retry_delay(first, 10), Duration::from_secs(3600));
    assert_eq!(retry_delay(first, u32::MAX), Duration::from_secs(3600));
}

#[test]
#[should_panic(expected = "registered twice")]
fn a_kind_registered_twice_is_a_bug() {
    let _ = Kinds::new().add::<Plain>().add::<Plain>();
}

#[tokio::test]
async fn a_kind_is_enqueued_unless_one_is_queued_or_running() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let script = Scripted::new([]);
    let unless_pending =
        |job: Plain| database.write(move |tx| super::enqueue_unless_pending(tx, &job));
    let first = unless_pending(script.job("first")).await.unwrap();
    assert!(first.is_some());
    assert_eq!(unless_pending(script.job("second")).await.unwrap(), None);
    // Another kind is not in the way.
    enqueue(&database, script.job::<Wide>("wide")).await;
    database
        .write(move |tx| tx.execute("UPDATE jobs SET state = 'running' WHERE id = ?1", [first]))
        .await
        .unwrap();
    assert_eq!(unless_pending(script.job("third")).await.unwrap(), None);
    database
        .write(move |tx| {
            tx.execute(
                "UPDATE jobs SET state = 'failed', failed_at = 0 WHERE id = ?1",
                [first],
            )
        })
        .await
        .unwrap();
    // A failed one is not pending.
    let fourth = unless_pending(script.job("fourth")).await.unwrap();
    assert!(fourth.is_some());
    let kinds: Vec<String> = rows(&database)
        .await
        .into_iter()
        .map(|row| row.kind)
        .collect();
    assert_eq!(kinds, ["plain", "wide", "plain"]);
}

// The ending.

/// The endings written down so far: each job's label, and its own row's state as the
/// ending's write saw it.
async fn endings(database: &Database) -> Vec<(String, Option<String>)> {
    database
        .read(|connection| {
            let exists: bool = connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'endings')",
                [],
                |row| row.get(0),
            )?;
            if !exists {
                return Ok(Vec::new());
            }
            connection
                .prepare("SELECT label, state FROM endings ORDER BY rowid")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<Vec<_>, db::Error>>()
        })
        .await
        .unwrap()
}

/// The next change to items or refusal on the hub.
async fn next_change(hub: &mut crate::events::Subscription) -> hoard_api::ServerEvent {
    loop {
        let next = tokio::time::timeout(HANG, hub.next())
            .await
            .expect("a change arrived")
            .unwrap();
        if let crate::events::Next::Event(published) = next
            && matches!(
                published.event,
                hoard_api::ServerEvent::ItemsChanged { .. }
                    | hoard_api::ServerEvent::ItemRefused { .. }
            )
        {
            return published.event;
        }
    }
}

fn ended_change() -> hoard_api::ServerEvent {
    hoard_api::ServerEvent::ItemsChanged {
        items: vec![ENDED],
        many: false,
        places: vec![hoard_api::Place::All],
        device: Some(7),
    }
}

fn ended_refusal() -> hoard_api::ServerEvent {
    hoard_api::ServerEvent::ItemRefused {
        item: ENDED,
        reason: hoard_api::RefusalReason::NotConvertible,
        device: Some(7),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_succeeds_ends_in_the_write_that_deletes_its_row_and_its_change_follows_the_commit()
 {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let (jobs, hub) = start_with_hub(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut changes = hub.subscribe(None);
    let script = Scripted::new([Step::Succeed]);
    let id = enqueue(&database, script.job::<Ending>("succeeds")).await;
    assert_eq!(next_change(&mut changes).await, ended_change());
    // Published once the write has committed: what it wrote is there to read.
    assert_eq!(endings(&database).await, [("succeeds".into(), None)]);
    events_until(&mut events, id, succeeded).await;
    assert_eq!(rows(&database).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_fails_for_good_ends_in_the_write_that_fails_it() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let (jobs, hub) = start_with_hub(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut changes = hub.subscribe(None);
    let script = Scripted::new([Step::Permanent("broken")]);
    let id = enqueue(&database, script.job::<Ending>("fails")).await;
    // Told it failed, the ending answers a refusal, which the hub publishes.
    assert_eq!(next_change(&mut changes).await, ended_refusal());
    assert_eq!(
        endings(&database).await,
        [("fails".into(), Some("failed".into()))]
    );
    events_until(&mut events, id, failed).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_is_no_ending() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let mut events = jobs.subscribe();
    let script = Scripted::new([Step::Retry("busy"), Step::Succeed]);
    let id = enqueue(&database, script.job::<Ending>("flaky")).await;
    let seen = events_until_retried(&mut events, &clock, id, succeeded).await;
    assert!(
        seen.iter()
            .any(|happened| matches!(happened, Happened::Retrying { .. })),
        "{seen:?}"
    );
    // The ending's write comes before the event, so every ending is written by now.
    assert_eq!(endings(&database).await, [("flaky".into(), None)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_requeue_is_no_ending() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut script = Scripted::new([Step::StopWhenAsked]);
    enqueue(&database, script.job::<Ending>("stopped")).await;
    script.next_run().await;
    // The stop returns once the job's end is written down.
    jobs.stop(HANG).await.unwrap();
    let rows = rows(&database).await;
    assert_eq!((rows[0].state.as_str(), rows[0].attempts), ("queued", 0));
    assert_eq!(endings(&database).await, []);
}

/// Has the next endings of `script`'s [`Ending`] jobs fail their write, `times` times.
fn fail_endings(script: &Scripted, times: usize) {
    ENDS.lock()
        .unwrap()
        .insert(script.number, vec![End::Fail; times].into());
}

/// How many of the endings set for `script` have not been taken.
fn endings_left(script: &Scripted) -> usize {
    ENDS.lock().unwrap()[&script.number].len()
}

/// Waits until a failed finishing write waits on `clock` for its next try. The scheduler
/// waits on it only for a queued job that is not due, and the tests here have none.
async fn next_try_waits(clock: &Clock) {
    let deadline = Instant::now() + HANG;
    while clock.waiters() == 0 {
        assert!(Instant::now() < deadline, "no finishing write waits");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces a failed finishing write; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finishing_write_is_not_tried_again_before_its_delay() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let mut events = jobs.subscribe();
    let script = Scripted::new([Step::Permanent("broken")]);
    fail_endings(&script, 1);
    let id = enqueue(&database, script.job::<Ending>("late")).await;
    next_try_waits(&clock).await;
    let due = clock.now() + Ending::FIRST_RETRY.as_millis() as i64;
    // A moment before it is due, another job runs and ends, and this one has not.
    clock.advance(Ending::FIRST_RETRY - Duration::from_millis(1));
    let sentinel = Scripted::new([Step::Succeed]);
    let sentinel_id = enqueue(&database, sentinel.job::<Plain>("sentinel")).await;
    events_until(&mut events, sentinel_id, succeeded).await;
    assert_eq!(rows_of(&database, "ending", "running").await, 1);
    clock.advance(Duration::from_millis(1));
    events_until(&mut events, id, failed).await;
    // It failed when that was written down, not at the first try.
    let failed_at: i64 = database
        .read(move |connection| {
            connection.query_row("SELECT failed_at FROM jobs WHERE id = ?1", [id], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(failed_at, due);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_whose_own_write_fails_is_written_down_by_a_later_try() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    // Fails the first write that notes a job's failure "busy".
    let tried = Arc::new(AtomicUsize::new(0));
    database
        .write({
            let tried = tried.clone();
            move |tx| {
                let flags = rusqlite::functions::FunctionFlags::SQLITE_UTF8;
                tx.create_scalar_function("fail_once", 0, flags, move |_| {
                    match tried.fetch_add(1, Ordering::SeqCst) {
                        0 => Err(db::Error::UserFunctionError("not yet".into())),
                        _ => Ok(0),
                    }
                })?;
                tx.execute_batch(
                    "CREATE TEMP TRIGGER fails_once BEFORE UPDATE ON main.jobs \
                     WHEN OLD.state = 'running' AND NEW.last_error = 'busy' BEGIN SELECT fail_once(); END",
                )
            }
        })
        .await
        .unwrap();
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let mut events = jobs.subscribe();
    let script = Scripted::new([Step::Retry("busy"), Step::Succeed]);
    let id = enqueue(&database, script.job::<Plain>("flaky")).await;
    next_try_waits(&clock).await;
    clock.advance(Plain::FIRST_RETRY);
    let seen = events_until_retried(&mut events, &clock, id, succeeded).await;
    assert!(
        matches!(
            &seen[..],
            [
                Happened::Started { attempt: 1 },
                Happened::Retrying { error, .. },
                Happened::Started { attempt: 2 },
                Happened::Succeeded,
            ] if error == "busy"
        ),
        "{seen:?}"
    );
    assert_eq!(tried.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finishing_write_that_fails_is_retried_without_running_the_job_again() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let (jobs, hub) = start_with_hub(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut changes = hub.subscribe(None);
    let script = Scripted::new([Step::Succeed]);
    fail_endings(&script, 2);
    let id = enqueue(&database, script.job::<Ending>("unlucky")).await;
    // One attempt began, and it is the one that succeeded.
    assert_eq!(
        events_until(&mut events, id, succeeded).await,
        [Happened::Started { attempt: 1 }, Happened::Succeeded]
    );
    assert_eq!(endings_left(&script), 0);
    assert_eq!(endings(&database).await, [("unlucky".into(), None)]);
    assert_eq!(next_change(&mut changes).await, ended_change());
    assert_eq!(rows(&database).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failure_whose_finishing_write_fails_is_written_down_by_a_later_try() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let (jobs, hub) = start_with_hub(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut changes = hub.subscribe(None);
    let script = Scripted::new([Step::Permanent("broken")]);
    fail_endings(&script, 1);
    let id = enqueue(&database, script.job::<Ending>("broken")).await;
    let error = "broken".to_owned();
    assert_eq!(
        events_until(&mut events, id, failed).await,
        [Happened::Started { attempt: 1 }, Happened::Failed { error }]
    );
    assert_eq!(
        endings(&database).await,
        [("broken".into(), Some("failed".into()))]
    );
    assert_eq!(next_change(&mut changes).await, ended_refusal());
    // The job's own error, and none of the write's.
    assert_eq!(
        rows(&database).await[0].last_error.as_deref(),
        Some("broken")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_whose_finishing_write_keeps_failing_frees_its_slot_and_is_requeued_by_a_stop() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let jobs = start(&scratch, &database).await;
    let mut events = jobs.subscribe();
    let mut script = Scripted::new([Step::Succeed]);
    fail_endings(&script, 5);
    let id = enqueue(&database, script.job::<Ending>("hopeless")).await;
    script.next_run().await;
    // Its kind runs one job at a time, so the next one ends only once the slot is free.
    let next = Scripted::new([Step::Succeed]);
    let next_id = enqueue(&database, next.job::<Ending>("next")).await;
    events_until(&mut events, next_id, succeeded).await;
    // Every failure was taken: a sixth try would have written the ending.
    assert_eq!(endings_left(&script), 0);
    assert_eq!(endings(&database).await, [("next".into(), None)]);
    let row = |state: &str, attempts| Row {
        id,
        kind: "ending".into(),
        state: state.into(),
        attempts,
        last_error: None,
        failed: false,
    };
    assert_eq!(rows(&database).await, [row("running", 1)]);
    script.nothing_more_ran();

    jobs.stop(HANG).await.unwrap();
    assert_eq!(
        events_until(&mut events, id, |h| matches!(h, Happened::Requeued)).await,
        [Happened::Requeued]
    );
    assert_eq!(rows(&database).await, [row("queued", 0)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_does_not_wait_for_a_finishing_write_to_be_due_again() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    // It never moves, so the wait after the failed write would never end by itself.
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let script = Scripted::new([Step::Succeed]);
    fail_endings(&script, 1);
    enqueue(&database, script.job::<Ending>("waiting")).await;
    next_try_waits(&clock).await;
    tokio::time::timeout(HANG, jobs.stop(Duration::from_secs(3600)))
        .await
        .expect("the stop did not wait for the next try")
        .unwrap();
    // The stop has the write tried once more, at once.
    assert_eq!(endings(&database).await, [("waiting".into(), None)]);
    assert_eq!(rows(&database).await, []);
}

// Steps in tasks of their own.

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_waits_past_its_deadline_for_a_step_a_job_began() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    // A grace no hang bound reaches: the stop must end with the step.
    let jobs = start_with_grace(&scratch, &database, Duration::from_secs(3600)).await;
    let mut events = jobs.subscribe();
    let script = Scripted::new([Step::Apart]);
    let id = enqueue(&database, script.job::<Plain>("apart")).await;
    step_waits(&script).await;
    // What the stop found when it returned.
    let stopping = tokio::spawn({
        let script = script.script.clone();
        async move {
            jobs.stop(Duration::ZERO).await.unwrap();
            *script.apart.borrow()
        }
    });
    // The deadline has passed once the job is dropped and written down as requeued.
    events_until(&mut events, id, |h| matches!(h, Happened::Requeued)).await;
    // A stop that did not wait has one write left, and writes are one at a time: it would
    // be over well within these.
    for _ in 0..50 {
        database.write(|_| Ok::<_, db::Error>(())).await.unwrap();
    }
    assert!(!stopping.is_finished(), "the stop left the step running");
    script.open_gate();
    let found = tokio::time::timeout(HANG, stopping)
        .await
        .expect("the stop ended with the step")
        .unwrap();
    assert_eq!(found, Apart::Finished);
    assert_eq!(rows_of(&database, "plain", "queued").await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_still_running_after_the_grace_is_cut_before_the_stop_returns() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let grace = Duration::from_millis(100);
    let jobs = start_with_grace(&scratch, &database, grace).await;
    let script = Scripted::new([Step::Apart]);
    enqueue(&database, script.job::<Plain>("endless")).await;
    step_waits(&script).await;
    // A test of the grace itself: the gate never opens.
    let started = Instant::now();
    tokio::time::timeout(HANG, jobs.stop(Duration::ZERO))
        .await
        .expect("the stop cut the step off")
        .unwrap();
    assert_eq!(*script.script.apart.borrow(), Apart::Cut);
    assert!(started.elapsed() >= grace);
    assert_eq!(rows_of(&database, "plain", "queued").await, 1);
}

#[tokio::test(start_paused = true)]
async fn the_grace_is_counted_from_the_deadline() {
    // Blocking work holds the paused clock still, so that it moves only as said here.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let holding = tokio::task::spawn_blocking(move || held.recv());
    let scratch = Scratch::new();
    let database = open(&scratch);
    let grace = Duration::from_secs(3600);
    let jobs = start_with_grace(&scratch, &database, grace).await;
    let script = Scripted::new([Step::Apart]);
    enqueue(&database, script.job::<Plain>("endless")).await;
    step_waits(&script).await;
    // The stop's deadline is on the real clock, less than `HANG` past the paused clock's
    // start. The runner only gets to dropping the job when the grace is over too.
    tokio::time::advance(HANG + grace).await;
    drop(release);
    let _ = holding.await;
    let began = tokio::time::Instant::now();
    jobs.stop(Duration::ZERO).await.unwrap();
    assert_eq!(*script.script.apart.borrow(), Apart::Cut);
    assert!(began.elapsed() < grace, "the step had the grace over again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panic_in_a_step_is_its_jobs() {
    let scratch = Scratch::new();
    let database = open(&scratch);
    let clock = Clock::manual();
    let jobs = start_with_clock(&scratch, &database, &clock).await;
    let mut events = jobs.subscribe();
    let script = Scripted::new([Step::PanicApart("a bug in a step"), Step::Succeed]);
    let id = enqueue(&database, script.job::<Plain>("buggy")).await;
    let seen = events_until_retried(&mut events, &clock, id, succeeded).await;
    assert!(
        seen.iter().any(|happened| matches!(
            happened,
            Happened::Retrying { error, .. } if error.contains("a bug in a step")
        )),
        "{seen:?}"
    );
}

#[tokio::test]
async fn a_step_begun_after_a_cut_is_stopped() {
    let scratch = Scratch::new();
    let (blobs, thumbnails, hub) = services(&scratch);
    let (context, _events, _stop) = Context::for_test(open(&scratch), blobs, thumbnails, hub);
    context.steps.cut();
    let failure = context
        .step::<(), _>(async { panic!("the step ran") })
        .await
        .unwrap_err();
    assert_eq!(failure.reason, Reason::Stopped);
}
