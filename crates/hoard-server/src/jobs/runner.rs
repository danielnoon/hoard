//! The runner: recovery at the start, then one scheduler task that claims due jobs and
//! a task per running job.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::Transaction;
use tokio::sync::{Notify, broadcast, watch};
use tokio::task::{JoinError, JoinHandle, JoinSet};

use super::{
    Clock, Context, Event, Failure, Happened, JobId, Kind, Kinds, Outcome, Reason, STEP_GRACE,
    Steps, now_ms, retry_delay,
};
use crate::blobs::BlobStore;
use crate::db::{self, Database};
use crate::events::Events;
use crate::probe::Programs;
use crate::thumbnails::Thumbnails;

/// How many events a subscriber may fall behind before it misses some.
const EVENTS: usize = 1024;

/// What a job cut off by a crash or a stop is noted with.
const INTERRUPTED: &str = "interrupted: the server stopped while the job ran";

/// How long the scheduler waits before trying again when the database fails it.
const AFTER_A_DATABASE_ERROR: Duration = Duration::from_secs(1);

/// How many times the write that ends an attempt is tried before the job is left marked
/// running, for the stop or the next start to queue again.
const ENDING_TRIES: u32 = 5;

/// The jobs, recovered from the last run and ready to start.
#[derive(Debug)]
pub struct Runner {
    database: Database,
    blobs: BlobStore,
    thumbnails: Thumbnails,
    hub: Events,
    programs: Programs,
    kinds: Arc<Kinds>,
    /// The highest job ID whose kind has been checked.
    checked: JobId,
    /// Made here, so that a subscriber made before the start misses nothing.
    events: broadcast::Sender<Event>,
    clock: Clock,
    /// How long a stop waits past its deadline for the steps jobs began.
    grace: Duration,
}

/// The running jobs. [`Jobs::stop`] stops them; dropping this without stopping aborts
/// every job and writes nothing, as a crash would.
#[derive(Debug)]
pub struct Jobs {
    events: broadcast::Sender<Event>,
    stop: watch::Sender<Option<Instant>>,
    scheduler: Option<JoinHandle<Result<(), db::Error>>>,
}

impl Jobs {
    /// Finds what the last run left. The library's lock admits one server, so a job
    /// still marked running was cut off by a crash: it is queued again with that attempt
    /// counted, or failed if it has none left. Queued or running jobs of kinds not in
    /// `kinds` are failed. The jobs are given `blobs`, `thumbnails` and `events` through their
    /// [`Context`].
    pub async fn recover(
        database: Database,
        kinds: Kinds,
        blobs: BlobStore,
        thumbnails: Thumbnails,
        events: Events,
    ) -> Result<Runner, db::Error> {
        let kinds = Arc::new(kinds);
        let checked = database
            .write({
                let kinds = kinds.clone();
                move |tx| recover(tx, &kinds, now_ms())
            })
            .await?;
        Ok(Runner {
            database,
            blobs,
            thumbnails,
            hub: events,
            programs: Programs::default(),
            kinds,
            checked,
            events: broadcast::channel(EVENTS).0,
            clock: Clock::System,
            grace: STEP_GRACE,
        })
    }

    /// What happens to jobs from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Stops taking jobs and lets those running finish until `deadline` has passed;
    /// [`Context::stopping`] tells them. Those still running then are dropped, and they,
    /// and those that gave up with [`Failure::stopped`], go back to the queue with the
    /// attempt refunded. A step one of them began ([`Context::step`]) has until
    /// [`STEP_GRACE`] past the deadline to finish and is then cut off, so no step is running
    /// when this returns, except one database write or one call already on a blocking
    /// thread, which may be removing the thumbnails of a whole batch. A blocking call that a
    /// dropped job made outside a step is not waited for either.
    pub async fn stop(mut self, deadline: Duration) -> Result<(), db::Error> {
        self.stop.send_replace(Some(Instant::now() + deadline));
        let scheduler = self.scheduler.take().expect("taken only here or on drop");
        match scheduler.await {
            Ok(stopped) => stopped,
            Err(error) => std::panic::resume_unwind(error.into_panic()),
        }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        if let Some(scheduler) = self.scheduler.take() {
            // Its job tasks go with it.
            scheduler.abort();
        }
    }
}

