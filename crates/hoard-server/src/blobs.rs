//! The blob store: originals, byte-exact, one file per hash under the library directory
//! (docs/design/server.md, "Blob store").
//!
//! This module is the seam: it is the only code that knows a blob is a file on local
//! disk. Callers hold a [`BlobId`] and ask for bytes; they never see a path.
//!
//! A blob is stored by writing a file in `blobs/tmp/`, making it durable, and moving it
//! to `blobs/b3/<first two hex digits>/<hex>` with one rename, so a blob is either
//! absent or whole. Two writers of the same bytes make the same file, so whichever
//! finishes last replaces the first with identical bytes, atomically.
//!
//! A blob no row names can be held: moved to `blobs/held/<hex>`, where it no longer reads,
//! and moved back or deleted later (decision 0074).

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, SeekFrom, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use tokio::io::{AsyncRead, AsyncSeekExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::{OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock, watch};

use crate::platform::{self, sync_dir};

/// The directory of blobs inside the library directory.
const BLOBS_DIR: &str = "blobs";
/// The algorithm's folder, and its prefix in a blob's ID. Another algorithm would be
/// another folder beside this one.
const ALGORITHM: &str = "b3";
/// Where writes are staged, inside `blobs/` so that moving a staged file into place never
/// crosses a filesystem, even if `blobs/` is a mount of its own.
const TMP_DIR: &str = "tmp";
/// Where a blob that no row names is kept until it is put back or expires; inside
/// `blobs/` for the same reason as `tmp/`.
const HELD: &str = "held";
/// How long a held blob is kept, from the moment it was moved to `held/`.
pub const HELD_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// What the copy that adopting falls back on reads at a time.
const COPY_BUFFER: usize = 256 * 1024;

/// A blob's ID: `b3:` and the BLAKE3 hash of its exact bytes in 64 lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlobId([u8; 32]);

impl BlobId {
    /// The ID of these bytes.
    pub fn of(bytes: &[u8]) -> BlobId {
        BlobId::from(blake3::hash(bytes))
    }

    pub(crate) fn hex(&self) -> String {
        blake3::Hash::from_bytes(self.0).to_hex().to_string()
    }
}

impl From<blake3::Hash> for BlobId {
    fn from(hash: blake3::Hash) -> BlobId {
        BlobId(*hash.as_bytes())
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{ALGORITHM}:{}", self.hex())
    }
}

impl fmt::Debug for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Text that is not a blob ID.
#[derive(Debug, PartialEq, Eq)]
pub struct ParseBlobIdError;

impl fmt::Display for ParseBlobIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a blob ID is `{ALGORITHM}:` and 64 lowercase hexadecimal digits"
        )
    }
}

impl std::error::Error for ParseBlobIdError {}

impl FromStr for BlobId {
    type Err = ParseBlobIdError;

    fn from_str(text: &str) -> Result<BlobId, ParseBlobIdError> {
        let hex = text
            .strip_prefix(ALGORITHM)
            .and_then(|rest| rest.strip_prefix(':'))
            .filter(|hex| hex.len() == 64)
            .ok_or(ParseBlobIdError)?;
        let mut bytes = [0u8; 32];
        for (byte, pair) in bytes.iter_mut().zip(hex.as_bytes().chunks(2)) {
            *byte = (digit(pair[0])? << 4) | digit(pair[1])?;
        }
        Ok(BlobId(bytes))
    }
}

/// The value of one lowercase hex digit.
fn digit(c: u8) -> Result<u8, ParseBlobIdError> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        _ => Err(ParseBlobIdError),
    }
}

/// A blob that was stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    pub id: BlobId,
    /// Its length in bytes.
    pub size: u64,
}

/// A file outside the store that has been hashed and is on disk ([`BlobStore::hash`]),
/// for [`BlobStore::place`] to move in.
#[derive(Debug)]
pub struct Hashed {
    path: PathBuf,
    stored: Stored,
    /// The file's own, given back to it when it cannot be moved in.
    permissions: fs::Permissions,
}

/// Why the blob store could not be opened.
#[derive(Debug)]
pub struct OpenError {
    pub path: PathBuf,
    pub source: io::Error,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "could not open the blob store at {}: {}",
            self.path.display(),
            self.source
        )
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Why a blob could not be stored, read or removed.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The range starts after it ends or ends after the blob does.
    RangeNotSatisfiable {
        size: u64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(source) => write!(f, "blob store: {source}"),
            Error::RangeNotSatisfiable { size } => {
                write!(f, "that range does not fit a blob of {size} bytes")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(source) => Some(source),
            Error::RangeNotSatisfiable { .. } => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(source: io::Error) -> Error {
        Error::Io(source)
    }
}

/// The blobs of one library. Cheap to clone; every clone is the same store.
#[derive(Clone, Debug)]
pub struct BlobStore {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// `<library>/blobs`.
    root: PathBuf,
    /// Names the next temporary file. Temporary files are removed when the store opens,
    /// so a name only has to be unique within one run.
    next_temp: AtomicU64,
    /// Keeps removing blobs apart from storing bytes that a row is about to name: see
    /// [`BlobStore::pin`] and [`BlobStore::removal`].
    gate: Arc<RwLock<()>>,
    /// How many pins and removals wait at the gate, for [`BlobStore::waiting`].
    waiting: watch::Sender<Waiting>,
    /// Test hook: countdown (0 = off, 1 = fail this call, >1 = decrement and succeed) to
    /// fail right after moving a file into place, before syncing the folder.
    fail_sync_after_rename: AtomicUsize,
    /// Test hook: the next [`BlobStore::hold`] fails before it moves anything.
    fail_next_hold: AtomicBool,
    /// Test hook: the next [`BlobStore::put_back`] fails before it moves anything.
    fail_next_put_back: AtomicBool,
}

/// How many [`Pin`]s and [`Removal`]s have asked for the gate and not yet got it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    pub pins: usize,
    pub removals: usize,
}

/// Counts a pin or a removal waiting at the gate until it has the gate or is dropped.
struct Counted<'a> {
    waiting: &'a watch::Sender<Waiting>,
    removal: bool,
}

impl<'a> Counted<'a> {
    fn new(waiting: &'a watch::Sender<Waiting>, removal: bool) -> Counted<'a> {
        waiting.send_modify(|waiting| *Counted::of(waiting, removal) += 1);
        Counted { waiting, removal }
    }

    fn of(waiting: &mut Waiting, removal: bool) -> &mut usize {
        if removal {
            &mut waiting.removals
        } else {
            &mut waiting.pins
        }
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.waiting
            .send_modify(|waiting| *Counted::of(waiting, self.removal) -= 1);
    }
}

impl Inner {
    fn temp_dir(&self) -> PathBuf {
        self.root.join(TMP_DIR)
    }

    fn shard(&self, id: &BlobId) -> PathBuf {
        self.root.join(ALGORITHM).join(&id.hex()[..2])
    }

    fn blob_path(&self, id: &BlobId) -> PathBuf {
        self.shard(id).join(id.hex())
    }

    fn held_dir(&self) -> PathBuf {
        self.root.join(HELD)
    }

    fn held_path(&self, id: &BlobId) -> PathBuf {
        self.held_dir().join(id.hex())
    }

    /// Moves the stored file of `id` to `held/`, stamped with the moment of the move.
    fn hold(&self, id: &BlobId) -> io::Result<bool> {
        if self.fail_next_hold.swap(false, Ordering::SeqCst) {
            return Err(io::Error::other("injected hold failure"));
        }
        let stored = self.blob_path(id);
        // Stamped, durably, while still in its folder, so that no file is ever in `held/`
        // with the old time a failure between moving and stamping would leave, which the
        // expiry would take at once.
        let file = match platform::open_to_sync(&stored) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        file.set_modified(SystemTime::now())?;
        file.sync_all()?;
        drop(file);
        // A held file of that name holds the same bytes, and is replaced.
        fs::rename(&stored, self.held_path(id))?;
        // In `held/` before it is gone from its folder, after a power cut too.
        sync_dir(&self.held_dir())?;
        sync_dir(&self.shard(id)).map(|()| true)
    }

