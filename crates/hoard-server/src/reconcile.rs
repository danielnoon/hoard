//! Reconciling the blob store with the database: the `reconcile` job
//! (docs/design/server.md, "Jobs").
//!
//! It moves the stored files that no `blobs` row names (a commit that failed after storing
//! its bytes, a purge cut off between its write and its removals, a database restored from
//! an older backup) to `blobs/held/`, deletes the thumbnails of blobs neither named nor
//! held, puts a held file
//! back once a row names it again, and logs each row whose file is neither stored nor held.
//! It works one of the store's 256 folders at a time under the store's
//! [`Removal`](crate::blobs::Removal), so a commit storing bytes for a row it has not yet
//! written is never taken for leftovers. The thumbnails of a held blob stay with it. Last,
//! it deletes the files held for longer than [`HELD_FOR`], with their thumbnails, except
//! one a row names whose put-back failed in this run (decision 0074), and the refused
//! items' rows kept as long. A file it cannot move or delete is logged and counted, and
//! the run goes on; it fails, to be retried, once it has worked everything. It does not
//! hash files.
//!
//! `Server::open` enqueues it, and `Server::run` every [`crate::RECONCILE_EVERY`], with
//! [`jobs::enqueue_unless_pending`](crate::jobs::enqueue_unless_pending).

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;
use std::time::SystemTime;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::blobs::{BlobId, HELD_FOR};
use crate::db;
use crate::jobs::{Context, Failure, Job};

/// The store's folders, one per first byte of a blob's hash.
const FOLDERS: u64 = 256;
/// Progress is reported after every this many folders.
const PROGRESS_EVERY: u64 = 16;

/// The job: reconcile every folder of the blob store with the `blobs` table.
#[derive(Debug, Serialize, Deserialize)]
pub struct Reconcile;

/// The `blobs` rows and adopted `uploads.blob_id` values from `?1` up to, not including, `?2`.
const RANGE: &str = "SELECT id FROM blobs WHERE id >= ?1 AND id < ?2 \
     UNION \
     SELECT blob_id FROM uploads WHERE blob_id IS NOT NULL AND blob_id >= ?1 AND blob_id < ?2";

/// The blobs with a row whose ID is in folder `folder`.
pub fn rows_in(connection: &Connection, folder: u8) -> Result<BTreeSet<BlobId>, db::Error> {
    // Every ID is `b3:` and lowercase hex digits, all before `g`.
    let first = format!("b3:{folder:02x}");
    let past = format!("{first}g");
    connection
        .prepare(RANGE)?
        .query_map([first, past], |row| {
            let id: String = row.get(0)?;
            id.parse::<BlobId>().map_err(|error| {
                db::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
            })
        })?
        .collect()
}

impl Job for Reconcile {
    const KIND: &'static str = "reconcile";

    async fn run(self, context: Context) -> Result<(), Failure> {
        // Only this job, one run at a time, moves files into or out of `held/`, and only
        // its expiry below deletes them, so this stays true through the folders.
        let held: Arc<BTreeSet<BlobId>> = Arc::new(
            context
                .blobs()
                .held()
                .await
                .map_err(listing_held)?
                .into_iter()
                .map(|(blob, _)| blob)
                .collect(),
        );
        let mut failed = 0;
        let mut not_put_back = BTreeSet::new();
        for folder in 0..=255u8 {
            if folder > 0 && context.is_stopping() {
                return Err(Failure::stopped());
            }
            let held = held.clone();
            let tidied = in_a_task(&context, move |context| async move {
                reconcile(&context, folder, &held).await
            })
            .await?;
            failed += tidied.failed;
            not_put_back.extend(tidied.not_put_back);
            let done = u64::from(folder) + 1;
            if done % PROGRESS_EVERY == 0 {
                context.progress(done, FOLDERS);
            }
        }
        if context.is_stopping() {
            return Err(Failure::stopped());
        }
        failed += in_a_task(&context, move |context| async move {
            expire(&context, &not_put_back).await
        })
        .await?;
        if failed > 0 {
            return Err(Failure::retry(format!(
                "could not tidy {failed} files of the blob store; the log names them"
            )));
        }
        Ok(())
    }
}

fn listing_held(error: crate::blobs::Error) -> Failure {
    Failure::retry(format!("could not list the held files: {error}"))
}