impl Runner {
    /// The same runner whose jobs publish to `events`.
    pub fn with_events(self, events: Events) -> Runner {
        Runner {
            hub: events,
            ..self
        }
    }

    /// The same runner whose jobs are given `programs`. Only a kind that reads them
    /// from [`Context::programs`] runs them, which only `probe` does so far.
    pub fn with_programs(self, programs: Programs) -> Runner {
        Runner { programs, ..self }
    }

    /// The same runner, reading the time from `clock`.
    #[cfg(test)]
    pub(crate) fn with_clock(self, clock: Clock) -> Runner {
        Runner { clock, ..self }
    }

    /// The same runner, whose stop waits `grace` for the steps jobs began.
    #[cfg(test)]
    pub(crate) fn with_grace(self, grace: Duration) -> Runner {
        Runner { grace, ..self }
    }

    /// What happens to jobs from the start on, the first job included.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Starts working jobs, on the current tokio runtime.
    pub fn start(self) -> Jobs {
        let events = self.events;
        let (stop, stopping) = watch::channel(None);
        let scheduler = Scheduler {
            inserts: self.database.inserts("jobs"),
            database: self.database,
            blobs: self.blobs,
            thumbnails: self.thumbnails,
            hub: self.hub,
            programs: self.programs,
            kinds: self.kinds,
            checked: self.checked,
            clock: self.clock,
            grace: self.grace,
            steps: Steps::new(),
            events: events.clone(),
            stop: stopping,
            running: HashMap::new(),
            tasks: JoinSet::new(),
            deadline_passed: watch::Sender::new(false),
        };
        Jobs {
            events,
            stop,
            scheduler: Some(tokio::spawn(scheduler.run())),
        }
    }
}

struct Scheduler {
    database: Database,
    blobs: BlobStore,
    thumbnails: Thumbnails,
    hub: Events,
    programs: Programs,
    kinds: Arc<Kinds>,
    checked: JobId,
    clock: Clock,
    grace: Duration,
    /// The steps the jobs run in tasks of their own.
    steps: Steps,
    events: broadcast::Sender<Event>,
    stop: watch::Receiver<Option<Instant>>,
    inserts: Arc<Notify>,
    /// How many jobs of each kind are running.
    running: HashMap<&'static str, usize>,
    /// One task per running job, which returns its kind.
    tasks: JoinSet<&'static str>,
    /// Set when a stop's deadline has passed: the jobs still running are dropped.
    deadline_passed: watch::Sender<bool>,
}

/// What woke the scheduler.
enum Woken {
    Stopping,
    Finished(Result<&'static str, JoinError>),
    Other,
}

impl Scheduler {
    async fn run(mut self) -> Result<(), db::Error> {
        loop {
            let stop_at = *self.stop.borrow_and_update();
            if let Some(deadline) = stop_at {
                return self.drain(deadline).await;
            }
            // Also when every kind is full, to fail new jobs of kinds no one registered.
            let next_due = match self.claim().await {
                Ok(next_due) => next_due,
                Err(error) => {
                    tracing::error!("the jobs could not be read: {error}");
                    Some(self.clock.now() + AFTER_A_DATABASE_ERROR.as_millis() as i64)
                }
            };
            let woken = tokio::select! {
                changed = self.stop.changed() => match changed {
                    Ok(()) => Woken::Stopping,
                    // `Jobs` is gone, and aborts this task.
                    Err(_) => std::future::pending().await,
                },
                Some(finished) = self.tasks.join_next() => Woken::Finished(finished),
                () = self.inserts.notified() => Woken::Other,
                () = until(&self.clock, next_due) => Woken::Other,
            };
            match woken {
                Woken::Finished(finished) => self.finished(finished),
                Woken::Stopping | Woken::Other => {}
            }
        }
    }