    /// Moves the held file of `id` back into its folder.
    fn put_back(&self, id: &BlobId) -> io::Result<bool> {
        if self.fail_next_put_back.swap(false, Ordering::SeqCst) {
            return Err(io::Error::other("injected put-back failure"));
        }
        match fs::rename(self.held_path(id), self.blob_path(id)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        }
        sync_dir(&self.shard(id))?;
        sync_dir(&self.held_dir()).map(|()| true)
    }

    /// The held blobs with their modified times.
    fn held(&self) -> io::Result<Vec<(BlobId, SystemTime)>> {
        let dir = self.held_dir();
        let mut held = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let id = name
                .to_str()
                .and_then(|name| format!("{ALGORITHM}:{name}").parse::<BlobId>().ok());
            match id {
                Some(id) => {
                    // Not followed: a link or a folder is no held blob.
                    let metadata = entry.metadata()?;
                    if metadata.is_file() {
                        held.push((id, metadata.modified()?));
                    } else {
                        tracing::warn!(
                            "{} is not a file and is left alone",
                            dir.join(&name).display()
                        );
                    }
                }
                None => tracing::warn!(
                    "{} is not a held blob and is left alone",
                    dir.join(&name).display()
                ),
            }
        }
        Ok(held)
    }

    /// Deletes the held file of `id`.
    fn expire_held(&self, id: &BlobId) -> io::Result<bool> {
        match fs::remove_file(self.held_path(id)) {
            Ok(()) => sync_dir(&self.held_dir()).map(|()| true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// A path for a new temporary file.
    fn new_temp(&self) -> PathBuf {
        let n = self.next_temp.fetch_add(1, Ordering::Relaxed);
        self.temp_dir().join(n.to_string())
    }

    /// Makes the file at `source`, which holds the blob `id`, the stored blob: read-only,
    /// on disk, and moved into its place, or removed when the blob is already stored.
    /// When this returns `Ok` the blob survives a power cut.
    ///
    /// `source` must be on the same filesystem as the store; otherwise this fails with
    /// [`io::ErrorKind::CrossesDevices`], the one error [`Inner::store`] falls back on.
    fn place(&self, source: &Path, id: &BlobId) -> io::Result<()> {
        let file = platform::open_to_sync(source)?;
        // A stored blob is never written again.
        platform::make_read_only(&file)?;
        file.sync_all()?;
        drop(file);
        let destination = self.blob_path(id);
        // Two writers of the same bytes can both find nothing here and both rename; the
        // second replaces the first with the same bytes in one atomic step, and a reader
        // that opened the first keeps it. A blob that is there is not touched.
        if destination.try_exists()? {
            fs::remove_file(source)?;
        } else {
            fs::rename(source, &destination)?;
        }
        let should_fail =
            self.fail_sync_after_rename
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                == Ok(1);
        if should_fail {
            return Err(io::Error::other("injected post-rename failure"));
        }
        // The rename (or, when another writer's rename is still unrecorded, theirs) is
        // durable only once its folder is.
        sync_dir(&self.shard(id))
    }

    /// Hashes the file at `source` once it is on disk, for [`Inner::store`] to move in.
    /// Only a regular file with no other name qualifies: a symlink would be stored as a
    /// link, and another name for the file would go on reaching the stored blob.
    fn hash(&self, source: &Path) -> io::Result<Hashed> {
        let metadata = fs::symlink_metadata(source)?;
        if !metadata.is_file() || !platform::has_one_name(source, &metadata)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} is not a regular file with one name, which is what can be adopted",
                    source.display()
                ),
            ));
        }
        platform::open_to_sync(source)?.sync_all()?;
        let mut hasher = blake3::Hasher::new();
        let size = hasher.update_reader(File::open(source)?)?.count();
        Ok(Hashed {
            path: source.to_owned(),
            stored: Stored {
                id: BlobId::from(hasher.finalize()),
                size,
            },
            permissions: metadata.permissions(),
        })
    }

    /// Stores a hashed file by moving it, or by copying it when it is on another
    /// filesystem. A failure leaves the file as it was, its mode included, unless the
    /// blob was already moved in.
    fn store(&self, hashed: Hashed) -> io::Result<Stored> {
        let Hashed {
            path,
            stored,
            permissions,
        } = hashed;
        let placed = match self.place(&path, &stored.id) {
            Ok(()) => Ok(stored),
            Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                self.adopt_by_copy(&path)
            }
            Err(error) => Err(error),
        };
        if placed.is_err() {
            // `place` makes the file read-only before it knows it can move it. Nothing
            // to restore, and nothing to report, when the file is already gone.
            let _ = fs::set_permissions(&path, permissions);
        }
        placed
    }

    /// Stores the file at `source` by copying it into the store's own filesystem first,
    /// then removes it.
    fn adopt_by_copy(&self, source: &Path) -> io::Result<Stored> {
        let temp = self.new_temp();
        let copied = self.copy_to(source, &temp).and_then(|stored| {
            self.place(&temp, &stored.id)?;
            Ok(stored)
        });
        match copied {
            Ok(stored) => {
                fs::remove_file(source)?;
                Ok(stored)
            }
            Err(error) => {
                let _ = fs::remove_file(&temp);
                Err(error)
            }
        }
    }

    fn copy_to(&self, source: &Path, temp: &Path) -> io::Result<Stored> {
        let mut input = File::open(source)?;
        let mut output = File::options().write(true).create_new(true).open(temp)?;
        let mut hasher = blake3::Hasher::new();
        let mut buffer = vec![0u8; COPY_BUFFER];
        let mut size = 0u64;
        loop {
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
            output.write_all(&buffer[..n])?;
            size += n as u64;
        }
        output.sync_all()?;
        Ok(Stored {
            id: BlobId::from(hasher.finalize()),
            size,
        })
    }
}

/// Runs blocking file work off the async threads. A panic in it resumes in the caller.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, Error> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(Error::Io),
        Err(join) => std::panic::resume_unwind(join.into_panic()),
    }
}

impl BlobStore {
    /// Opens the store in the library directory `library`, making its folders and
    /// removing what an earlier run left half-written. The library's lock must be held,
    /// which is what makes the second safe.
    pub fn open(library: &Path) -> Result<BlobStore, OpenError> {
        let root = library.join(BLOBS_DIR);
        let inner = Inner {
            root,
            next_temp: AtomicU64::new(0),
            gate: Arc::new(RwLock::new(())),
            waiting: watch::Sender::new(Waiting::default()),
            fail_sync_after_rename: AtomicUsize::new(0),
            fail_next_hold: AtomicBool::new(false),
            fail_next_put_back: AtomicBool::new(false),
        };
        open_folders(library, &inner).map_err(|(path, source)| OpenError { path, source })?;
        Ok(BlobStore {
            inner: Arc::new(inner),
        })
    }

    /// Starts a new blob. Nothing is stored until [`BlobWriter::finish`].
    pub async fn writer(&self) -> Result<BlobWriter, Error> {
        // One system call, made here and not on a blocking thread, so that a future dropped
        // mid-way cannot leave a staging file that no writer owns.
        let temp = self.inner.new_temp();
        let file =
            platform::private_file(File::options().write(true).create_new(true)).open(&temp)?;
        Ok(BlobWriter {
            store: self.clone(),
            temp: Some(temp),
            file: Some(tokio::fs::File::from_std(file)),
            hasher: blake3::Hasher::new(),
            size: 0,
        })
    }

