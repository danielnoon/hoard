//! Thumbnails: AVIF pictures of 256 and 512 px kept as files named by the blob they came
//! from, and the `thumbnails` job that makes them (docs/design/server.md#derivatives).
//!
//! There is no table: a file that exists is a thumbnail made. Duplicates share them.

mod decode;
mod make;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use hoard_api::ItemId;
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use tokio::task::JoinError;

use crate::blobs::BlobId;
use crate::events::Notice;
use crate::items;
use crate::jobs::{Context, Failure, Job, Outcome};
use crate::platform;
use crate::probe::SEES_ALL;

/// The derivatives directory inside the library directory.
const DERIVATIVES_DIR: &str = "derivatives";
const THUMBNAILS_DIR: &str = "thumbnails";
/// Where writes are staged, beside `thumbnails/` so a move into place stays on one
/// filesystem.
const TMP_DIR: &str = "tmp";

/// A thumbnail's size: the length of its long edge, at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Large,
}

impl Size {
    pub const ALL: [Size; 2] = [Size::Small, Size::Large];

    /// The long edge in pixels.
    pub fn pixels(self) -> u32 {
        match self {
            Size::Small => 256,
            Size::Large => 512,
        }
    }
}

/// The thumbnails of one library. Cheap to clone; every clone is the same store.
#[derive(Clone, Debug)]
pub struct Thumbnails {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// `<library>/derivatives`.
    root: PathBuf,
    next_temp: AtomicU64,
}