    /// The kinds with room for another job, and how much.
    fn free(&self) -> Vec<(&'static str, usize)> {
        self.kinds
            .iter()
            .filter_map(|kind| {
                let running = self.running.get(kind.name).copied().unwrap_or(0);
                let free = kind.concurrency.saturating_sub(running);
                (free > 0).then_some((kind.name, free))
            })
            .collect()
    }

    /// Claims the due jobs there is room for and starts them. Returns when the next
    /// queued job of a kind with room left is due.
    async fn claim(&mut self) -> Result<Option<i64>, db::Error> {
        let free = self.free();
        let names = self.kinds.names_json();
        let checked = self.checked;
        let now = self.clock.now();
        let claim = self
            .database
            .write(move |tx| claim(tx, &free, &names, checked, now))
            .await?;
        self.checked = claim.checked;
        // Jobs claimed as the stop came are not started; draining queues them again.
        if self.stop.borrow().is_none() {
            for claimed in claim.claimed {
                self.start(claimed);
            }
        }
        Ok(claim.next_due)
    }

    fn start(&mut self, claimed: Claimed) {
        let kind = self
            .kinds
            .get(&claimed.kind)
            .expect("only registered kinds are claimed");
        *self.running.entry(kind.name).or_default() += 1;
        let context = Context {
            id: claimed.id,
            kind: kind.name,
            attempt: claimed.attempt,
            database: self.database.clone(),
            blobs: self.blobs.clone(),
            thumbnails: self.thumbnails.clone(),
            hub: self.hub.clone(),
            programs: self.programs,
            events: self.events.clone(),
            stop: self.stop.clone(),
            steps: self.steps.clone(),
        };
        let _ = self.events.send(Event {
            id: claimed.id,
            kind: kind.name,
            happened: Happened::Started {
                attempt: claimed.attempt,
            },
        });
        let database = self.database.clone();
        let clock = self.clock.clone();
        let events = self.events.clone();
        let hub = self.hub.clone();
        let stop = self.stop.clone();
        let mut deadline_passed = self.deadline_passed.subscribe();
        let payload = claimed.payload.clone();
        self.tasks.spawn(async move {
            // A task of its own, so that a panic in the job is caught here.
            let mut job = AbortOnDrop(tokio::spawn((kind.run)(claimed.payload, context)));
            let ended = tokio::select! {
                ended = &mut job.0 => ended,
                () = async {
                    // An error means the scheduler is gone, which aborts this task.
                    if deadline_passed.wait_for(|passed| *passed).await.is_err() {
                        std::future::pending::<()>().await;
                    }
                } => {
                    // Waits until the job has been dropped, so nothing it does lands
                    // after its end is written down, except a step it began
                    // (`Context::step`), which the drain waits for. That is safe since
                    // each kind's work is the same when run again and reconcile clears
                    // what a cut-off batch leaves.
                    job.0.abort();
                    (&mut job.0).await
                }
            };
            let outcome = match ended {
                Ok(outcome) => outcome,
                Err(error) if error.is_cancelled() => Err(Failure::stopped()),
                Err(error) => Err(Failure::retry(panic_message(error))),
            };
            finish(
                &database,
                &clock,
                &events,
                &hub,
                Attempt {
                    kind,
                    id: claimed.id,
                    attempt: claimed.attempt,
                    payload,
                },
                outcome,
                stop,
            )
            .await;
            kind.name
        });
    }

    fn finished(&mut self, finished: Result<&'static str, JoinError>) {
        match finished {
            Ok(kind) => {
                let running = self.running.get_mut(kind).expect("a running kind");
                *running -= 1;
            }
            // The task only ends its job's bookkeeping, which does not panic, and is
            // aborted only with the scheduler.
            Err(error) => std::panic::resume_unwind(error.into_panic()),
        }
    }