/// Runs one step in a task of its own, so that a job dropped at the stop deadline holds
/// the gate until the step it began has finished: a file being moved or removed is never
/// adopted again meanwhile.
async fn in_a_task<T, F>(context: &Context, step: impl FnOnce(Context) -> F) -> Result<T, Failure>
where
    T: Send + 'static,
    F: Future<Output = Result<T, Failure>> + Send + 'static,
{
    match tokio::spawn(step(context.clone())).await {
        Ok(done) => done,
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        Err(_) => Err(Failure::stopped()),
    }
}

/// What one folder's pass could not do.
struct Tidied {
    /// How many files it could not move or delete, each of them logged.
    failed: usize,
    /// The held blobs a row names that it could not put back, which must not expire.
    not_put_back: Vec<BlobId>,
}

/// Reconciles one folder, under the store's removal. `held` is what was held when the run
/// began.
async fn reconcile(
    context: &Context,
    folder: u8,
    held: &BTreeSet<BlobId>,
) -> Result<Tidied, Failure> {
    let removal = context.blobs().removal().await;
    let stored: BTreeSet<BlobId> = context
        .blobs()
        .list(folder)
        .await
        .map_err(|error| Failure::retry(format!("could not list the blob store: {error}")))?
        .into_iter()
        .collect();
    let thumbnails = context.thumbnails().clone();
    let thumbnailed = tokio::task::spawn_blocking(move || thumbnails.list(folder))
        .await
        .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()))
        .map_err(|error| Failure::retry(format!("could not list the thumbnails: {error}")))?;
    let rows = context
        .database()
        .read(move |connection| rows_in(connection, folder))
        .await?;

    let mut tidied = Tidied {
        failed: 0,
        not_put_back: Vec::new(),
    };
    for blob in stored.difference(&rows) {
        match context.blobs().hold(blob, &removal).await {
            Ok(true) => {
                tracing::info!("moved the stored file of {blob}, which no row names, to held/")
            }
            Ok(false) => {}
            Err(error) => {
                tracing::error!("could not move the stored file of {blob} to held/: {error}");
                tidied.failed += 1;
            }
        }
    }
    // A thumbnail goes with its file: one whose blob is stored (held just now, or not
    // held because that failed) or was held already stays, and goes when the held file
    // expires (decision 0074).
    let orphans: Vec<BlobId> = thumbnailed
        .into_iter()
        .filter(|blob| !rows.contains(blob) && !stored.contains(blob) && !held.contains(blob))
        .collect();
    tidied.failed += remove_thumbnails(context, orphans).await;
    for blob in rows.difference(&stored) {
        match context.blobs().put_back(blob, &removal).await {
            Ok(true) => tracing::info!("put the held file of {blob} back, since a row names it"),
            Ok(false) => tracing::error!("the blob {blob} has a row but its file is missing"),
            Err(error) => {
                tracing::error!("could not put the held file of {blob} back: {error}");
                tidied.failed += 1;
                tidied.not_put_back.push(*blob);
            }
        }
    }
    drop(removal);
    Ok(tidied)
}

/// Removes the thumbnails of `blobs`; gives how many blobs' it could not, each logged.
async fn remove_thumbnails(context: &Context, blobs: Vec<BlobId>) -> usize {
    if blobs.is_empty() {
        return 0;
    }
    let thumbnails = context.thumbnails().clone();
    tokio::task::spawn_blocking(move || {
        blobs
            .iter()
            .filter(|blob| match thumbnails.remove(blob) {
                Ok(()) => false,
                Err(error) => {
                    tracing::error!("could not remove a thumbnail of {blob}: {error}");
                    true
                }
            })
            .count()
    })
    .await
    .unwrap_or_else(|error| std::panic::resume_unwind(error.into_panic()))
}

