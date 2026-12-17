//! The upload store: the only code that knows an upload is a file in the library's
//! `uploads/` directory (docs/design/server.md).
//!
//! An upload's offset is its file's length, so that a crash cannot make a row and its
//! file disagree. At most one request writes an upload at a time: a newer one stops the
//! one running and takes over from what it had written ([`Uploads::claim`]).

pub mod rows;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use http_body_util::BodyExt;
use hyper::body::{Body, Bytes};
use tokio::sync::{oneshot, watch};

use crate::db::Database;

/// The directory inside the library that holds the uploads.
pub const DIRECTORY: &str = "uploads";

/// An upload's ID: 32 random lowercase hex characters. It is also the file's name, so
/// nothing but this form ever reaches a path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UploadId(String);

impl UploadId {
    /// A new ID from the operating system's random-number generator.
    pub fn generate() -> Result<UploadId, getrandom::Error> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)?;
        Ok(UploadId(
            bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
        ))
    }

    /// Reads an ID's written form; anything but 32 lowercase hex characters is none.
    pub fn parse(text: &str) -> Option<UploadId> {
        let valid = text.len() == 32
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        valid.then(|| UploadId(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UploadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What the store and the sweep can fail with.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Database(rusqlite::Error),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Database(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(error) => error.fmt(f),
            Error::Database(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

/// What an [`Uploads::append`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Appended {
    /// The upload's offset now.
    pub offset: u64,
    /// Whether the body had more bytes than the upload had room for. Those were not kept.
    pub overflowed: bool,
}

/// The uploads' files. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Uploads {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    directory: PathBuf,
    running: Mutex<HashMap<UploadId, Slot>>,
    waiters: watch::Sender<usize>,
    write_fault: Mutex<Option<WriteFault>>,
}

#[derive(Debug)]
struct WriteFault {
    remaining: u64,
    kind: io::ErrorKind,
}

/// The active claim on an upload and the claims queued behind it in arrival order.
#[derive(Debug)]
struct Slot {
    active: Active,
    waiters: VecDeque<Waiter>,
}

/// The request holding an upload's claim now.
#[derive(Debug)]
struct Active {
    stop: watch::Sender<bool>,
    /// Set when the upload is being deleted, which is why the request is stopped.
    deleted: Arc<AtomicBool>,
}

/// A request queued for an upload's claim.
#[derive(Debug)]
struct Waiter {
    ready: oneshot::Sender<Claim>,
    stop_tx: watch::Sender<bool>,
    stop_rx: watch::Receiver<bool>,
    deleted: Arc<AtomicBool>,
}

/// The right to write one upload: held by the request that is writing it. Dropping it
/// hands the claim to the next waiting request in arrival order, or clears the slot.
#[derive(Debug)]
pub struct Claim {
    uploads: Uploads,
    id: UploadId,
    stop: watch::Receiver<bool>,
    deleted: Arc<AtomicBool>,
    armed: bool,
}

impl Claim {
    /// Becomes true when a newer request has asked this one to stop.
    pub fn stop(&self) -> watch::Receiver<bool> {
        self.stop.clone()
    }

    /// Whether a request to delete the upload stopped this one.
    pub fn was_deleted(&self) -> bool {
        self.deleted.load(Ordering::SeqCst)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut running = self.uploads.running();
        let Some(slot) = running.get_mut(&self.id) else {
            return;
        };
        while let Some(waiter) = slot.waiters.pop_front() {
            self.uploads.inner.waiters.send_modify(|count| *count -= 1);
            let next = Claim {
                uploads: self.uploads.clone(),
                id: self.id.clone(),
                stop: waiter.stop_rx,
                deleted: waiter.deleted.clone(),
                armed: true,
            };
            match waiter.ready.send(next) {
                Ok(()) => {
                    slot.active = Active {
                        stop: waiter.stop_tx,
                        deleted: waiter.deleted,
                    };
                    return;
                }
                Err(mut unclaimed) => {
                    // The waiter was dropped before its turn; disarm so dropping it does
                    // not re-enter this lock.
                    unclaimed.armed = false;
                }
            }
        }
        running.remove(&self.id);
    }
}

impl Uploads {
    /// Opens the store in the library directory `library`, making `uploads/` (readable
    /// by this user only) if it is missing.
    pub fn open(library: &Path) -> io::Result<Uploads> {
        let directory = library.join(DIRECTORY);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)?;
        Ok(Uploads {
            inner: Arc::new(Inner {
                directory,
                running: Mutex::new(HashMap::new()),
                waiters: watch::Sender::new(0),
                write_fault: Mutex::new(None),
            }),
        })
    }

    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<UploadId, Slot>> {
        self.inner
            .running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// How many claims are queued behind an active claim right now. For tests.
    #[doc(hidden)]
    pub fn claim_waiters(&self) -> watch::Receiver<usize> {
        self.inner.waiters.subscribe()
    }

    /// Fails the next [`Uploads::append`] write once `after` bytes have been written,
    /// returning `kind`. For tests.
    #[doc(hidden)]
    pub fn fail_next_write_after(&self, after: u64, kind: io::ErrorKind) {
        *self
            .inner
            .write_fault
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(WriteFault {
            remaining: after,
            kind,
        });
    }

    /// Where an upload's bytes are, for the commit that adopts them into the blob store.
    pub fn path(&self, id: &UploadId) -> PathBuf {
        self.inner.directory.join(id.as_str())
    }

    /// The bytes the library's disk has room for.
    pub fn free_space(&self) -> io::Result<u64> {
        let stat = rustix::fs::statvfs(&self.inner.directory)?;
        Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
    }

    /// Makes the empty file of a new upload and syncs `uploads/`. Blocks briefly.
    pub fn create(&self, id: &UploadId) -> io::Result<()> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.path(id))?;
        sync_dir(&self.inner.directory)
    }

    /// How many bytes the upload holds: its offset.
    pub fn offset(&self, id: &UploadId) -> io::Result<u64> {
        fs::metadata(self.path(id)).map(|metadata| metadata.len())
    }

    /// Deletes an upload's file. One already gone is not an error. Blocks briefly.
    pub fn remove(&self, id: &UploadId) -> io::Result<()> {
        match fs::remove_file(self.path(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Takes the right to write `id`. A request that holds it is told to stop, and this
    /// waits until it has ended, so that what the next read of [`Uploads::offset`] says
    /// is final.
    pub async fn claim(&self, id: &UploadId) -> Claim {
        self.claim_for(id, false).await
    }

    /// Takes the right to write `id` in order to delete it: the same as [`Uploads::claim`],
    /// and the request it stops is told ([`Claim::was_deleted`]).
    pub async fn claim_to_delete(&self, id: &UploadId) -> Claim {
        self.claim_for(id, true).await
    }

    /// Whether a request is writing `id` now. An upload being written is not expired.
    pub fn is_claimed(&self, id: &UploadId) -> bool {
        self.running().contains_key(id)
    }

    async fn claim_for(&self, id: &UploadId, deleting: bool) -> Claim {
        let ready = {
            let mut running = self.running();
            match running.get_mut(id) {
                Some(slot) => {
                    if deleting {
                        slot.active.deleted.store(true, Ordering::SeqCst);
                    }
                    slot.active.stop.send_replace(true);
                    for earlier in &slot.waiters {
                        if deleting {
                            earlier.deleted.store(true, Ordering::SeqCst);
                        }
                        earlier.stop_tx.send_replace(true);
                    }
                    let (ready_tx, ready_rx) = oneshot::channel();
                    let (stop_tx, stop_rx) = watch::channel(false);
                    let deleted = Arc::new(AtomicBool::new(false));
                    slot.waiters.push_back(Waiter {
                        ready: ready_tx,
                        stop_tx,
                        stop_rx,
                        deleted,
                    });
                    self.inner.waiters.send_modify(|count| *count += 1);
                    ready_rx
                }
                None => {
                    let (stop_tx, stop_rx) = watch::channel(false);
                    let deleted = Arc::new(AtomicBool::new(false));
                    running.insert(
                        id.clone(),
                        Slot {
                            active: Active {
                                stop: stop_tx,
                                deleted: deleted.clone(),
                            },
                            waiters: VecDeque::new(),
                        },
                    );
                    return Claim {
                        uploads: self.clone(),
                        id: id.clone(),
                        stop: stop_rx,
                        deleted,
                        armed: true,
                    };
                }
            }
        };
        ready
            .await
            .expect("the holder of an upload's claim hands off to each waiting claim")
    }

    /// Writes `body`'s bytes into the upload from offset `from`, until the body ends, `stop`
    /// becomes true, or the upload's `length` is reached and the body goes on. Then the
    /// file is synced, so that the offset it reports is on disk.
    ///
    /// A body that ends early, as when the connection drops, keeps what arrived. Bytes
    /// past `length` are not kept ([`Appended::overflowed`]). The caller holds the
    /// upload's [`Claim`] and has checked that `from` is its offset.
    pub async fn append<B>(
        &self,
        id: &UploadId,
        from: u64,
        length: u64,
        mut body: B,
        mut stop: watch::Receiver<bool>,
    ) -> io::Result<Appended>
    where
        B: Body<Data = Bytes> + Unpin,
    {
        let path = self.path(id);
        let file = Arc::new(blocking(move || OpenOptions::new().write(true).open(path)).await?);
        let mut offset = from;
        let mut overflowed = false;
        let written: io::Result<()> = loop {
            let frame = tokio::select! {
                biased;
                () = stopped(&mut stop) => break Ok(()),
                frame = body.frame() => frame,
            };
            // The body's end, or the connection breaking: keep what has come.
            let Some(Ok(frame)) = frame else { break Ok(()) };
            let Ok(data) = frame.into_data() else {
                continue;
            };
            if data.is_empty() {
                continue;
            }
            let room = length - offset;
            let take = usize::try_from(room).map_or(data.len(), |room| room.min(data.len()));
            if take < data.len() {
                overflowed = true;
            }
            if take > 0 {
                let fault = self.take_write_fault(take);
                let (write_len, fail_kind) = match fault {
                    None => (take, None),
                    Some((allowed, kind)) => (allowed, Some(kind)),
                };
                if write_len > 0 {
                    let file = file.clone();
                    let at = offset;
                    let chunk = data.slice(..write_len);
                    if let Err(error) = blocking(move || file.write_all_at(&chunk, at)).await {
                        break Err(error);
                    }
                    offset += write_len as u64;
                }
                if let Some(kind) = fail_kind {
                    break Err(io::Error::from(kind));
                }
            }
            if overflowed {
                break Ok(());
            }
        };
        let synced = blocking(move || file.sync_data()).await;
        written?;
        synced?;
        Ok(Appended { offset, overflowed })
    }

    fn take_write_fault(&self, bytes: usize) -> Option<(usize, io::ErrorKind)> {
        let mut guard = self
            .inner
            .write_fault
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let fault = guard.as_mut()?;
        if fault.remaining >= bytes as u64 {
            fault.remaining -= bytes as u64;
            None
        } else {
            let allowed = fault.remaining as usize;
            let kind = fault.kind;
            *guard = None;
            Some((allowed, kind))
        }
    }

    /// Deletes the uploads whose time is `now` or past, rows and files, and any file in
    /// `uploads/` that no row names, as one left by an upload whose row was never written.
    /// Runs as one write, so that an upload being made is never mistaken for one without
    /// a row.
    pub async fn sweep(&self, database: &Database, now: i64) -> Result<(), Error> {
        let uploads = self.clone();
        database
            .write(move |tx| {
                for id in rows::expired(tx, now)? {
                    // One being written is live, whatever its row says.
                    if !uploads.is_claimed(&id) {
                        rows::delete_any(tx, &id)?;
                        uploads.remove(&id)?;
                    }
                }
                for entry in fs::read_dir(&uploads.inner.directory)? {
                    let entry = entry?;
                    let named = entry
                        .file_name()
                        .to_str()
                        .and_then(UploadId::parse)
                        .is_some_and(|id| rows::exists(tx, &id).unwrap_or(true));
                    if !named {
                        let path = entry.path();
                        if let Err(error) = fs::remove_file(&path) {
                            tracing::warn!("could not delete {}: {error}", path.display());
                        }
                    }
                }
                Ok::<_, Error>(())
            })
            .await
    }
}

/// Makes a directory entry change durable.
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Completes when `stop` is true.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        // Its sender is gone: nobody will ask this to stop.
        std::future::pending::<()>().await;
    }
}

/// Runs file work on tokio's blocking threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(io::Error::other(error)),
    }
}