    /// Stores the file at `path` as a blob by moving it: it is hashed, then renamed into
    /// the store, or removed when the blob is already there. The file must be on the
    /// library's filesystem for the move to cost nothing (it is copied otherwise) and
    /// must not change while this runs. It is [`BlobStore::hash`] and
    /// [`BlobStore::place`] in a row, for a file small enough to hash under a [`Pin`].
    pub async fn adopt(&self, path: &Path) -> Result<Stored, Error> {
        let inner = self.inner.clone();
        let path = path.to_owned();
        blocking(move || inner.store(inner.hash(&path)?)).await
    }

    /// Makes the file at `path` durable and hashes it, for [`BlobStore::place`] to move
    /// in: the part of storing it that takes as long as the file is large, and needs no
    /// [`Pin`]. Moves nothing and leaves the file's mode alone. Refuses anything but a
    /// regular file with one name. The file must not change until it is placed.
    pub async fn hash(&self, path: &Path) -> Result<Hashed, Error> {
        let inner = self.inner.clone();
        let path = path.to_owned();
        blocking(move || inner.hash(&path)).await
    }

    /// Stores a hashed file as a blob by moving it, or removes it when the blob is already
    /// there. It is copied when it is not on the store's filesystem. Called under the
    /// store's [`Pin`], held until the row that names the blob is written. A failure leaves
    /// the file with the mode it had, unless the blob was already moved in.
    pub async fn place(&self, hashed: Hashed) -> Result<Stored, Error> {
        let inner = self.inner.clone();
        blocking(move || inner.store(hashed)).await
    }

    /// Causes the next [`BlobStore::adopt`] (or finish) to fail right after renaming the
    /// file into place, before syncing its folder. For tests.
    #[doc(hidden)]
    pub fn fail_sync_after_rename_once(&self) {
        self.fail_sync_after_rename_after(0);
    }

    /// Causes the `(skip + 1)`-th [`BlobStore::adopt`] (or finish) to fail right after
    /// renaming the file into place, before syncing its folder. For tests.
    #[doc(hidden)]
    pub fn fail_sync_after_rename_after(&self, skip: usize) {
        self.inner
            .fail_sync_after_rename
            .store(skip + 1, Ordering::SeqCst);
    }