    /// Waits for the running jobs until `deadline`, then drops those still running,
    /// which go back to the queue with the attempt refunded, as do jobs claimed as the
    /// stop came. The steps they began have the grace, counted from `deadline`, to finish
    /// and are then cut off.
    async fn drain(mut self, deadline: Instant) -> Result<(), db::Error> {
        #[allow(clippy::disallowed_methods, reason = "the drain deadline")]
        let timeout = tokio::time::sleep_until(deadline.into());
        tokio::pin!(timeout);
        loop {
            tokio::select! {
                finished = self.tasks.join_next() => match finished {
                    Some(finished) => self.finished(finished),
                    None => break,
                },
                () = &mut timeout => {
                    // Each task drops its job, then writes down that it was requeued.
                    self.deadline_passed.send_replace(true);
                    while let Some(finished) = self.tasks.join_next().await {
                        self.finished(finished);
                    }
                    break;
                }
            }
        }
        // Every job has ended or been dropped, so no step begins any more.
        let grace_ends = tokio::time::Instant::from(deadline + self.grace);
        if tokio::time::timeout_at(grace_ends, self.steps.none_running())
            .await
            .is_err()
        {
            tracing::warn!(
                "a job's step was still running {:?} past the stop deadline and is cut off",
                self.grace
            );
            self.steps.cut();
            self.steps.none_running().await;
        }
        // Only a job whose end could not be written down is still marked running.
        let now = self.clock.now();
        let requeued = self
            .database
            .write(move |tx| requeue_interrupted(tx, now))
            .await?;
        for (id, kind) in requeued {
            if let Some(kind) = self.kinds.get(&kind) {
                let _ = self.events.send(Event {
                    id,
                    kind: kind.name,
                    happened: Happened::Requeued,
                });
            }
        }
        Ok(())
    }
}

/// The attempt whose end [`finish`] writes down.
struct Attempt {
    kind: Kind,
    id: JobId,
    attempt: u32,
    payload: String,
}

/// Writes down how an attempt ended and publishes it. A job that succeeded or failed for
/// good has ended: its kind's [`Job::ended`](super::Job::ended) writes in the same
/// transaction, and what that answers is published on `hub` once it has committed.
///
/// If that write fails it alone is tried again, [`ENDING_TRIES`] times in all, waiting
/// between them as between attempts. A stop ends the wait and leaves one more try. When
/// none succeeds the row stays running and nothing is published: the stop or the next
/// start queues the job again.
async fn finish(
    database: &Database,
    clock: &Clock,
    events: &broadcast::Sender<Event>,
    hub: &Events,
    attempt: Attempt,
    outcome: Result<(), Failure>,
    mut stop: watch::Receiver<Option<Instant>>,
) {
    let Attempt {
        kind,
        id,
        attempt,
        payload,
    } = attempt;
    let stopping = stop.borrow().is_some();
    let happened = match outcome {
        Ok(()) => Happened::Succeeded,
        Err(failure) if failure.reason == Reason::Stopped && stopping => Happened::Requeued,
        Err(failure) if failure.reason == Reason::Permanent || attempt >= kind.max_attempts => {
            Happened::Failed {
                error: failure.message,
            }
        }
        Err(failure) => Happened::Retrying {
            at: after(clock.now(), retry_delay(kind.first_retry, attempt)),
            error: failure.message,
        },
    };
    let ends = match happened {
        Happened::Succeeded => Some(Outcome::Succeeded),
        Happened::Failed { .. } => Some(Outcome::Failed),
        _ => None,
    };
    let mut tried = 0;
    let mut last = false;
    let notices = loop {
        let written = database
            .write({
                let (happened, payload) = (happened.clone(), payload.clone());
                let now = clock.now();
                move |tx| {
                    record(tx, id, &happened, now)?;
                    match ends {
                        Some(outcome) => (kind.ended)(&payload, tx, outcome),
                        None => Ok(Vec::new()),
                    }
                }
            })
            .await;
        let error = match written {
            Ok(notices) => break notices,
            Err(error) => error,
        };
        tried += 1;
        if last || tried == ENDING_TRIES {
            // The row stays running, and the stop or the next start finds it.
            tracing::error!(
                job = id,
                kind = kind.name,
                "how the job ended could not be written down: {error}"
            );
            return;
        }
        tracing::warn!(
            job = id,
            kind = kind.name,
            "how the job ended could not be written down, to be tried again: {error}"
        );
        let due = after(clock.now(), retry_delay(kind.first_retry, tried));
        tokio::select! {
            () = clock.until(due) => {}
            () = stopped(&mut stop) => last = true,
        }
    };
    match &happened {
        Happened::Retrying { error, .. } => {
            tracing::warn!(
                job = id,
                kind = kind.name,
                attempt,
                "failed, to be retried: {error}"
            )
        }
        Happened::Failed { error } => {
            tracing::warn!(job = id, kind = kind.name, attempt, "failed: {error}")
        }
        _ => {}
    }
    for notice in notices {
        hub.notice(notice);
    }
    let _ = events.send(Event {
        id,
        kind: kind.name,
        happened,
    });
}

/// The time `delay` after `now`.
fn after(now: i64, delay: Duration) -> i64 {
    now.saturating_add(i64::try_from(delay.as_millis()).unwrap_or(i64::MAX))
}

/// Returns once the server is stopping.
async fn stopped(stop: &mut watch::Receiver<Option<Instant>>) {
    // An error means `Jobs` is gone, which aborts the caller.
    if stop.wait_for(Option::is_some).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// A task that is aborted when this is dropped.
struct AbortOnDrop<T>(JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn panic_message(error: JoinError) -> String {
    match error.try_into_panic() {
        Ok(panic) => {
            let message = panic
                .downcast_ref::<&str>()
                .map(|message| message.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic with no message".into());
            format!("panicked: {message}")
        }
        Err(error) => error.to_string(),
    }
}

/// Waits until `clock` reaches `at`, or for ever if there is none.
async fn until(clock: &Clock, at: Option<i64>) {
    match at {
        Some(at) => clock.until(at).await,
        None => std::future::pending().await,
    }
}

/// See [`Jobs::recover`]. Returns the highest job ID.
fn recover(tx: &Transaction, kinds: &Kinds, now: i64) -> Result<JobId, db::Error> {
    tx.execute(
        "UPDATE jobs SET state = 'failed', failed_at = ?2,
             last_error = 'no job kind ' || kind || ' is registered'
         WHERE state IN ('queued', 'running')
           AND kind NOT IN (SELECT value FROM json_each(?1))",
        (kinds.names_json(), now),
    )?;
    for kind in kinds.iter() {
        tx.execute(
            "UPDATE jobs SET state = 'failed', failed_at = ?3, last_error = ?4
             WHERE state = 'running' AND kind = ?1 AND attempts >= ?2",
            (kind.name, kind.max_attempts, now, INTERRUPTED),
        )?;
        tx.execute(
            "UPDATE jobs SET state = 'queued', run_at = ?2, last_error = ?3
             WHERE state = 'running' AND kind = ?1",
            (kind.name, now, INTERRUPTED),
        )?;
    }
    highest_id(tx, 0)
}

fn highest_id(tx: &Transaction, otherwise: JobId) -> Result<JobId, db::Error> {
    tx.query_row(
        "SELECT coalesce(max(id), ?1) FROM jobs",
        [otherwise],
        |row| row.get(0),
    )
}

struct Claim {
    claimed: Vec<Claimed>,
    next_due: Option<i64>,
    checked: JobId,
}

struct Claimed {
    id: JobId,
    kind: String,
    payload: String,
    attempt: u32,
}

/// Fails the jobs enqueued since `checked` whose kind is not in `names`, claims the due
/// jobs of each kind in `free` up to its room, and finds when the next queued job of a
/// kind with room left is due.
fn claim(
    tx: &Transaction,
    free: &[(&'static str, usize)],
    names: &str,
    checked: JobId,
    now: i64,
) -> Result<Claim, db::Error> {
    let unknown = tx.execute(
        "UPDATE jobs SET state = 'failed', failed_at = ?3,
             last_error = 'no job kind ' || kind || ' is registered'
         WHERE id > ?1 AND state = 'queued'
           AND kind NOT IN (SELECT value FROM json_each(?2))",
        (checked, names, now),
    )?;
    if unknown > 0 {
        tracing::error!("{unknown} jobs of kinds no one registered were failed");
    }
    let checked = highest_id(tx, checked)?;
    let mut take = tx.prepare_cached(
        "UPDATE jobs SET state = 'running', attempts = attempts + 1
         WHERE id IN (
             SELECT id FROM jobs
             WHERE state = 'queued' AND kind = ?1 AND run_at <= ?2
             ORDER BY run_at, id LIMIT ?3
         )
         RETURNING id, payload, attempts, run_at",
    )?;
    let mut due =
        tx.prepare_cached("SELECT min(run_at) FROM jobs WHERE state = 'queued' AND kind = ?1")?;
    let mut claimed = Vec::new();
    let mut next_due: Option<i64> = None;
    for &(kind, room) in free {
        let mut taken = take
            .query_map((kind, now, room as i64), |row| {
                Ok((
                    row.get::<_, i64>(3)?,
                    Claimed {
                        id: row.get(0)?,
                        kind: kind.to_owned(),
                        payload: row.get(1)?,
                        attempt: row.get(2)?,
                    },
                ))
            })?
            .collect::<Result<Vec<_>, db::Error>>()?;
        // `RETURNING` keeps no order.
        taken.sort_by_key(|(run_at, claimed)| (*run_at, claimed.id));
        if taken.len() < room
            && let Some(at) = due.query_row([kind], |row| row.get::<_, Option<i64>>(0))?
        {
            next_due = Some(next_due.map_or(at, |next| next.min(at)));
        }
        claimed.extend(taken.into_iter().map(|(_, claimed)| claimed));
    }
    Ok(Claim {
        claimed,
        next_due,
        checked,
    })
}

/// Writes down how an attempt ended.
fn record(tx: &Transaction, id: JobId, happened: &Happened, now: i64) -> Result<(), db::Error> {
    match happened {
        Happened::Succeeded => tx.execute("DELETE FROM jobs WHERE id = ?1", [id])?,
        Happened::Requeued => tx.execute(
            "UPDATE jobs SET state = 'queued', attempts = attempts - 1, run_at = ?2
             WHERE id = ?1",
            (id, now),
        )?,
        Happened::Retrying { at, error } => tx.execute(
            "UPDATE jobs SET state = 'queued', run_at = ?2, last_error = ?3 WHERE id = ?1",
            (id, at, error),
        )?,
        Happened::Failed { error } => tx.execute(
            "UPDATE jobs SET state = 'failed', failed_at = ?2, last_error = ?3 WHERE id = ?1",
            (id, now, error),
        )?,
        Happened::Started { .. } | Happened::Progress { .. } => {
            unreachable!("not how an attempt ends")
        }
    };
    Ok(())
}

/// Queues again, with the attempt refunded, every job still marked running once the
/// runner's jobs have all ended. Returns their IDs and kinds.
fn requeue_interrupted(tx: &Transaction, now: i64) -> Result<Vec<(JobId, String)>, db::Error> {
    let mut requeue = tx.prepare(
        "UPDATE jobs SET state = 'queued', attempts = attempts - 1, run_at = ?1
         WHERE state = 'running'
         RETURNING id, kind",
    )?;
    requeue
        .query_map([now], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}