#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use hyper::body::Frame;
    use tokio::sync::mpsc;

    use super::*;
    use crate::scratch::Scratch;

    /// A body whose chunks the test sends one at a time; it ends when the sender drops.
    struct Chunks(mpsc::Receiver<Bytes>);

    impl Body for Chunks {
        type Data = Bytes;
        type Error = io::Error;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
            self.0
                .poll_recv(cx)
                .map(|chunk| chunk.map(|chunk| Ok(Frame::data(chunk))))
        }
    }

    fn chunks() -> (mpsc::Sender<Bytes>, Chunks) {
        let (sender, receiver) = mpsc::channel(8);
        (sender, Chunks(receiver))
    }

    fn store() -> (Scratch, Uploads, UploadId) {
        let scratch = Scratch::new();
        let uploads = Uploads::open(scratch.path()).unwrap();
        let id = UploadId::generate().unwrap();
        uploads.create(&id).unwrap();
        (scratch, uploads, id)
    }

    #[test]
    fn an_id_is_32_lowercase_hex_characters() {
        let id = UploadId::generate().unwrap();
        assert_eq!(UploadId::parse(id.as_str()), Some(id));
        for bad in [
            "",
            "abc",
            &"A".repeat(32),
            &"g".repeat(32),
            &"a".repeat(33),
            "../etc/passwd",
        ] {
            assert_eq!(UploadId::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn opening_makes_the_directory_for_this_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new();
        Uploads::open(scratch.path()).unwrap();
        let mode = fs::metadata(scratch.path().join("uploads"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn free_space_is_what_the_disk_has() {
        let (_scratch, uploads, _) = store();
        assert!(uploads.free_space().unwrap() > 0);
    }

    #[tokio::test]
    async fn append_writes_the_chunks_from_the_offset_and_syncs() {
        let (_scratch, uploads, id) = store();
        let (sender, body) = chunks();
        let (_stop, stopped) = watch::channel(false);
        sender.send(Bytes::from_static(b"hello ")).await.unwrap();
        sender.send(Bytes::from_static(b"world")).await.unwrap();
        drop(sender);
        let done = uploads.append(&id, 0, 20, body, stopped).await.unwrap();
        assert_eq!(
            done,
            Appended {
                offset: 11,
                overflowed: false
            }
        );
        assert_eq!(fs::read(uploads.path(&id)).unwrap(), b"hello world");
        assert_eq!(uploads.offset(&id).unwrap(), 11);
        // A second request goes on from there.
        let (sender, body) = chunks();
        let (_stop, stopped) = watch::channel(false);
        sender.send(Bytes::from_static(b"!")).await.unwrap();
        drop(sender);
        let done = uploads.append(&id, 11, 20, body, stopped).await.unwrap();
        assert_eq!(done.offset, 12);
        assert_eq!(fs::read(uploads.path(&id)).unwrap(), b"hello world!");
    }

    #[tokio::test]
    async fn append_keeps_nothing_past_the_length() {
        let (_scratch, uploads, id) = store();
        let (sender, body) = chunks();
        let (_stop, stopped) = watch::channel(false);
        sender.send(Bytes::from_static(b"abcdefgh")).await.unwrap();
        drop(sender);
        let done = uploads.append(&id, 0, 5, body, stopped).await.unwrap();
        assert_eq!(
            done,
            Appended {
                offset: 5,
                overflowed: true
            }
        );
        assert_eq!(fs::read(uploads.path(&id)).unwrap(), b"abcde");
    }

    #[tokio::test]
    async fn append_to_exactly_the_length_is_not_an_overflow() {
        let (_scratch, uploads, id) = store();
        let (sender, body) = chunks();
        let (_stop, stopped) = watch::channel(false);
        sender.send(Bytes::from_static(b"abcde")).await.unwrap();
        drop(sender);
        let done = uploads.append(&id, 0, 5, body, stopped).await.unwrap();
        assert_eq!(
            done,
            Appended {
                offset: 5,
                overflowed: false
            }
        );
    }

    #[tokio::test]
    async fn append_stops_when_told_and_keeps_what_came() {
        let (_scratch, uploads, id) = store();
        let (sender, body) = chunks();
        let (stop, stopped) = watch::channel(false);
        sender.send(Bytes::from_static(b"abc")).await.unwrap();
        let running = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.append(&id, 0, 100, body, stopped).await }
        });
        while uploads.offset(&id).unwrap() < 3 {
            tokio::task::yield_now().await;
        }
        stop.send_replace(true);
        // The sender is still open: only the stop ends it.
        let done = running.await.unwrap().unwrap();
        assert_eq!(
            done,
            Appended {
                offset: 3,
                overflowed: false
            }
        );
        drop(sender);
    }

    #[tokio::test]
    async fn a_claim_stops_the_earlier_one_and_waits_for_it() {
        let (_scratch, uploads, id) = store();
        let first = uploads.claim(&id).await;
        let mut stop = first.stop();
        let second = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim(&id).await }
        });
        stop.wait_for(|stop| *stop).await.unwrap();
        // It has been told, but cannot have the upload before the first lets go.
        tokio::task::yield_now().await;
        assert!(!second.is_finished());
        drop(first);
        let second = second.await.unwrap();
        assert!(!*second.stop().borrow());
    }

    #[tokio::test]
    async fn three_concurrent_claims_run_in_fifo_order_and_older_never_stops_newer() {
        let (_scratch, uploads, id) = store();
        let first = uploads.claim(&id).await;
        let mut waiting = uploads.claim_waiters();

        let second = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim(&id).await }
        });
        waiting.wait_for(|&count| count == 1).await.unwrap();

        let third = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim(&id).await }
        });
        waiting.wait_for(|&count| count == 2).await.unwrap();

        assert!(*first.stop().borrow());
        assert!(!second.is_finished());
        assert!(!third.is_finished());

        drop(first);
        let second = second.await.unwrap();
        // Third arrived after second, so second is already told to stop, and third still waits.
        assert!(*second.stop().borrow());
        tokio::task::yield_now().await;
        assert!(!third.is_finished());

        drop(second);
        let third = third.await.unwrap();
        // Second can never stop third.
        assert!(!*third.stop().borrow());
        assert!(!third.was_deleted());
        drop(third);
        assert!(!uploads.is_claimed(&id));
    }

    #[tokio::test]
    async fn dropping_a_waiting_claim_hands_cleanly_to_the_next_without_leaking() {
        let (_scratch, uploads, id) = store();
        let first = uploads.claim(&id).await;
        let mut waiting = uploads.claim_waiters();

        let second = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim(&id).await }
        });
        waiting.wait_for(|&count| count == 1).await.unwrap();

        let third = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim(&id).await }
        });
        waiting.wait_for(|&count| count == 2).await.unwrap();

        second.abort();
        let _ = second.await;

        drop(first);
        let third = third.await.unwrap();
        assert!(!*third.stop().borrow());
        drop(third);
        assert!(!uploads.is_claimed(&id));

        // Dropping the only waiter also leaves the map clean when the active claim drops.
        let active = uploads.claim(&id).await;
        let lone_waiter = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim(&id).await }
        });
        waiting.wait_for(|&count| count == 1).await.unwrap();
        lone_waiter.abort();
        let _ = lone_waiter.await;
        drop(active);
        assert!(!uploads.is_claimed(&id));
    }

    #[tokio::test]
    async fn dropping_a_waiter_after_handoff_before_polling_hands_cleanly_to_the_next() {
        use std::future::Future;
        use std::task::Waker;

        let (_scratch, uploads, id) = store();
        let first = uploads.claim(&id).await;
        let mut waiting = uploads.claim_waiters();

        // Poll `second` once so it queues behind `first`, without spawning it.
        let mut second = Box::pin(uploads.claim(&id));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(second.as_mut().poll(&mut cx).is_pending());
        assert_eq!(*waiting.borrow(), 1);

        let third = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim(&id).await }
        });
        waiting.wait_for(|&count| count == 2).await.unwrap();

        // Dropping `first` delivers an armed `Claim` into `second`'s oneshot channel.
        drop(first);
        tokio::task::yield_now().await;
        assert!(!third.is_finished());

        // Dropping `second` without polling it drops the buffered armed `Claim`, which
        // hands off cleanly to `third`.
        drop(second);
        let third = third.await.unwrap();
        assert!(!*third.stop().borrow());
        drop(third);
        assert!(!uploads.is_claimed(&id));
    }

    #[tokio::test]
    async fn claim_to_delete_marks_active_and_waiting_claims_as_deleted() {
        let (_scratch, uploads, id) = store();
        let first = uploads.claim(&id).await;
        let mut waiting = uploads.claim_waiters();

        let second = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim(&id).await }
        });
        waiting.wait_for(|&count| count == 1).await.unwrap();

        let delete = tokio::spawn({
            let (uploads, id) = (uploads.clone(), id.clone());
            async move { uploads.claim_to_delete(&id).await }
        });
        waiting.wait_for(|&count| count == 2).await.unwrap();

        assert!(first.was_deleted());
        assert!(*first.stop().borrow());
        drop(first);

        let second = second.await.unwrap();
        assert!(second.was_deleted());
        assert!(*second.stop().borrow());
        drop(second);

        let delete = delete.await.unwrap();
        assert!(!delete.was_deleted());
        assert!(!*delete.stop().borrow());
        drop(delete);
        assert!(!uploads.is_claimed(&id));
    }

    #[tokio::test]
    async fn storage_full_keeps_and_syncs_the_partial_bytes_for_resume() {
        let (_scratch, uploads, id) = store();
        uploads.fail_next_write_after(5, io::ErrorKind::StorageFull);

        let (sender, body) = chunks();
        let (_stop, stopped) = watch::channel(false);
        sender
            .send(Bytes::from_static(b"hello world"))
            .await
            .unwrap();
        drop(sender);
        let error = uploads.append(&id, 0, 11, body, stopped).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        assert_eq!(uploads.offset(&id).unwrap(), 5);
        assert_eq!(fs::read(uploads.path(&id)).unwrap(), b"hello");

        let (sender, body) = chunks();
        let (_stop, stopped) = watch::channel(false);
        sender.send(Bytes::from_static(b" world")).await.unwrap();
        drop(sender);
        let done = uploads.append(&id, 5, 11, body, stopped).await.unwrap();
        assert_eq!(
            done,
            Appended {
                offset: 11,
                overflowed: false
            }
        );
        assert_eq!(fs::read(uploads.path(&id)).unwrap(), b"hello world");
    }

    #[tokio::test]
    async fn a_sweep_deletes_the_expired_and_the_files_no_row_names() {
        use crate::db::Database;
        let scratch = Scratch::new();
        let database = Database::open(&scratch.path().join("hoard.db")).unwrap();
        let uploads = Uploads::open(scratch.path()).unwrap();
        let (old, fresh) = (UploadId::generate().unwrap(), UploadId::generate().unwrap());
        let orphan = UploadId::generate().unwrap();
        for id in [&old, &fresh, &orphan] {
            uploads.create(id).unwrap();
        }
        let user = database
            .read(|connection| {
                connection.query_row("SELECT id FROM users LIMIT 1", [], |row| {
                    row.get::<_, i64>(0)
                })
            })
            .await
            .unwrap();
        database
            .write({
                let (old, fresh) = (old.clone(), fresh.clone());
                move |tx| {
                    rows::insert(tx, &old, user, 0, "", 1_000)?;
                    rows::insert(tx, &fresh, user, 0, "", 1_000_000_000)?;
                    Ok::<_, rusqlite::Error>(())
                }
            })
            .await
            .unwrap();
        fs::write(scratch.path().join("uploads").join("stray"), b"x").unwrap();
        uploads
            .sweep(&database, 1_000 + rows::LIFETIME_MS)
            .await
            .unwrap();
        assert!(!uploads.path(&old).exists());
        assert!(!uploads.path(&orphan).exists());
        assert!(!scratch.path().join("uploads").join("stray").exists());
        assert!(uploads.path(&fresh).exists());
        let left = database
            .read(|connection| {
                connection.query_row("SELECT count(*) FROM uploads", [], |row| {
                    row.get::<_, i64>(0)
                })
            })
            .await
            .unwrap();
        assert_eq!(left, 1);
        database.close().await;
    }

    #[tokio::test]
    async fn deleting_or_sweeping_an_adopted_upload_cleans_up_an_unreferenced_blob_row() {
        use crate::blobs::BlobId;
        use crate::db::Database;

        let scratch = Scratch::new();
        let database = Database::open(&scratch.path().join("hoard.db")).unwrap();
        let uploads = Uploads::open(scratch.path()).unwrap();

        let deleted_upload = UploadId::generate().unwrap();
        let swept_upload = UploadId::generate().unwrap();
        let shared_a = UploadId::generate().unwrap();
        let shared_b = UploadId::generate().unwrap();
        let blob_deleted = BlobId::of(b"only via deleted upload");
        let blob_swept = BlobId::of(b"only via swept upload");
        let blob_shared = BlobId::of(b"shared by two uploads");

        database
            .write({
                let (deleted_upload, swept_upload, shared_a, shared_b) = (
                    deleted_upload.clone(),
                    swept_upload.clone(),
                    shared_a.clone(),
                    shared_b.clone(),
                );
                move |tx| {
                    let user: i64 =
                        tx.query_row("SELECT id FROM users LIMIT 1", [], |row| row.get(0))?;
                    for blob in [blob_deleted, blob_swept, blob_shared] {
                        tx.execute(
                            "INSERT INTO blobs (id, size) VALUES (?1, 10)",
                            [blob.to_string()],
                        )?;
                    }
                    rows::insert(tx, &deleted_upload, user, 10, "", 1_000_000_000)?;
                    rows::set_blob(tx, &deleted_upload, &blob_deleted)?;
                    rows::insert(tx, &swept_upload, user, 10, "", 1_000)?;
                    rows::set_blob(tx, &swept_upload, &blob_swept)?;
                    rows::insert(tx, &shared_a, user, 10, "", 1_000)?;
                    rows::set_blob(tx, &shared_a, &blob_shared)?;
                    rows::insert(tx, &shared_b, user, 10, "", 1_000_000_000)?;
                    rows::set_blob(tx, &shared_b, &blob_shared)?;
                    // Explicit delete removes the unreferenced blob row.
                    assert!(rows::delete(tx, user, &deleted_upload)?);
                    Ok::<_, rusqlite::Error>(())
                }
            })
            .await
            .unwrap();

        // Sweep deletes `swept_upload` (and its unreferenced blob row) and `shared_a`
        // (leaving `blob_shared` because `shared_b` still references it).
        uploads
            .sweep(&database, 1_000 + rows::LIFETIME_MS)
            .await
            .unwrap();

        let blobs: Vec<String> = database
            .read(|connection| {
                let mut statement = connection.prepare("SELECT id FROM blobs ORDER BY id")?;
                statement
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap();
        assert_eq!(blobs, vec![blob_shared.to_string()]);
        database.close().await;
    }
}