    /// Opens a blob for reading. `None` when no such blob is stored.
    pub async fn read(&self, id: &BlobId) -> Result<Option<BlobReader>, Error> {
        match tokio::fs::File::open(self.inner.blob_path(id)).await {
            Ok(file) => {
                let size = file.metadata().await?.len();
                Ok(Some(BlobReader { file, size }))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The path of the stored file, for a program outside this process to read, or `None`
    /// when nothing is stored under `id`. The caller only reads it: it never writes,
    /// renames or removes it. A backend that is not the local disk would stage a
    /// temporary copy here instead.
    pub fn local_path(&self, id: &BlobId) -> Option<PathBuf> {
        let path = self.inner.blob_path(id);
        path.is_file().then_some(path)
    }

    /// Holds the gate shared: no blob is removed while the pin is held. Taken by whoever
    /// stores or adopts bytes and has not yet committed the row that names them, before
    /// the database's writer, and dropped once that write has committed or failed.
    pub async fn pin(&self) -> Pin {
        let counted = Counted::new(&self.inner.waiting, false);
        let pin = Pin(self.inner.gate.clone().read_owned().await);
        drop(counted);
        pin
    }

    /// Holds the gate exclusively, once every pin is dropped; pins asked for meanwhile wait
    /// behind it. Held while deciding which blobs to remove, deleting their rows and
    /// removing their files, and taken before the database's writer.
    pub async fn removal(&self) -> Removal {
        let counted = Counted::new(&self.inner.waiting, true);
        let removal = Removal(self.inner.gate.clone().write_owned().await);
        drop(counted);
        removal
    }

    /// How many pins and removals are waiting at the gate: counted from the moment they
    /// ask, before they have it, and until they have it or are dropped. A test that must
    /// see one parked waits for the count, with `wait_for`, instead of for a time.
    pub fn waiting(&self) -> watch::Receiver<Waiting> {
        self.inner.waiting.subscribe()
    }

    /// Removes a blob; whether it was there. A reader that had it open keeps reading it.
    /// Only under the store's [`Removal`].
    pub async fn remove(&self, id: &BlobId, removal: &Removal) -> Result<bool, Error> {
        self.check(removal);
        let inner = self.inner.clone();
        let id = *id;
        blocking(move || match fs::remove_file(inner.blob_path(&id)) {
            Ok(()) => sync_dir(&inner.shard(&id)).map(|()| true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        })
        .await
    }

    /// Panics unless `removal` is this store's: one of another store would let a commit
    /// to this one run beside the removal.
    fn check(&self, removal: &Removal) {
        assert!(
            Arc::ptr_eq(OwnedRwLockWriteGuard::rwlock(&removal.0), &self.inner.gate),
            "a removal is held on the store it removes from"
        );
    }

    /// Moves a stored blob to `blobs/held/` and sets its modified time to now; whether it
    /// was stored. It no longer reads. A reader that had it open keeps reading it. Only
    /// under the store's [`Removal`].
    pub async fn hold(&self, id: &BlobId, removal: &Removal) -> Result<bool, Error> {
        self.check(removal);
        let inner = self.inner.clone();
        let id = *id;
        blocking(move || inner.hold(&id)).await
    }

    /// Moves a held blob back to where it is stored, so that it reads again; whether one
    /// was held. Only under the store's [`Removal`].
    pub async fn put_back(&self, id: &BlobId, removal: &Removal) -> Result<bool, Error> {
        self.check(removal);
        let inner = self.inner.clone();
        let id = *id;
        blocking(move || inner.put_back(&id)).await
    }

    /// The held blobs, each with the modified time it was given when it was held. A name
    /// in `blobs/held/` that is not a blob, or not a file, is skipped and logged.
    pub async fn held(&self) -> Result<Vec<(BlobId, SystemTime)>, Error> {
        let inner = self.inner.clone();
        blocking(move || inner.held()).await
    }

    /// Deletes a held blob; whether one was held. Only under the store's [`Removal`].
    pub async fn expire_held(&self, id: &BlobId, removal: &Removal) -> Result<bool, Error> {
        self.check(removal);
        let inner = self.inner.clone();
        let id = *id;
        blocking(move || inner.expire_held(&id)).await
    }

    /// Where the held file of `id` is, held or not. For tests, which backdate it.
    #[doc(hidden)]
    pub fn held_path(&self, id: &BlobId) -> PathBuf {
        self.inner.held_path(id)
    }

    /// Causes the next [`BlobStore::hold`] to fail before it moves anything. For tests.
    #[doc(hidden)]
    pub fn fail_next_hold(&self) {
        self.inner.fail_next_hold.store(true, Ordering::SeqCst);
    }

    /// Causes the next [`BlobStore::put_back`] to fail before it moves anything. For tests.
    #[doc(hidden)]
    pub fn fail_next_put_back(&self) {
        self.inner.fail_next_put_back.store(true, Ordering::SeqCst);
    }

    /// The blobs stored in folder `folder` (`blobs/b3/<folder as two hex digits>/`). A
    /// name that is not a blob of that folder is skipped, and logged.
    pub async fn list(&self, folder: u8) -> Result<Vec<BlobId>, Error> {
        let dir = self
            .inner
            .root
            .join(ALGORITHM)
            .join(format!("{folder:02x}"));
        blocking(move || {
            let prefix = format!("{folder:02x}");
            let mut ids = Vec::new();
            for entry in fs::read_dir(&dir)? {
                let name = entry?.file_name();
                let id = name
                    .to_str()
                    .filter(|name| name.starts_with(&prefix))
                    .and_then(|name| format!("{ALGORITHM}:{name}").parse::<BlobId>().ok());
                match id {
                    Some(id) => ids.push(id),
                    None => tracing::warn!(
                        "{} is not a blob and is left alone",
                        dir.join(&name).display()
                    ),
                }
            }
            Ok(ids)
        })
        .await
    }
}

/// The gate held shared ([`BlobStore::pin`]): no blob is removed while this lives.
#[derive(Debug)]
pub struct Pin(#[allow(dead_code)] OwnedRwLockReadGuard<()>);

/// The gate held exclusively ([`BlobStore::removal`]): no bytes are being stored for a
/// row not yet committed while this lives, which is what [`BlobStore::remove`] needs.
#[derive(Debug)]
pub struct Removal(OwnedRwLockWriteGuard<()>);

/// Creates the store's folders, makes them durable and empties `blobs/tmp/`, but not
/// `blobs/held/`. On failure
/// says which path it failed on.
fn open_folders(library: &Path, inner: &Inner) -> Result<(), (PathBuf, io::Error)> {
    fn at<T>(path: &Path, result: io::Result<T>) -> Result<T, (PathBuf, io::Error)> {
        result.map_err(|error| (path.to_owned(), error))
    }
    let make = |path: &Path| at(path, platform::private_dir(path));
    let temp = inner.temp_dir();
    let algorithm = inner.root.join(ALGORITHM);
    let held = inner.held_dir();
    make(&temp)?;
    make(&held)?;
    for shard in 0..=255u8 {
        make(&algorithm.join(format!("{shard:02x}")))?;
    }
    // Whatever is in `tmp` is a write that never finished: nothing else can be writing,
    // since the library's lock is ours.
    for entry in at(&temp, fs::read_dir(&temp))? {
        let entry = at(&temp, entry)?;
        let path = entry.path();
        if at(&path, entry.file_type())?.is_dir() {
            at(&path, fs::remove_dir_all(&path))?;
        } else {
            at(&path, fs::remove_file(&path))?;
        }
    }
    // New folders are in their parents' folders only once those are durable.
    for shard in 0..=255u8 {
        let path = algorithm.join(format!("{shard:02x}"));
        at(&path, sync_dir(&path))?;
    }
    for path in [&algorithm, &temp, &held, &inner.root] {
        at(path, sync_dir(path))?;
    }
    at(library, sync_dir(library))
}

/// A blob being written: the bytes written so far are hashed as they go.
#[derive(Debug)]
pub struct BlobWriter {
    store: BlobStore,
    /// The staging file, until it is stored or removed.
    temp: Option<PathBuf>,
    file: Option<tokio::fs::File>,
    hasher: blake3::Hasher,
    size: u64,
}

impl BlobWriter {
    /// Makes the blob durable and visible under its ID, which this returns. Writing the
    /// same bytes as a blob already stored changes nothing.
    ///
    /// Dropping the future before the file is flushed deletes it. After that the move
    /// into place completes even if the future is dropped, as a database write does, so
    /// a cancelled finish leaves either no blob or a whole one.
    pub async fn finish(mut self) -> Result<Stored, Error> {
        let mut file = self.file.take().expect("a writer is finished once");
        file.flush().await?;
        drop(file);
        let stored = Stored {
            id: BlobId::from(self.hasher.finalize()),
            size: self.size,
        };
        let temp = self.temp.take().expect("a writer is finished once");
        let inner = self.store.inner.clone();
        blocking(move || {
            let placed = inner.place(&temp, &stored.id);
            if placed.is_err() {
                let _ = fs::remove_file(&temp);
            }
            placed
        })
        .await?;
        Ok(stored)
    }
}

impl Drop for BlobWriter {
    fn drop(&mut self) {
        // A writer that was not finished leaves no file behind.
        if let Some(temp) = self.temp.take() {
            let _ = fs::remove_file(temp);
        }
    }
}

impl AsyncWrite for BlobWriter {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        let file = this
            .file
            .as_mut()
            .expect("a writer is not used once finished");
        let written = std::pin::Pin::new(file).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &written {
            this.hasher.update(&buf[..*n]);
            this.size += *n as u64;
        }
        written
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        let file = self
            .file
            .as_mut()
            .expect("a writer is not used once finished");
        std::pin::Pin::new(file).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        let file = self
            .file
            .as_mut()
            .expect("a writer is not used once finished");
        std::pin::Pin::new(file).poll_shutdown(cx)
    }
}

/// A blob opened for reading.
#[derive(Debug)]
pub struct BlobReader {
    file: tokio::fs::File,
    size: u64,
}

impl BlobReader {
    /// The blob's length in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The bytes from `range.start` up to, not including, `range.end`.
    pub async fn range(mut self, range: Range<u64>) -> Result<BlobRange, Error> {
        if range.start > range.end || range.end > self.size {
            return Err(Error::RangeNotSatisfiable { size: self.size });
        }
        self.file.seek(SeekFrom::Start(range.start)).await?;
        let len = range.end - range.start;
        Ok(BlobRange {
            inner: tokio::io::AsyncReadExt::take(self.file, len),
            len,
        })
    }
}

/// A byte range of a blob, read as a stream.
#[derive(Debug)]
pub struct BlobRange {
    inner: tokio::io::Take<tokio::fs::File>,
    len: u64,
}

impl BlobRange {
    /// How many bytes the range holds.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl AsyncRead for BlobRange {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::Barrier;

    use super::*;
    use crate::platform::file_id;
    use crate::scratch::{HANG, Scratch, Unwritable, assert_mode};

    /// The BLAKE3 hash of no bytes, from the BLAKE3 test vectors.
    const EMPTY: &str = "b3:af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262";

    fn store() -> (Scratch, BlobStore) {
        let scratch = Scratch::new();
        let store = BlobStore::open(scratch.path()).unwrap();
        (scratch, store)
    }

    /// Bytes that do not repeat on any short period.
    fn bytes(len: usize) -> Vec<u8> {
        (0..len).map(|i| ((i * 31 + i / 251) % 253) as u8).collect()
    }

    async fn store_chunks(store: &BlobStore, data: &[u8], chunk: usize) -> Stored {
        let mut writer = store.writer().await.unwrap();
        for part in data.chunks(chunk.max(1)) {
            writer.write_all(part).await.unwrap();
        }
        writer.finish().await.unwrap()
    }

    async fn read_all(store: &BlobStore, id: &BlobId) -> Vec<u8> {
        let reader = store.read(id).await.unwrap().expect("the blob is stored");
        let size = reader.size();
        let mut out = Vec::new();
        reader
            .range(0..size)
            .await
            .unwrap()
            .read_to_end(&mut out)
            .await
            .unwrap();
        out
    }

    async fn read_range(store: &BlobStore, id: &BlobId, range: Range<u64>) -> Vec<u8> {
        let reader = store.read(id).await.unwrap().unwrap();
        let mut out = Vec::new();
        reader
            .range(range)
            .await
            .unwrap()
            .read_to_end(&mut out)
            .await
            .unwrap();
        out
    }

    /// Every file under `dir`, recursively.
    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(files(&path));
            } else {
                found.push(path);
            }
        }
        found.sort();
        found
    }

    fn stored_files(scratch: &Scratch) -> Vec<PathBuf> {
        files(&scratch.path().join("blobs").join("b3"))
    }

    fn temp_files(scratch: &Scratch) -> Vec<PathBuf> {
        files(&scratch.path().join("blobs").join("tmp"))
    }

    // The ID

    #[test]
    fn the_id_of_no_bytes_is_the_published_blake3_hash() {
        assert_eq!(BlobId::of(b"").to_string(), EMPTY);
    }

    #[test]
    fn an_id_prints_what_it_parsed() {
        let id = BlobId::of(b"hoard");
        let text = id.to_string();
        assert!(text.starts_with("b3:"));
        assert_eq!(text.len(), 3 + 64);
        assert_eq!(text.parse::<BlobId>().unwrap(), id);
        assert_eq!(format!("{id:?}"), text);
    }

    #[test]
    fn only_canonical_text_is_an_id() {
        let good = BlobId::of(b"x").to_string();
        let hex = &good[3..];
        assert!(good.parse::<BlobId>().is_ok());
        for bad in [
            String::new(),
            "b3:".to_owned(),
            hex.to_owned(),
            format!("b4:{hex}"),
            format!("B3:{hex}"),
            format!("b3:{}", hex.to_uppercase()),
            format!("b3:{}", &hex[1..]),
            format!("b3:{hex}0"),
            format!("b3:{}g", &hex[1..]),
            format!("b3: {}", &hex[1..]),
            format!("b3:{}é", &hex[2..]),
            format!("b3:../{}", &hex[3..]),
        ] {
            assert_eq!(bad.parse::<BlobId>(), Err(ParseBlobIdError), "{bad:?}");
        }
    }

    // Opening

    #[test]
    fn opening_makes_the_folders_for_this_user_only() {
        let (scratch, _store) = store();
        let blobs = scratch.path().join("blobs");
        assert_mode(&blobs, 0o700);
        assert_mode(&blobs.join("tmp"), 0o700);
        assert_mode(&blobs.join("b3"), 0o700);
        for shard in 0..=255u8 {
            let dir = blobs.join("b3").join(format!("{shard:02x}"));
            assert!(dir.is_dir(), "{}", dir.display());
            assert_mode(&dir, 0o700);
        }
        assert_eq!(fs::read_dir(blobs.join("b3")).unwrap().count(), 256);
    }

    #[test]
    fn opening_again_keeps_what_is_stored() {
        let (scratch, first) = store();
        let stored = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(store_chunks(&first, b"kept", 4));
        let second = BlobStore::open(scratch.path()).unwrap();
        let again = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(read_all(&second, &stored.id));
        assert_eq!(again, b"kept");
    }

    #[test]
    fn opening_removes_temporary_files_a_crash_left_and_keeps_the_blobs() {
        let (scratch, store) = store();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let stored = rt.block_on(store_chunks(&store, b"finished before the crash", 5));
        // A write that was cut off, and one that was complete but never moved into place.
        fs::write(scratch.path().join("blobs/tmp/0"), b"half").unwrap();
        fs::write(
            scratch.path().join("blobs/tmp/1"),
            b"finished before the crash",
        )
        .unwrap();
        drop(store);

        let store = BlobStore::open(scratch.path()).unwrap();
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
        assert_eq!(
            rt.block_on(read_all(&store, &stored.id)),
            b"finished before the crash"
        );
    }

    #[test]
    fn opening_fails_naming_the_path_when_the_library_is_not_a_directory() {
        let scratch = Scratch::new();
        let file = scratch.path().join("file");
        fs::write(&file, b"").unwrap();
        let error = BlobStore::open(&file).unwrap_err();
        assert!(error.path.starts_with(&file), "{error:?}");
        assert!(error.to_string().contains("blob"), "{error}");
    }

    // Writing and reading

    #[tokio::test]
    async fn bytes_come_back_exactly_under_the_id_of_their_hash() {
        let (scratch, store) = store();
        for (len, chunk) in [(0, 1), (1, 1), (5, 2), (4096, 1000), (5 << 20, 65_537)] {
            let data = bytes(len);
            let stored = store_chunks(&store, &data, chunk).await;
            assert_eq!(stored.id, BlobId::of(&data), "{len} bytes");
            assert_eq!(stored.size, len as u64);
            assert_eq!(read_all(&store, &stored.id).await, data, "{len} bytes");
        }
        assert_eq!(stored_files(&scratch).len(), 5);
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
    }

    #[tokio::test]
    async fn the_empty_blob_is_stored_under_the_hash_of_nothing() {
        let (_scratch, store) = store();
        let stored = store_chunks(&store, b"", 1).await;
        assert_eq!(stored.id.to_string(), EMPTY);
        assert_eq!(stored.size, 0);
        assert_eq!(read_all(&store, &stored.id).await, b"");
    }

    #[tokio::test]
    async fn a_blob_is_a_read_only_file_named_by_its_hash_in_its_shard() {
        let (scratch, store) = store();
        let stored = store_chunks(&store, b"where do I live", 100).await;
        let hex = &stored.id.to_string()[3..];
        let path = scratch.path().join("blobs/b3").join(&hex[..2]).join(hex);
        assert_eq!(stored_files(&scratch), vec![path.clone()]);
        assert_mode(&path, 0o400);
        assert_eq!(fs::read(&path).unwrap(), b"where do I live");
    }

    #[tokio::test]
    async fn nothing_is_there_until_the_writer_finishes() {
        let (scratch, store) = store();
        let data = bytes(1000);
        let id = BlobId::of(&data);
        let mut writer = store.writer().await.unwrap();
        writer.write_all(&data).await.unwrap();
        writer.flush().await.unwrap();
        assert!(store.read(&id).await.unwrap().is_none());
        assert_eq!(stored_files(&scratch), Vec::<PathBuf>::new());
        writer.finish().await.unwrap();
        assert!(store.read(&id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn a_writer_dropped_unfinished_leaves_nothing() {
        let (scratch, store) = store();
        let data = bytes(1000);
        let mut writer = store.writer().await.unwrap();
        writer.write_all(&data).await.unwrap();
        assert_eq!(temp_files(&scratch).len(), 1);
        drop(writer);
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
        assert_eq!(stored_files(&scratch), Vec::<PathBuf>::new());
        assert!(store.read(&BlobId::of(&data)).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn the_same_bytes_again_leave_one_file_untouched() {
        let (scratch, store) = store();
        let first = store_chunks(&store, b"twice", 5).await;
        let path = stored_files(&scratch).pop().unwrap();
        let before = file_id(&path);
        let second = store_chunks(&store, b"twice", 2).await;
        assert_eq!(first, second);
        assert_eq!(stored_files(&scratch), vec![path.clone()]);
        assert_eq!(file_id(&path), before);
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn many_writers_of_the_same_bytes_finishing_together_leave_one_blob() {
        const WRITERS: usize = 16;
        let (scratch, store) = store();
        let data = Arc::new(bytes(300_000));
        // Every writer has written all of its bytes before any of them finishes, and
        // they all start finishing at one moment, so their checks for an existing blob
        // and their moves into place overlap.
        let barrier = Arc::new(Barrier::new(WRITERS));
        let tasks: Vec<_> = (0..WRITERS)
            .map(|_| {
                let (store, data, barrier) = (store.clone(), data.clone(), barrier.clone());
                tokio::spawn(async move {
                    let mut writer = store.writer().await.unwrap();
                    writer.write_all(&data).await.unwrap();
                    barrier.wait().await;
                    writer.finish().await.unwrap()
                })
            })
            .collect();
        let mut results = Vec::new();
        for task in tasks {
            results.push(task.await.unwrap());
        }
        let id = BlobId::of(&data);
        assert!(results.iter().all(|s| s.id == id && s.size == 300_000));
        assert_eq!(stored_files(&scratch).len(), 1);
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
        assert_eq!(read_all(&store, &id).await, *data);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_writer_and_an_adopter_of_the_same_bytes_leave_one_blob() {
        let (scratch, store) = store();
        let data = bytes(100_000);
        let source = scratch.path().join("upload");
        fs::write(&source, &data).unwrap();
        let mut writer = store.writer().await.unwrap();
        writer.write_all(&data).await.unwrap();
        let (written, adopted) = tokio::join!(writer.finish(), store.adopt(&source));
        assert_eq!(written.unwrap().id, adopted.unwrap().id);
        assert_eq!(stored_files(&scratch).len(), 1);
        assert!(!source.exists());
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
    }

    #[tokio::test]
    async fn a_reader_keeps_its_bytes_when_the_blob_is_removed() {
        let (_scratch, store) = store();
        let data = bytes(10_000);
        let id = store_chunks(&store, &data, 1000).await.id;
        let reader = store.read(&id).await.unwrap().unwrap();
        assert!(store.remove(&id, &store.removal().await).await.unwrap());
        assert!(store.read(&id).await.unwrap().is_none());
        let mut out = Vec::new();
        reader
            .range(0..10_000)
            .await
            .unwrap()
            .read_to_end(&mut out)
            .await
            .unwrap();
        assert_eq!(out, data);
    }

    #[tokio::test]
    async fn a_reader_keeps_its_bytes_when_the_blob_is_stored_again() {
        let (_scratch, store) = store();
        let data = bytes(10_000);
        let id = store_chunks(&store, &data, 1000).await.id;
        let reader = store.read(&id).await.unwrap().unwrap();
        store.remove(&id, &store.removal().await).await.unwrap();
        assert_eq!(store_chunks(&store, &data, 3000).await.id, id);
        let mut out = Vec::new();
        reader
            .range(0..10_000)
            .await
            .unwrap()
            .read_to_end(&mut out)
            .await
            .unwrap();
        assert_eq!(out, data);
        assert_eq!(read_all(&store, &id).await, data);
    }

    #[tokio::test]
    async fn removing_says_whether_the_blob_was_there() {
        let (scratch, store) = store();
        let id = store_chunks(&store, b"short lived", 11).await.id;
        let removal = store.removal().await;
        assert!(store.remove(&id, &removal).await.unwrap());
        assert!(!store.remove(&id, &removal).await.unwrap());
        assert_eq!(stored_files(&scratch), Vec::<PathBuf>::new());
        assert!(
            !store
                .remove(&BlobId::of(b"never stored"), &removal)
                .await
                .unwrap()
        );
    }

    /// Waits until the gate has `pins` pins and `removals` removals waiting.
    async fn waits_for(store: &BlobStore, pins: usize, removals: usize) {
        let mut waiting = store.waiting();
        tokio::time::timeout(
            HANG,
            waiting.wait_for(|waiting| *waiting == Waiting { pins, removals }),
        )
        .await
        .expect("the waiters were counted in time")
        .unwrap();
    }

    #[tokio::test]
    async fn the_gate_counts_the_pins_and_removals_waiting_at_it() {
        let (_scratch, store) = store();
        assert_eq!(*store.waiting().borrow(), Waiting::default());
        let removal = store.removal().await;
        assert_eq!(*store.waiting().borrow(), Waiting::default());
        let pins: Vec<_> = (0..2)
            .map(|_| {
                tokio::spawn({
                    let store = store.clone();
                    async move { store.pin().await }
                })
            })
            .collect();
        let queued = tokio::spawn({
            let store = store.clone();
            async move { store.removal().await }
        });
        let mut waiting = store.waiting();
        tokio::time::timeout(
            HANG,
            waiting.wait_for(|waiting| {
                *waiting
                    == Waiting {
                        pins: 2,
                        removals: 1,
                    }
            }),
        )
        .await
        .unwrap()
        .unwrap();
        // One that is dropped while it waits is no longer counted.
        queued.abort();
        let _ = queued.await;
        waits_for(&store, 2, 0).await;
        // Those that get the gate are no longer counted.
        drop(removal);
        for pin in pins {
            drop(pin.await.unwrap());
        }
        waits_for(&store, 0, 0).await;
    }

    #[tokio::test]
    async fn a_removal_waits_for_every_pin_and_pins_wait_for_it() {
        let (_scratch, store) = store();
        let first = store.pin().await;
        let second = store.pin().await;
        let removal = tokio::spawn({
            let store = store.clone();
            async move { store.removal().await }
        });
        waits_for(&store, 0, 1).await;
        drop(first);
        assert!(!removal.is_finished(), "a pin still holds the gate");
        drop(second);
        let removal = tokio::time::timeout(HANG, removal)
            .await
            .expect("the pins are gone")
            .unwrap();
        // A pin asked for now waits behind the removal.
        let late = tokio::spawn({
            let store = store.clone();
            async move { store.pin().await }
        });
        waits_for(&store, 1, 0).await;
        assert!(!late.is_finished(), "a removal holds the gate");
        drop(removal);
        tokio::time::timeout(HANG, late)
            .await
            .expect("the removal is gone")
            .unwrap();
    }

    #[tokio::test]
    async fn a_waiting_removal_is_not_starved_by_new_pins() {
        let (_scratch, store) = store();
        let pin = store.pin().await;
        let removal = tokio::spawn({
            let store = store.clone();
            async move { store.removal().await }
        });
        waits_for(&store, 0, 1).await;
        // A pin asked for after the removal waits behind it.
        let late = tokio::spawn({
            let store = store.clone();
            async move { store.pin().await }
        });
        waits_for(&store, 1, 1).await;
        assert!(!late.is_finished());
        drop(pin);
        let removal = tokio::time::timeout(HANG, removal).await.unwrap().unwrap();
        assert!(!late.is_finished());
        drop(removal);
        tokio::time::timeout(HANG, late).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn listing_a_folder_gives_the_blobs_stored_in_it_and_nothing_else() {
        let (scratch, store) = store();
        let mut ids = Vec::new();
        for n in 0..40u32 {
            ids.push(store_chunks(&store, &n.to_le_bytes(), 4).await.id);
        }
        let id = ids[0];
        let folder = u8::from_str_radix(&id.hex()[..2], 16).unwrap();
        let shard = scratch.path().join("blobs/b3").join(&id.hex()[..2]);
        // Names that are no blob of this folder: skipped.
        fs::write(shard.join("not-a-blob"), b"x").unwrap();
        let elsewhere = ids
            .iter()
            .find(|other| other.hex()[..2] != id.hex()[..2])
            .unwrap();
        fs::write(shard.join(elsewhere.hex()), b"x").unwrap();
        let mut expected: Vec<BlobId> = ids
            .iter()
            .filter(|other| other.hex()[..2] == id.hex()[..2])
            .copied()
            .collect();
        expected.sort();
        let mut listed = store.list(folder).await.unwrap();
        listed.sort();
        assert_eq!(listed, expected);
        let empty = (0..=255u8)
            .find(|folder| {
                ids.iter()
                    .all(|id| id.hex()[..2] != format!("{folder:02x}"))
            })
            .unwrap();
        assert_eq!(store.list(empty).await.unwrap(), Vec::<BlobId>::new());
    }

    #[tokio::test]
    async fn a_stored_blob_lends_its_path_and_one_not_stored_has_none() {
        let (_scratch, store) = store();
        let id = store_chunks(&store, b"lent out", 8).await.id;
        let path = store.local_path(&id).expect("a stored blob has a path");
        assert_eq!(std::fs::read(&path).unwrap(), b"lent out");
        assert_eq!(store.local_path(&BlobId::of(b"never stored")), None);
        store.remove(&id, &store.removal().await).await.unwrap();
        assert_eq!(store.local_path(&id), None);
    }

    #[tokio::test]
    async fn an_unknown_id_is_not_there() {
        let (_scratch, store) = store();
        assert!(store.read(&BlobId::of(b"nothing")).await.unwrap().is_none());
    }

    // Ranges

    #[tokio::test]
    async fn a_range_is_exactly_those_bytes() {
        let (_scratch, store) = store();
        let data = bytes(1000);
        let id = store_chunks(&store, &data, 77).await.id;
        assert_eq!(read_range(&store, &id, 0..10).await, &data[..10]);
        assert_eq!(read_range(&store, &id, 400..650).await, &data[400..650]);
        assert_eq!(read_range(&store, &id, 990..1000).await, &data[990..]);
        assert_eq!(read_range(&store, &id, 0..1000).await, data);
        assert_eq!(read_range(&store, &id, 999..1000).await, &data[999..]);
        assert_eq!(read_range(&store, &id, 5..5).await, b"");
        assert_eq!(read_range(&store, &id, 1000..1000).await, b"");
    }

    #[tokio::test]
    async fn a_range_across_many_reads_is_exact() {
        let (_scratch, store) = store();
        let data = bytes(3 << 20);
        let id = store_chunks(&store, &data, 1 << 20).await.id;
        let (start, end) = (1_000_003u64, 2_900_001u64);
        assert_eq!(
            read_range(&store, &id, start..end).await,
            &data[start as usize..end as usize]
        );
    }

    #[tokio::test]
    async fn a_range_knows_its_length() {
        let (_scratch, store) = store();
        let id = store_chunks(&store, &bytes(100), 100).await.id;
        let reader = store.read(&id).await.unwrap().unwrap();
        assert_eq!(reader.size(), 100);
        let range = reader.range(10..40).await.unwrap();
        assert_eq!(range.len(), 30);
        assert!(!range.is_empty());
    }

    #[tokio::test]
    async fn a_range_past_the_end_or_backwards_is_an_error() {
        let (_scratch, store) = store();
        let id = store_chunks(&store, &bytes(100), 100).await.id;
        for range in [0..101, 100..101, 101..101, 50..200] {
            let reader = store.read(&id).await.unwrap().unwrap();
            let error = reader.range(range.clone()).await.unwrap_err();
            assert!(
                matches!(error, Error::RangeNotSatisfiable { size: 100 }),
                "{range:?}: {error:?}"
            );
        }
        #[allow(clippy::reversed_empty_ranges)]
        let backwards = 60..50;
        let reader = store.read(&id).await.unwrap().unwrap();
        let error = reader.range(backwards).await.unwrap_err();
        assert!(
            matches!(error, Error::RangeNotSatisfiable { .. }),
            "{error:?}"
        );
    }

    // Adopting

    #[tokio::test]
    async fn adopting_moves_a_file_into_the_store_under_its_hash() {
        let (scratch, store) = store();
        let data = bytes(70_000);
        let source = scratch.path().join("upload");
        fs::write(&source, &data).unwrap();
        let stored = store.adopt(&source).await.unwrap();
        assert_eq!(stored.id, BlobId::of(&data));
        assert_eq!(stored.size, 70_000);
        assert!(!source.exists());
        assert_eq!(read_all(&store, &stored.id).await, data);
        let files = stored_files(&scratch);
        assert_eq!(files.len(), 1);
        assert_mode(&files[0], 0o400);
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
    }

    #[tokio::test]
    async fn adopting_bytes_already_stored_keeps_that_file_and_removes_the_source() {
        let (scratch, store) = store();
        let first = store_chunks(&store, b"already here", 3).await;
        let path = stored_files(&scratch).pop().unwrap();
        let before = file_id(&path);
        let source = scratch.path().join("upload");
        fs::write(&source, b"already here").unwrap();
        assert_eq!(store.adopt(&source).await.unwrap(), first);
        assert!(!source.exists());
        assert_eq!(stored_files(&scratch), vec![path.clone()]);
        assert_eq!(file_id(&path), before);
    }

    #[tokio::test]
    async fn adopting_a_missing_file_is_an_error() {
        let (scratch, store) = store();
        let error = store
            .adopt(&scratch.path().join("nothing"))
            .await
            .unwrap_err();
        assert!(
            matches!(&error, Error::Io(e) if e.kind() == io::ErrorKind::NotFound),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_symlink_or_a_file_with_another_name_is_not_adopted() {
        let (scratch, store) = store();
        let target = scratch.path().join("target");
        fs::write(&target, b"the bytes").unwrap();
        let permissions = fs::metadata(&target).unwrap().permissions();
        let link = scratch.path().join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&target, &link).unwrap();
        let second_name = scratch.path().join("second-name");
        fs::hard_link(&target, &second_name).unwrap();
        for source in [&link, &second_name, &target, scratch.path()] {
            let error = store.adopt(source).await.unwrap_err();
            assert!(
                matches!(&error, Error::Io(e) if e.kind() == io::ErrorKind::InvalidInput),
                "{}: {error:?}",
                source.display()
            );
        }
        // Nothing was moved or changed.
        assert_eq!(fs::read(&target).unwrap(), b"the bytes");
        assert_eq!(fs::metadata(&target).unwrap().permissions(), permissions);
        assert!(link.is_symlink() && second_name.exists());
        assert_eq!(stored_files(&scratch), Vec::<PathBuf>::new());
    }

    #[tokio::test]
    async fn a_failed_adopt_leaves_the_file_as_it_was() {
        let (scratch, store) = store();
        let source = scratch.path().join("upload");
        fs::write(&source, b"keep my mode").unwrap();
        let permissions = fs::metadata(&source).unwrap().permissions();
        let id = BlobId::of(b"keep my mode");
        let shard = store.inner.shard(&id);
        let Some(unwritable) = Unwritable::new(&shard) else {
            return;
        };
        let error = store.adopt(&source).await.unwrap_err();
        drop(unwritable);
        assert!(
            matches!(&error, Error::Io(e) if e.kind() == io::ErrorKind::PermissionDenied),
            "{error:?}"
        );
        assert_eq!(fs::read(&source).unwrap(), b"keep my mode");
        assert_eq!(fs::metadata(&source).unwrap().permissions(), permissions);
        assert_eq!(stored_files(&scratch), Vec::<PathBuf>::new());
    }

    #[cfg(unix)] // Windows has no second filesystem to count on.
    #[tokio::test]
    async fn a_file_on_another_filesystem_is_adopted_by_copying_it() {
        use std::os::unix::fs::MetadataExt;
        // /dev/shm is a different filesystem from the scratch directory on the machines
        // this runs on; where it is not, there is nothing to provoke.
        let (scratch, store) = store();
        let elsewhere = Path::new("/dev/shm");
        if !elsewhere.is_dir()
            || fs::metadata(elsewhere).unwrap().dev() == fs::metadata(scratch.path()).unwrap().dev()
        {
            eprintln!("no second filesystem to adopt from; skipped");
            return;
        }
        let data = bytes(100_000);
        let source = elsewhere.join(format!("hoard-blob-test-{}", std::process::id()));
        fs::write(&source, &data).unwrap();
        let stored = store.adopt(&source).await;
        let _ = fs::remove_file(&source);
        let stored = stored.unwrap();
        assert_eq!(stored.id, BlobId::of(&data));
        assert!(!source.exists());
        assert_eq!(read_all(&store, &stored.id).await, data);
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
    }

    #[tokio::test]
    async fn a_reader_keeps_its_bytes_when_a_rename_replaces_the_file() {
        // What two writers that both found no blob do to each other: the later rename
        // replaces the earlier file with identical bytes. The test makes it happen,
        // since the race itself cannot be made to.
        let (scratch, store) = store();
        let data = bytes(10_000);
        let id = store_chunks(&store, &data, 1000).await.id;
        let reader = store.read(&id).await.unwrap().unwrap();
        let path = stored_files(&scratch).pop().unwrap();
        let before = file_id(&path);
        let replacement = scratch.path().join("blobs/tmp/replacement");
        fs::write(&replacement, &data).unwrap();
        fs::rename(&replacement, &path).unwrap();
        assert_ne!(file_id(&path), before);
        let mut out = Vec::new();
        reader
            .range(0..10_000)
            .await
            .unwrap()
            .read_to_end(&mut out)
            .await
            .unwrap();
        assert_eq!(out, data);
        assert_eq!(read_all(&store, &id).await, data);
    }

    #[tokio::test]
    async fn a_writer_dropped_while_it_is_created_leaves_nothing() {
        // `writer` never awaits, so there is no moment to drop it between creating the
        // staging file and owning it.
        let (scratch, store) = store();
        let writer = store.writer();
        assert!(futures_never_pending(writer).is_ok());
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
    }

    /// Runs a future that must finish without waiting, and drops what it made.
    fn futures_never_pending<T>(future: impl std::future::Future<Output = T>) -> Result<(), ()> {
        let mut future = std::pin::pin!(future);
        let mut cx = Context::from_waker(std::task::Waker::noop());
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(_) => Ok(()),
            Poll::Pending => Err(()),
        }
    }

    // Holding

    fn held_files(scratch: &Scratch) -> Vec<PathBuf> {
        files(&scratch.path().join("blobs").join("held"))
    }

    #[test]
    fn opening_makes_the_holding_folder_for_this_user_only() {
        let (scratch, _store) = store();
        let held = scratch.path().join("blobs/held");
        assert!(held.is_dir());
        assert_mode(&held, 0o700);
    }

    #[tokio::test]
    async fn a_held_blob_does_not_read_and_reads_again_once_put_back() {
        let (scratch, store) = store();
        let data = bytes(5000);
        let id = store_chunks(&store, &data, 1000).await.id;
        let removal = store.removal().await;
        assert!(store.hold(&id, &removal).await.unwrap());
        assert!(store.read(&id).await.unwrap().is_none());
        assert_eq!(store.local_path(&id), None);
        assert_eq!(stored_files(&scratch), Vec::<PathBuf>::new());
        let held = held_files(&scratch);
        assert_eq!(held, vec![store.held_path(&id)]);
        assert!(held[0].ends_with(format!("blobs/held/{}", id.hex())));
        assert_eq!(fs::read(&held[0]).unwrap(), data);

        assert!(store.put_back(&id, &removal).await.unwrap());
        drop(removal);
        assert_eq!(read_all(&store, &id).await, data);
        assert_eq!(held_files(&scratch), Vec::<PathBuf>::new());
    }

    #[tokio::test]
    async fn holding_or_putting_back_what_is_not_there_says_so() {
        let (_scratch, store) = store();
        let removal = store.removal().await;
        let never = BlobId::of(b"never stored");
        assert!(!store.hold(&never, &removal).await.unwrap());
        assert!(!store.put_back(&never, &removal).await.unwrap());
        assert!(!store.expire_held(&never, &removal).await.unwrap());
    }

    #[tokio::test]
    async fn holding_stamps_the_file_with_the_moment_of_the_move() {
        let (_scratch, store) = store();
        let id = store_chunks(&store, b"stamped", 7).await.id;
        // An old file, as a blob stored long ago is.
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(90 * 24 * 60 * 60);
        platform::open_to_sync(&store.local_path(&id).unwrap())
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        let before = std::time::SystemTime::now() - Duration::from_secs(1);
        let removal = store.removal().await;
        assert!(store.hold(&id, &removal).await.unwrap());
        let held = store.held().await.unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].0, id);
        assert!(held[0].1 >= before, "{:?} is before {before:?}", held[0].1);
    }

    #[tokio::test]
    async fn the_held_blobs_are_listed_with_their_times_and_a_stray_name_is_skipped() {
        let (scratch, store) = store();
        let removal = store.removal().await;
        let mut ids = Vec::new();
        for n in 0..3u32 {
            let id = store_chunks(&store, &n.to_le_bytes(), 4).await.id;
            assert!(store.hold(&id, &removal).await.unwrap());
            ids.push(id);
        }
        fs::write(scratch.path().join("blobs/held/not-a-blob"), b"x").unwrap();
        let mut listed: Vec<BlobId> = store
            .held()
            .await
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        listed.sort();
        ids.sort();
        assert_eq!(listed, ids);
    }

    #[tokio::test]
    async fn expiring_deletes_the_held_file() {
        let (scratch, store) = store();
        let id = store_chunks(&store, b"expiring", 8).await.id;
        let removal = store.removal().await;
        store.hold(&id, &removal).await.unwrap();
        assert!(store.expire_held(&id, &removal).await.unwrap());
        assert_eq!(held_files(&scratch), Vec::<PathBuf>::new());
        assert!(!store.put_back(&id, &removal).await.unwrap());
        assert!(store.held().await.unwrap().is_empty());
    }

    #[test]
    fn opening_again_keeps_what_is_held() {
        let (scratch, first) = store();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let id = rt.block_on(async {
            let id = store_chunks(&first, b"held across a restart", 7).await.id;
            first.hold(&id, &first.removal().await).await.unwrap();
            id
        });
        drop(first);
        let second = BlobStore::open(scratch.path()).unwrap();
        let held = rt.block_on(second.held()).unwrap();
        assert_eq!(held.iter().map(|(id, _)| *id).collect::<Vec<_>>(), vec![id]);
        assert!(rt.block_on(second.read(&id)).unwrap().is_none());
    }

    #[tokio::test]
    async fn a_failure_injected_into_holding_leaves_the_blob_stored() {
        let (_scratch, store) = store();
        let id = store_chunks(&store, b"stays", 5).await.id;
        let removal = store.removal().await;
        store.fail_next_hold();
        assert!(store.hold(&id, &removal).await.is_err());
        assert!(store.local_path(&id).is_some());
        // Once only.
        assert!(store.hold(&id, &removal).await.unwrap());
    }

    #[tokio::test]
    #[should_panic(expected = "a removal is held on the store it removes from")]
    async fn a_removal_of_another_store_is_refused() {
        let (_other_scratch, other) = store();
        let (_scratch, store) = store();
        let foreign = other.removal().await;
        let _ = store.hold(&BlobId::of(b"x"), &foreign).await;
    }

    #[tokio::test]
    #[should_panic(expected = "a removal is held on the store it removes from")]
    async fn removing_under_a_removal_of_another_store_is_refused() {
        let (_other_scratch, other) = store();
        let (_scratch, store) = store();
        let foreign = other.removal().await;
        let _ = store.remove(&BlobId::of(b"x"), &foreign).await;
    }

    #[tokio::test]
    async fn a_failure_injected_into_putting_back_leaves_the_blob_held() {
        let (_scratch, store) = store();
        let id = store_chunks(&store, b"stays held", 10).await.id;
        let removal = store.removal().await;
        store.hold(&id, &removal).await.unwrap();
        store.fail_next_put_back();
        assert!(store.put_back(&id, &removal).await.is_err());
        assert!(store.held_path(&id).is_file());
        assert!(store.local_path(&id).is_none());
        // Once only.
        assert!(store.put_back(&id, &removal).await.unwrap());
    }

    #[tokio::test]
    async fn a_folder_in_held_is_not_listed_as_a_held_blob() {
        let (scratch, store) = store();
        let named = BlobId::of(b"a folder's name");
        fs::create_dir(scratch.path().join("blobs/held").join(named.hex())).unwrap();
        assert!(store.held().await.unwrap().is_empty());
    }

    #[test]
    fn opening_removes_a_folder_left_in_tmp() {
        let (scratch, store) = store();
        drop(store);
        let leftover = scratch.path().join("blobs/tmp/odd");
        fs::create_dir_all(leftover.join("inside")).unwrap();
        fs::write(leftover.join("inside/file"), b"x").unwrap();
        BlobStore::open(scratch.path()).unwrap();
        assert_eq!(
            fs::read_dir(scratch.path().join("blobs/tmp"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn a_file_on_another_filesystem_is_copied_in_and_the_source_removed() {
        // The copy is what `adopt` falls back on when a rename crosses filesystems, which
        // a test cannot rely on having a second filesystem to provoke.
        let (scratch, store) = store();
        let data = bytes(200_000);
        let source = scratch.path().join("elsewhere");
        fs::write(&source, &data).unwrap();
        let stored = store.inner.adopt_by_copy(&source).unwrap();
        assert_eq!(stored.id, BlobId::of(&data));
        assert_eq!(stored.size, 200_000);
        assert!(!source.exists());
        let files = stored_files(&scratch);
        assert_eq!(files.len(), 1);
        assert_eq!(fs::read(&files[0]).unwrap(), data);
        assert_mode(&files[0], 0o400);
        assert_eq!(temp_files(&scratch), Vec::<PathBuf>::new());
    }
}