/// Deletes the held files whose modified time is more than [`HELD_FOR`] ago, with their
/// thumbnails, under the store's removal, except those in `not_put_back`: a row names them
/// and only putting them back failed; then the `refused_items` rows older than that, in
/// one write. Gives how many files it could not delete, the write counting as one if it
/// fails, each of them logged. A held file that a row names was put back by its folder's pass, or is in
/// `not_put_back`, so rows are not read again here.
async fn expire(context: &Context, not_put_back: &BTreeSet<BlobId>) -> Result<usize, Failure> {
    let removal = context.blobs().removal().await;
    let held = context.blobs().held().await.map_err(listing_held)?;
    let Some(before) = SystemTime::now().checked_sub(HELD_FOR) else {
        return Ok(0);
    };
    let mut failed = 0;
    let mut expired = Vec::new();
    for (blob, held_at) in held {
        if held_at >= before || not_put_back.contains(&blob) {
            continue;
        }
        match context.blobs().expire_held(&blob, &removal).await {
            Ok(true) => {
                tracing::info!("deleted the held file of {blob}, held for 30 days");
                expired.push(blob);
            }
            Ok(false) => {}
            Err(error) => {
                tracing::error!("could not delete the held file of {blob}: {error}");
                failed += 1;
            }
        }
    }
    failed += remove_thumbnails(context, expired).await;
    drop(removal);
    // The refusals are kept as long as a held file is.
    let before = crate::accounts::now()
        .saturating_sub(i64::try_from(HELD_FOR.as_millis()).unwrap_or(i64::MAX));
    let pruned = context
        .database()
        .write(move |tx| crate::items::refuse::prune(tx, before))
        .await;
    if let Err(error) = pruned {
        tracing::error!("could not delete the refusals kept for 30 days: {error}");
        failed += 1;
    }
    Ok(failed)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::io::AsyncWriteExt;

    use super::*;
    use crate::blobs::{BlobStore, Stored};
    use crate::db::Database;
    use crate::events::Events;
    use crate::jobs::Happened;
    use crate::scratch::Scratch;
    use crate::thumbnails::{Size, Thumbnails};

    struct Library {
        _scratch: Scratch,
        database: Database,
        blobs: BlobStore,
        thumbnails: Thumbnails,
    }

    impl Library {
        fn new() -> Library {
            let scratch = Scratch::new();
            Library {
                database: Database::open(&scratch.path().join(db::FILE)).unwrap(),
                blobs: BlobStore::open(scratch.path()).unwrap(),
                thumbnails: Thumbnails::open(scratch.path()).unwrap(),
                _scratch: scratch,
            }
        }

        fn context(
            &self,
        ) -> (
            Context,
            tokio::sync::broadcast::Receiver<crate::jobs::Event>,
            tokio::sync::watch::Sender<Option<std::time::Instant>>,
        ) {
            Context::for_test(
                self.database.clone(),
                self.blobs.clone(),
                self.thumbnails.clone(),
                Events::new(),
            )
        }

        /// Stores `bytes` with a thumbnail, and gives it a row if `row`.
        async fn store(&self, bytes: &str, row: bool) -> Stored {
            let mut writer = self.blobs.writer().await.unwrap();
            writer.write_all(bytes.as_bytes()).await.unwrap();
            let stored = writer.finish().await.unwrap();
            self.thumbnails
                .write(&stored.id, Size::Small, b"thumb")
                .unwrap();
            if row {
                self.row(stored.id).await;
            }
            stored
        }

        async fn row(&self, blob: BlobId) {
            self.database
                .write(move |tx| {
                    tx.execute(
                        "INSERT INTO blobs (id, size) VALUES (?1, 1)",
                        [blob.to_string()],
                    )
                })
                .await
                .unwrap();
        }

        /// The held blobs, in order.
        async fn held(&self) -> Vec<BlobId> {
            let mut held: Vec<BlobId> = self
                .blobs
                .held()
                .await
                .unwrap()
                .into_iter()
                .map(|(blob, _)| blob)
                .collect();
            held.sort();
            held
        }

        fn has_files(&self, blob: &BlobId) -> [bool; 2] {
            [
                self.blobs.local_path(blob).is_some(),
                self.thumbnails.path(blob, Size::Small).is_some(),
            ]
        }
    }

    fn progress(
        events: &mut tokio::sync::broadcast::Receiver<crate::jobs::Event>,
    ) -> Vec<(u64, u64)> {
        let mut seen = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let Happened::Progress { done, total } = event.happened {
                seen.push((done, total));
            }
        }
        seen
    }

    /// A writer for the log that a test reads back.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    // A current-thread runtime, so that the log subscriber set here sees the job's lines.
    #[tokio::test]
    async fn what_no_row_names_is_held_and_a_row_without_a_file_is_logged() {
        let library = Library::new();
        let named = library.store("named", true).await;
        let leftover = library.store("leftover", false).await;
        let missing = BlobId::of(b"row without a file");
        library.row(missing).await;
        // A thumbnail whose blob has no row, with no file either.
        let orphan = BlobId::of(b"thumbnail only");
        library
            .thumbnails
            .write(&orphan, Size::Large, b"thumb")
            .unwrap();

        let log = Log::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer({
                let log = log.clone();
                move || log.clone()
            })
            .with_ansi(false)
            .finish();
        let _logging = tracing::subscriber::set_default(subscriber);
        let (context, mut events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();

        assert_eq!(library.has_files(&named.id), [true, true]);
        // The stored file is held, not deleted, and its thumbnail is kept with it.
        assert_eq!(library.has_files(&leftover.id), [false, true]);
        assert!(library.blobs.read(&leftover.id).await.unwrap().is_none());
        assert_eq!(library.held().await, vec![leftover.id]);
        assert!(library.blobs.held_path(&leftover.id).is_file());
        assert_eq!(library.thumbnails.path(&orphan, Size::Large), None);
        let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        let errors: Vec<&str> = log.lines().filter(|line| line.contains("ERROR")).collect();
        assert_eq!(errors.len(), 1, "{log}");
        assert!(errors[0].contains(&missing.to_string()), "{log}");
        assert_eq!(progress(&mut events), every_16th_folder());
    }

    /// The progress a whole run reports: after every 16th folder.
    fn every_16th_folder() -> Vec<(u64, u64)> {
        (1..=16).map(|n| (n * 16, 256)).collect()
    }

    #[tokio::test]
    async fn a_held_file_that_a_row_names_again_is_put_back() {
        let library = Library::new();
        let stored = library.store("named again", false).await;
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        assert_eq!(library.held().await, vec![stored.id]);
        // As when the newer database is put back.
        library.row(stored.id).await;
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        assert!(library.held().await.is_empty());
        assert!(library.blobs.read(&stored.id).await.unwrap().is_some());
        // Whole again: its thumbnail was kept while it was held.
        assert_eq!(library.has_files(&stored.id), [true, true]);
    }

    /// Sets the modified time of `blob`'s held file to `days` days ago.
    fn backdate_held(library: &Library, blob: &BlobId, days: u32) {
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        crate::platform::open_to_sync(&library.blobs.held_path(blob))
            .unwrap()
            .set_modified(std::time::SystemTime::now() - day * days)
            .unwrap();
    }

    #[tokio::test]
    async fn a_blob_stored_long_ago_is_held_for_30_days_from_the_move() {
        let library = Library::new();
        let stored = library.store("stored long ago", false).await;
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        crate::platform::open_to_sync(&library.blobs.local_path(&stored.id).unwrap())
            .unwrap()
            .set_modified(std::time::SystemTime::now() - day * 31)
            .unwrap();
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        // The run that held it did not expire it.
        assert_eq!(library.held().await, vec![stored.id]);
    }

    #[tokio::test]
    async fn a_held_file_whose_put_back_fails_is_not_expired() {
        let library = Library::new();
        let stored = library.store("put back late", false).await;
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        backdate_held(&library, &stored.id, 31);
        library.row(stored.id).await;
        library.blobs.fail_next_put_back();
        let (context, _events, _stop) = library.context();
        let failure = Reconcile.run(context).await.unwrap_err();
        assert!(!failure.is_permanent(), "{failure}");
        assert!(
            failure.to_string().contains("could not tidy 1 files"),
            "{failure}"
        );
        assert_eq!(library.held().await, vec![stored.id]);
        // The next run puts it back.
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        assert!(library.held().await.is_empty());
        assert_eq!(library.has_files(&stored.id), [true, true]);
    }

    #[tokio::test]
    async fn a_held_file_is_deleted_once_it_has_been_held_for_30_days() {
        let library = Library::new();
        let old = library.store("held 31 days ago", false).await;
        let recent = library.store("held 29 days ago", false).await;
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        backdate_held(&library, &old.id, 31);
        backdate_held(&library, &recent.id, 29);
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        assert_eq!(library.held().await, vec![recent.id]);
        assert!(!library.blobs.held_path(&old.id).exists());
        // The thumbnails go with the file that expires, and stay with the one still held.
        assert_eq!(library.has_files(&old.id), [false, false]);
        assert_eq!(library.has_files(&recent.id), [false, true]);
    }

    #[tokio::test]
    async fn refusals_kept_for_more_than_30_days_are_deleted_and_newer_ones_kept() {
        let library = Library::new();
        let day = 24 * 60 * 60 * 1000;
        let now = crate::accounts::now();
        library
            .database
            .write(move |tx| {
                for (seed, at) in [(1u8, now - 31 * day), (2, now - 29 * day)] {
                    tx.execute(
                        "INSERT INTO refused_items \
                         (item_id, reason, sensitive, trashed, refused_at) \
                         VALUES (?1, 'not_media', 0, 0, ?2)",
                        rusqlite::params![[seed; 16].as_slice(), at],
                    )?;
                }
                Ok::<_, db::Error>(())
            })
            .await
            .unwrap();
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        let left: Vec<Vec<u8>> = library
            .database
            .read(|connection| {
                connection
                    .prepare("SELECT item_id FROM refused_items")?
                    .query_map([], |row| row.get(0))?
                    .collect::<Result<Vec<_>, _>>()
            })
            .await
            .unwrap();
        assert_eq!(left, vec![vec![2u8; 16]]);
    }

    #[tokio::test]
    async fn a_file_it_cannot_hold_is_counted_and_the_run_goes_on() {
        let library = Library::new();
        // Two leftovers in different folders.
        let first = library.store("leftover one", false).await;
        let second = (0u32..)
            .map(|n| format!("leftover {n}"))
            .find(|bytes| BlobId::of(bytes.as_bytes()).hex()[..2] != first.id.hex()[..2])
            .unwrap();
        let second = library.store(&second, false).await;
        library.blobs.fail_next_hold();
        let (context, mut events, _stop) = library.context();
        let failure = Reconcile.run(context).await.unwrap_err();
        assert!(!failure.is_permanent(), "{failure}");
        assert_ne!(failure.to_string(), Failure::stopped().to_string());
        assert!(
            failure.to_string().contains("could not tidy 1 files"),
            "{failure}"
        );
        // Every folder was worked: the other leftover is held.
        assert_eq!(progress(&mut events), every_16th_folder());
        let held = library.held().await;
        assert_eq!(held.len(), 1, "{held:?}");
        let kept = if held[0] == first.id {
            second.id
        } else {
            first.id
        };
        assert!(library.blobs.local_path(&kept).is_some());
        // The next run holds it.
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        assert_eq!(library.held().await.len(), 2);
    }

    #[cfg(windows)] // Unix removes and renames a file whoever has it open.
    #[tokio::test]
    async fn a_blob_a_program_was_reading_when_it_was_purged_is_held_later() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let library = Library::new();
        let stored = library.store("read by ffmpeg", true).await;
        // As ffmpeg opens its input: letting others read and write it, and not delete it.
        let reading = std::fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(library.blobs.local_path(&stored.id).unwrap())
            .unwrap();
        let (done, failed) = crate::purge::delete_for_good(
            &library.database,
            &library.blobs,
            &library.thumbnails,
            &Events::new(),
            None,
            move |tx| {
                tx.execute("DELETE FROM blobs", [])?;
                Ok::<_, db::Error>(crate::purge::Batch {
                    removed: vec![stored.id],
                    ..Default::default()
                })
            },
        )
        .await
        .unwrap();
        assert_eq!(done.removed, vec![stored.id]);
        assert!(failed.is_some(), "the file was removed under its reader");
        assert_eq!(library.has_files(&stored.id), [true, false]);

        // Still read, it cannot be held, and the job is to be tried again.
        let (context, _events, _stop) = library.context();
        let failure = Reconcile.run(context).await.unwrap_err();
        assert!(!failure.is_permanent(), "{failure}");
        drop(reading);
        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        assert_eq!(library.held().await, vec![stored.id]);
    }

    #[tokio::test]
    async fn a_folder_waits_for_a_commit_that_holds_the_gate() {
        let library = Library::new();
        let pin = library.blobs.pin().await;
        // Stored, its row not yet written: what a commit holds the gate for.
        let mut writer = library.blobs.writer().await.unwrap();
        writer.write_all(b"being committed").await.unwrap();
        let stored = writer.finish().await.unwrap();
        let (context, _events, _stop) = library.context();
        let job = tokio::spawn(Reconcile.run(context));
        // It is counted waiting once it has asked for the gate, which a pin holds.
        library
            .blobs
            .waiting()
            .wait_for(|waiting| waiting.removals == 1)
            .await
            .unwrap();
        assert!(!job.is_finished());
        library.row(stored.id).await;
        drop(pin);
        job.await.unwrap().unwrap();
        assert!(library.blobs.local_path(&stored.id).is_some());
    }

    #[tokio::test]
    async fn a_job_dropped_mid_folder_finishes_that_folder_before_the_gate_opens() {
        let library = Library::new();
        // Bytes whose blob is in the first folder, stored with no row.
        let bytes = (0u32..)
            .map(|n| format!("leftover {n}"))
            .find(|bytes| BlobId::of(bytes.as_bytes()).hex().starts_with("00"))
            .unwrap();
        let leftover = library.store(&bytes, false).await;
        let (context, _events, _stop) = library.context();
        // The first folder waits at the gate; the job is dropped meanwhile, as at the stop
        // deadline.
        let pin = library.blobs.pin().await;
        let job = tokio::spawn(Reconcile.run(context));
        // It is counted waiting once it has asked for the gate, which a pin holds.
        library
            .blobs
            .waiting()
            .wait_for(|waiting| waiting.removals == 1)
            .await
            .unwrap();
        job.abort();
        assert!(job.await.unwrap_err().is_cancelled());
        drop(pin);
        // The folder it began is finished, its removals included, before a pin is given.
        let _pin = library.blobs.pin().await;
        assert_eq!(library.has_files(&leftover.id), [false, true]);
        assert!(library.blobs.held_path(&leftover.id).is_file());
    }

    #[tokio::test]
    async fn stopping_gives_up_between_folders() {
        let library = Library::new();
        let (context, mut events, stop) = library.context();
        // The first folder waits at the gate until the server is stopping.
        let pin = library.blobs.pin().await;
        let job = tokio::spawn(Reconcile.run(context));
        // It is counted waiting once it has asked for the gate, which a pin holds.
        library
            .blobs
            .waiting()
            .wait_for(|waiting| waiting.removals == 1)
            .await
            .unwrap();
        stop.send_replace(Some(std::time::Instant::now()));
        drop(pin);
        let failure = job.await.unwrap().unwrap_err();
        assert_eq!(failure.to_string(), Failure::stopped().to_string());
        // Given up after the first folder, before the 16th reports its progress.
        assert_eq!(progress(&mut events), vec![]);
    }

    #[test]
    fn a_folders_rows_are_read_by_a_range_of_the_key() {
        let mut connection = crate::accounts::new_database();
        let tx = connection.transaction().unwrap();
        let mut by_folder: std::collections::BTreeMap<u8, BTreeSet<BlobId>> = Default::default();
        for n in 0..600u32 {
            let blob = BlobId::of(&n.to_le_bytes());
            tx.execute(
                "INSERT INTO blobs (id, size) VALUES (?1, 1)",
                [blob.to_string()],
            )
            .unwrap();
            let folder = u8::from_str_radix(&blob.to_string()[3..5], 16).unwrap();
            by_folder.entry(folder).or_default().insert(blob);
        }
        tx.commit().unwrap();
        for folder in 0..=255u8 {
            assert_eq!(
                rows_in(&connection, folder).unwrap(),
                by_folder.get(&folder).cloned().unwrap_or_default(),
                "{folder:02x}"
            );
        }
        let plan: Vec<String> = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {RANGE}"))
            .unwrap()
            .query_map(["b3:00", "b3:00g"], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let plan = plan.join("; ");
        assert!(plan.contains("SEARCH blobs"), "{plan}");
        assert!(plan.contains("SEARCH uploads"), "{plan}");
        assert!(plan.contains("uploads_by_blob"), "{plan}");
    }

    #[tokio::test]
    async fn an_adopted_uploads_blob_is_not_removed_by_reconcile() {
        let library = Library::new();
        let adopted = library.store("adopted upload bytes", false).await;
        let id = crate::uploads::UploadId::generate().unwrap();
        library
            .database
            .write({
                let id = id.clone();
                let blob_id = adopted.id;
                move |tx| {
                    let user: i64 =
                        tx.query_row("SELECT id FROM users LIMIT 1", [], |row| row.get(0))?;
                    crate::uploads::rows::insert(tx, &id, user, adopted.size as i64, "", 1_000)?;
                    crate::uploads::rows::set_blob(tx, &id, &blob_id)?;
                    Ok::<_, rusqlite::Error>(())
                }
            })
            .await
            .unwrap();

        let (context, _events, _stop) = library.context();
        Reconcile.run(context).await.unwrap();
        assert_eq!(library.has_files(&adopted.id), [true, true]);
    }
}