impl Thumbnails {
    /// Opens the store in the library directory `library`, making its folders and
    /// removing what an earlier run left half-written. The library's lock must be held,
    /// which is what makes the second safe.
    pub fn open(library: &Path) -> io::Result<Thumbnails> {
        let root = library.join(DERIVATIVES_DIR);
        let temp = root.join(TMP_DIR);
        platform::private_dir(&temp)?;
        let thumbnails = root.join(THUMBNAILS_DIR);
        for shard in 0..=255u8 {
            platform::private_dir(&thumbnails.join(format!("{shard:02x}")))?;
        }
        for entry in fs::read_dir(&temp)? {
            let path = entry?.path();
            if path.is_dir() {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
        }
        Ok(Thumbnails {
            inner: Arc::new(Inner {
                root,
                next_temp: AtomicU64::new(0),
            }),
        })
    }

    fn file(&self, blob: &BlobId, size: Size) -> PathBuf {
        let hex = blob.hex();
        self.inner
            .root
            .join(THUMBNAILS_DIR)
            .join(&hex[..2])
            .join(format!("{hex}-{}.avif", size.pixels()))
    }

    /// The thumbnail of `blob` at `size`, when it has been made. The caller only reads it.
    pub fn path(&self, blob: &BlobId, size: Size) -> Option<PathBuf> {
        let path = self.file(blob, size);
        path.is_file().then_some(path)
    }

    /// Stores `bytes` as the thumbnail of `blob` at `size`: written to a staging file,
    /// then moved into place. Not synced: a thumbnail lost is made again.
    pub fn write(&self, blob: &BlobId, size: Size, bytes: &[u8]) -> io::Result<()> {
        let n = self.inner.next_temp.fetch_add(1, Ordering::Relaxed);
        let temp = self.inner.root.join(TMP_DIR).join(n.to_string());
        let written = fs::File::create(&temp).and_then(|mut file| file.write_all(bytes));
        match written.and_then(|()| fs::rename(&temp, self.file(blob, size))) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = fs::remove_file(&temp);
                Err(error)
            }
        }
    }

    /// A path to stage a file at in `derivatives/tmp/`, which opening the library empties,
    /// named `name`, which no thumbnail's staging takes (those are numbers).
    pub fn staging(&self, name: &str) -> PathBuf {
        self.inner.root.join(TMP_DIR).join(name)
    }

    /// Removes both thumbnails of `blob`; one that is not there is fine.
    pub fn remove(&self, blob: &BlobId) -> io::Result<()> {
        for size in Size::ALL {
            match fs::remove_file(self.file(blob, size)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// The blobs with at least one thumbnail in folder `folder`, each once. A name that is
    /// no thumbnail of that folder is skipped, and logged.
    pub fn list(&self, folder: u8) -> io::Result<Vec<BlobId>> {
        let prefix = format!("{folder:02x}");
        let dir = self.inner.root.join(THUMBNAILS_DIR).join(&prefix);
        let mut blobs = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let name = entry?.file_name();
            let blob = name
                .to_str()
                .filter(|name| name.starts_with(&prefix))
                .and_then(|name| {
                    Size::ALL
                        .iter()
                        .find_map(|size| name.strip_suffix(&format!("-{}.avif", size.pixels())))
                })
                .and_then(|hex| format!("b3:{hex}").parse::<BlobId>().ok());
            match blob {
                Some(blob) => blobs.push(blob),
                None => tracing::warn!(
                    "{} is not a thumbnail and is left alone",
                    dir.join(&name).display()
                ),
            }
        }
        blobs.sort();
        blobs.dedup();
        Ok(blobs)
    }
}

/// The job: make the thumbnails of every page of one item, each from its default version,
/// or from its original when the default version has no picture. Named apart from the
/// store, which the plan and the design call `Thumbnails` too.
/// `device` is the one that committed the item or added the page, which the notices name.
#[derive(Debug, Serialize, Deserialize)]
pub struct MakeThumbnails {
    pub item: ItemId,
    #[serde(default)]
    pub device: Option<i64>,
    /// The page added to an item that exists, pending, whose thumbnails alone it makes;
    /// `None` for the item's own pages, the pending ones left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<i64>,
}

impl Job for MakeThumbnails {
    const KIND: &'static str = "thumbnails";
    const CONCURRENCY: usize = 2;

    /// The item's announcement, or the added page's, is this, however this job ended: the
    /// run itself publishes nothing.
    fn ended(&self, tx: &Transaction<'_>, _: Outcome) -> Result<Vec<Notice>, crate::db::Error> {
        items::ready::settle(tx, self.item, self.device)
    }

    async fn run(self, context: Context) -> Result<(), Failure> {
        let (item, added) = (self.item, self.added);
        let Some(pages) = pages_of(&context, item, added).await? else {
            // Deleted since: nothing to make.
            return Ok(());
        };
        // The first failure, and whether any page's is worth retrying.
        let mut first: Option<Failure> = None;
        let mut retry = false;
        for page in &pages {
            if context.is_stopping() {
                return Err(Failure::stopped());
            }
            let Err(failure) = page_thumbnails(&context, page).await else {
                continue;
            };
            if failure.is_stopped() {
                return Err(failure);
            }
            let Err(failure) = unless_gone(&context, item, added, failure).await else {
                return Ok(());
            };
            retry |= !failure.is_permanent();
            first.get_or_insert(failure);
        }
        match first {
            None => Ok(()),
            Some(failure) if retry => Err(Failure::retry(failure)),
            Some(failure) => Err(failure),
        }
    }
}

/// The pages to make thumbnails of: the one `added`, or the item's own. `None` when the page
/// or the item is gone.
async fn pages_of(
    context: &Context,
    item: ItemId,
    added: Option<i64>,
) -> Result<Option<Vec<items::Page>>, Failure> {
    Ok(context
        .database()
        .read(move |connection| match added {
            Some(page) => Ok(items::find_page(connection, item, page)?.map(|page| vec![page])),
            None => Ok::<_, crate::db::Error>(
                items::find(connection, item, SEES_ALL)?.map(|item| item.pages),
            ),
        })
        .await?)
}

/// Makes the thumbnails of one page that are missing.
async fn page_thumbnails(context: &Context, page: &items::Page) -> Result<(), Failure> {
    // The default version comes first, and an original last.
    let Some(version) = page.versions.first() else {
        return Ok(());
    };
    let original = page
        .versions
        .iter()
        .find(|version| version.original)
        .map(|version| version.blob);
    let blob = version.blob;
    let store = context.thumbnails().clone();
    if Size::ALL
        .iter()
        .all(|size| store.path(&blob, *size).is_some())
    {
        return Ok(());
    }
    // A purge may have taken the item, and its file, since it was read.
    let Some(path) = context.blobs().local_path(&blob) else {
        return Err(Failure::permanent(format!("the blob {blob} is not stored")));
    };
    let mut decoded = decode::decode(&path, decode::FFMPEG).await;
    // A conversion that carries no picture, such as an Opus, gets its original's
    // cover art.
    if let (Ok(None), Some(original)) = (&decoded, original)
        && let Some(path) = context.blobs().local_path(&original)
    {
        decoded = decode::decode(&path, decode::FFMPEG).await;
    }
    let Some(picture) = decoded? else {
        return Ok(());
    };

    let stopping = context.clone();
    tokio::task::spawn_blocking(move || {
        let prepared = make::Prepared::new(picture).map_err(Failure::permanent)?;
        for size in Size::ALL {
            if stopping.is_stopping() {
                return Err(Failure::stopped());
            }
            let bytes = prepared.encode(size).map_err(Failure::permanent)?;
            store
                .write(&blob, size, &bytes)
                .map_err(|error| Failure::retry(format!("could not write a thumbnail: {error}")))?;
        }
        Ok(())
    })
    .await
    .map_err(join_failure)?
}

/// Why a blocking step of one page did not answer. A panic is that page's failure, worth
/// retrying, so that the later pages are still made; anything else is the runtime ending.
fn join_failure(error: JoinError) -> Failure {
    if error.is_panic() {
        Failure::retry(format!("making a thumbnail: {error}"))
    } else {
        Failure::stopped()
    }
}

/// `failure`, unless the item, or the page `added`, is gone: an item purged while its
/// thumbnails were being made has none to make, which is success.
async fn unless_gone(
    context: &Context,
    item: ItemId,
    added: Option<i64>,
    failure: Failure,
) -> Result<(), Failure> {
    let there = context
        .database()
        .read(move |connection| match added {
            Some(page) => connection
                .prepare_cached("SELECT 1 FROM pages WHERE id = ?1 AND item_id = ?2")?
                .exists((page, item.as_bytes().as_slice())),
            None => Ok(items::state(connection, item, SEES_ALL)?.is_some()),
        })
        .await?;
    if there { Err(failure) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::{Scratch, assert_mode};

    #[test]
    fn opening_makes_the_folders_for_this_user_only() {
        let scratch = Scratch::new();
        Thumbnails::open(scratch.path()).unwrap();
        let root = scratch.path().join("derivatives");
        assert_mode(&root.join("tmp"), 0o700);
        assert_mode(&root.join("thumbnails"), 0o700);
        assert_eq!(fs::read_dir(root.join("thumbnails")).unwrap().count(), 256);
        assert_mode(&root.join("thumbnails/ff"), 0o700);
    }

    #[test]
    fn a_thumbnail_is_found_by_its_blob_and_size_once_written() {
        let scratch = Scratch::new();
        let store = Thumbnails::open(scratch.path()).unwrap();
        let blob = BlobId::of(b"a picture");
        assert_eq!(store.path(&blob, Size::Small), None);
        store.write(&blob, Size::Small, b"small").unwrap();
        let path = store.path(&blob, Size::Small).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"small");
        let hex = blob.hex();
        assert!(path.ends_with(format!("thumbnails/{}/{hex}-256.avif", &hex[..2])));
        assert_eq!(store.path(&blob, Size::Large), None);
        store.write(&blob, Size::Large, b"large").unwrap();
        assert!(
            store
                .path(&blob, Size::Large)
                .unwrap()
                .ends_with(format!("{hex}-512.avif"))
        );
        assert_eq!(
            fs::read_dir(scratch.path().join("derivatives/tmp"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn removing_takes_both_sizes_and_an_absent_one_is_fine() {
        let scratch = Scratch::new();
        let store = Thumbnails::open(scratch.path()).unwrap();
        let (gone, kept) = (BlobId::of(b"gone"), BlobId::of(b"kept"));
        for size in Size::ALL {
            store.write(&gone, size, b"x").unwrap();
            store.write(&kept, size, b"x").unwrap();
        }
        store.remove(&gone).unwrap();
        for size in Size::ALL {
            assert_eq!(store.path(&gone, size), None);
            assert!(store.path(&kept, size).is_some());
        }
        store.remove(&gone).unwrap();
        let half = BlobId::of(b"half");
        store.write(&half, Size::Large, b"x").unwrap();
        store.remove(&half).unwrap();
        assert_eq!(store.path(&half, Size::Large), None);
    }

    #[test]
    fn listing_a_folder_gives_each_blob_with_a_thumbnail_once() {
        let scratch = Scratch::new();
        let store = Thumbnails::open(scratch.path()).unwrap();
        let blobs: Vec<BlobId> = (0..40u32).map(|n| BlobId::of(&n.to_le_bytes())).collect();
        let first = blobs[0];
        let folder = u8::from_str_radix(&first.hex()[..2], 16).unwrap();
        let mut expected = Vec::new();
        for (n, blob) in blobs.iter().enumerate() {
            store.write(blob, Size::Small, b"x").unwrap();
            if n % 2 == 0 {
                store.write(blob, Size::Large, b"x").unwrap();
            }
            if blob.hex()[..2] == first.hex()[..2] {
                expected.push(*blob);
            }
        }
        let shard = scratch
            .path()
            .join("derivatives/thumbnails")
            .join(&first.hex()[..2]);
        fs::write(shard.join("stray.avif"), b"x").unwrap();
        expected.sort();
        let mut listed = store.list(folder).unwrap();
        listed.sort();
        assert_eq!(listed, expected);
    }

    #[test]
    fn a_name_that_is_not_a_thumbnail_is_skipped_and_logged() {
        /// A writer for the log that the test reads back.
        #[derive(Clone, Default)]
        struct Log(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl Write for Log {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let scratch = Scratch::new();
        let store = Thumbnails::open(scratch.path()).unwrap();
        let blob = BlobId::of(b"a picture");
        store.write(&blob, Size::Small, b"x").unwrap();
        let shard = scratch
            .path()
            .join("derivatives/thumbnails")
            .join(&blob.hex()[..2]);
        fs::write(shard.join("stray.avif"), b"x").unwrap();
        let folder = u8::from_str_radix(&blob.hex()[..2], 16).unwrap();

        let log = Log::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer({
                let log = log.clone();
                move || log.clone()
            })
            .with_ansi(false)
            .finish();
        let listed = tracing::subscriber::with_default(subscriber, || store.list(folder));
        assert_eq!(listed.unwrap(), vec![blob]);
        let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        let warnings: Vec<&str> = log.lines().filter(|line| line.contains("WARN")).collect();
        assert_eq!(warnings.len(), 1, "{log}");
        assert!(warnings[0].contains("stray.avif"), "{log}");
    }

    /// A library with one item whose pages hold `blobs`, none of them stored, and a job
    /// context.
    async fn item_of(blobs: &[BlobId]) -> (Scratch, crate::db::Database, ItemId, Context) {
        let scratch = Scratch::new();
        let database = crate::db::Database::open(&scratch.path().join(crate::db::FILE)).unwrap();
        let pages = blobs
            .iter()
            .map(|&id| items::NewVersion {
                blob: crate::blobs::Stored { id, size: 12 },
                file_name: None,
                media_type: None,
                kind: hoard_api::Kind::Image,
            })
            .collect();
        let item = database
            .write(move |tx| {
                items::create(
                    tx,
                    &items::NewItem {
                        pages,
                        attachments: vec![],
                    },
                    1,
                )
            })
            .await
            .unwrap();
        let (context, _events, _stop) = Context::for_test(
            database.clone(),
            crate::blobs::BlobStore::open(scratch.path()).unwrap(),
            Thumbnails::open(scratch.path()).unwrap(),
            crate::events::Events::new(),
        );
        (scratch, database, item, context)
    }

    /// A library with one item whose only page's blob is not stored, and a job context.
    async fn item_without_its_file() -> (Scratch, crate::db::Database, ItemId, Context) {
        item_of(&[BlobId::of(b"never stored")]).await
    }

    /// A PNG of one pixel in the blob store of `context`.
    async fn stored_picture(context: &Context) -> BlobId {
        let mut bytes = Vec::new();
        image::RgbImage::new(1, 1)
            .write_to(&mut io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        let mut writer = context.blobs().writer().await.unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut writer, &bytes)
            .await
            .unwrap();
        writer.finish().await.unwrap().id
    }

    /// A job over two pages: the first's blob not stored, the second's a picture.
    async fn first_page_missing() -> (Scratch, ItemId, Context, BlobId) {
        let missing = BlobId::of(b"never stored");
        let (scratch, database, item, context) = item_of(&[missing]).await;
        let picture = stored_picture(&context).await;
        database
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO blobs (id, size) VALUES (?1, 1)",
                    [picture.to_string()],
                )?;
                tx.execute(
                    "INSERT INTO pages (item_id, position) VALUES (?1, 1)",
                    [item.as_bytes().as_slice()],
                )?;
                tx.execute(
                    "INSERT INTO versions (page_id, blob_id, is_default, kind, added_at) \
                     VALUES (?1, ?2, 1, 'image', 1)",
                    rusqlite::params![tx.last_insert_rowid(), picture.to_string()],
                )
            })
            .await
            .unwrap();
        (scratch, item, context, picture)
    }

    #[tokio::test]
    async fn a_page_that_fails_does_not_keep_a_later_page_from_its_thumbnails() {
        let (_scratch, item, context, picture) = first_page_missing().await;
        let store = context.thumbnails().clone();
        let failure = MakeThumbnails {
            item,
            device: None,
            added: None,
        }
        .run(context)
        .await
        .unwrap_err();
        for size in Size::ALL {
            assert!(store.path(&picture, size).is_some(), "{size:?}");
        }
        assert!(failure.is_permanent(), "{failure}");
    }

    #[tokio::test]
    async fn one_failure_worth_retrying_makes_the_job_worth_retrying() {
        let (scratch, item, context, picture) = first_page_missing().await;
        // The second page's thumbnail cannot be written.
        fs::remove_dir(
            scratch
                .path()
                .join("derivatives/thumbnails")
                .join(&picture.hex()[..2]),
        )
        .unwrap();
        let failure = MakeThumbnails {
            item,
            device: None,
            added: None,
        }
        .run(context)
        .await
        .unwrap_err();
        assert!(!failure.is_permanent(), "{failure}");
        // The first failure's message is the one kept.
        assert!(failure.to_string().contains("is not stored"), "{failure}");
    }

    #[tokio::test]
    async fn a_panic_in_a_blocking_step_is_a_failure_worth_retrying() {
        let error = tokio::task::spawn_blocking(|| panic!("a broken picture"))
            .await
            .unwrap_err();
        let failure = join_failure(error);
        assert!(
            !failure.is_permanent() && !failure.is_stopped(),
            "{failure}"
        );
        assert!(
            failure.to_string().contains("a broken picture"),
            "{failure}"
        );
    }

    #[tokio::test]
    async fn an_item_whose_file_is_not_stored_fails_for_good() {
        let (_scratch, _database, item, context) = item_without_its_file().await;
        let failure = MakeThumbnails {
            item,
            device: None,
            added: None,
        }
        .run(context)
        .await
        .unwrap_err();
        assert!(failure.is_permanent(), "{failure}");
    }

    #[tokio::test]
    async fn a_failure_on_an_item_purged_meanwhile_is_success() {
        let (_scratch, database, item, context) = item_without_its_file().await;
        let failure = || Failure::permanent("the blob is not stored");
        let kept = unless_gone(&context, item, None, failure())
            .await
            .unwrap_err();
        assert!(kept.is_permanent(), "{kept}");
        // Purged under the job.
        database
            .write(move |tx| {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1",
                    [item.as_bytes().as_slice()],
                )
            })
            .await
            .unwrap();
        unless_gone(&context, item, None, failure()).await.unwrap();
    }

    #[tokio::test]
    async fn a_failure_on_an_added_page_refused_meanwhile_is_success() {
        let (_scratch, database, item, context) = item_without_its_file().await;
        let failure = || Failure::permanent("the blob is not stored");
        let page = database
            .read(|connection| connection.query_row("SELECT id FROM pages", [], |row| row.get(0)))
            .await
            .unwrap();
        unless_gone(&context, item, Some(page), failure())
            .await
            .unwrap_err();
        // The item is there, without the page.
        unless_gone(&context, item, Some(page + 1), failure())
            .await
            .unwrap();
    }

    #[test]
    fn opening_removes_a_stale_temporary_file_and_keeps_the_thumbnails() {
        let scratch = Scratch::new();
        let store = Thumbnails::open(scratch.path()).unwrap();
        let blob = BlobId::of(b"kept");
        store.write(&blob, Size::Small, b"x").unwrap();
        let stale = scratch.path().join("derivatives/tmp/7");
        fs::write(&stale, b"half").unwrap();
        let store = Thumbnails::open(scratch.path()).unwrap();
        assert!(!stale.exists());
        assert!(store.path(&blob, Size::Small).is_some());
    }
}
