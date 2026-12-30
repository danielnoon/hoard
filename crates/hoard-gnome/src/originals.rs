//! An item's files, fetched into the app's cache for Copy and Open in Another App: the
//! one Hoard shows and, for a converted item, the original it keeps beside it
//! (docs/design/gnome-screens.md, The tile's menu).
//!
//! The shown file is kept at `<user cache dir>/hoard/originals/<item id>/<file name>`
//! and the original at `<item id>/original/<file name>`, streamed to disk on the core's
//! runtime and never whole in memory, under a temporary name that is renamed once the
//! body is complete. Each file is fetched once a session: a second ask finds it there,
//! and an ask made while it is fetched shares that fetch. The
//! directory is removed when Hoard quits and when it starts, in case a crash left one.
//!
//! The rules of the path and of what is already fetched, and the stream to disk, have no
//! widgets and are tested; [`Originals`] is the part the window owns.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_channel::oneshot;
use gtk::glib;
use hoard_core::api::REQUEST_TIMEOUT;
use hoard_core::http::{Body, HttpClient, HttpError, HttpRequest, StreamTimeouts};
use hoard_core::viewer::{ViewerFile, ViewerOriginal};

use crate::grid::thumbnails::Thumbnails;
use crate::profile::Profile;
use crate::strings;

/// The longest a file's name may be, in bytes, to be kept as it is: Linux's limit is 255
/// for a name, and the temporary one adds [`PART`] and a number.
const LONGEST_NAME: usize = 240;

/// The longest extension kept when a long name is shortened.
const LONGEST_EXTENSION: usize = 32;

/// What the temporary name of a file being fetched starts its ending with.
const PART: &str = ".part-";

/// Where the originals are kept: under the user's cache directory.
pub fn root() -> PathBuf {
    root_for(Profile::current())
}

/// [`root`] for `profile`.
fn root_for(profile: Profile) -> PathBuf {
    glib::user_cache_dir()
        .join(profile.folder())
        .join("originals")
}

/// Removes every original kept. Nothing is left to remove at a clean start.
pub fn clear(root: &Path) {
    if let Err(error) = std::fs::remove_dir_all(root)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("hoard-gnome: could not remove the originals: {error}");
    }
}

/// What the cache is renamed to, by the process, to be removed off the main thread.
const OLD: &str = "originals-old-";

/// Clears the originals at the start without the main thread waiting for the disk: the
/// directory is renamed away at once, so that nothing fetched afterwards is in its way,
/// and removed, and any left by a crash, on a thread.
pub fn clear_in_background(root: &Path) {
    let Some(parent) = root.parent().map(Path::to_owned) else {
        return;
    };
    let mine = parent.join(format!("{OLD}{}", std::process::id()));
    match std::fs::rename(root, &mine) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            eprintln!("hoard-gnome: could not set the originals aside: {error}");
            clear(root);
        }
    }
    std::thread::spawn(move || {
        for entry in std::fs::read_dir(&parent).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(OLD) {
                clear(&entry.path());
            }
        }
    });
}

/// The usual extension of a media type, where the table knows it.
pub fn extension_of(media_type: &str) -> Option<&'static str> {
    let media_type = media_type.split(';').next()?.trim().to_ascii_lowercase();
    Some(match media_type.as_str() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/avif" => "avif",
        "image/heic" => "heic",
        "image/heif" | "image/heif-sequence" => "heif",
        "image/apng" => "png",
        "image/tiff" => "tiff",
        "image/bmp" => "bmp",
        "image/jxl" => "jxl",
        "image/jp2" => "jp2",
        "image/vnd.adobe.photoshop" => "psd",
        "image/qoi" => "qoi",
        "image/x-exr" => "exr",
        "image/x-portable-bitmap" => "pbm",
        "image/x-portable-graymap" => "pgm",
        "image/x-portable-pixmap" => "ppm",
        "image/x-portable-arbitrarymap" => "pam",
        "image/vnd.microsoft.icon" => "ico",
        "image/svg+xml" => "svg",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/quicktime" => "mov",
        "video/3gpp" => "3gp",
        "video/3gpp2" => "3g2",
        "video/ogg" => "ogv",
        "video/x-msvideo" => "avi",
        "video/x-flv" => "flv",
        "video/mp2t" => "ts",
        "video/mpeg" => "mpg",
        "video/x-ms-wmv" => "wmv",
        "audio/mpeg" => "mp3",
        "audio/ogg" | "application/ogg" => "ogg",
        "audio/opus" => "opus",
        "audio/flac" => "flac",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/mp4" => "m4a",
        "audio/x-ms-wma" => "wma",
        "audio/aiff" => "aiff",
        "audio/aac" => "aac",
        "audio/ac3" => "ac3",
        "audio/eac3" => "eac3",
        "audio/vnd.dts" => "dts",
        "audio/x-wavpack" => "wv",
        "audio/x-ape" => "ape",
        "audio/x-tak" => "tak",
        "audio/x-tta" => "tta",
        "audio/x-caf" => "caf",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "text/plain" => "txt",
        _ => return None,
    })
}

/// The part of `name` after its last separator, without NULs and spaces at its ends;
/// none when nothing, `.` or `..` is left.
fn last_part(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name: String = name.chars().filter(|c| *c != '\0').collect();
    let name = name.trim();
    (!matches!(name, "" | "." | "..")).then(|| name.to_owned())
}

/// `name` cut to `LONGEST_NAME` bytes: its stem is shortened, so that its extension stays.
fn shortened(name: &str) -> String {
    if name.len() <= LONGEST_NAME {
        return name.to_owned();
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension))
            if !stem.is_empty()
                && !extension.is_empty()
                && extension.len() <= LONGEST_EXTENSION =>
        {
            (stem, &name[stem.len()..])
        }
        _ => (name, ""),
    };
    let mut end = LONGEST_NAME - extension.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{extension}", &stem[..end])
}

/// `name` made safe for a path: no separator, not empty, not `.` or `..`, and not too long
/// for the file system, a long one keeping its extension. With none, the item's `id`, and
/// the extension of its `media_type` where that is known.
pub fn safe_name(name: Option<&str>, id: &str, media_type: Option<&str>) -> String {
    if let Some(name) = name.and_then(last_part) {
        return shortened(&name);
    }
    let id = last_part(id).unwrap_or_else(|| "item".to_owned());
    match media_type.and_then(extension_of) {
        Some(extension) => shortened(&format!("{id}.{extension}")),
        None => shortened(&id),
    }
}

/// Which of an item's two files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    /// The file Hoard shows.
    Shown,
    /// The file as it was added, kept beside its conversion.
    Original,
}

/// What fetching needs of a file: a [`ViewerFile`] or a [`ViewerOriginal`].
pub struct Source<'a> {
    pub request: &'a HttpRequest,
    pub file_name: Option<&'a str>,
    pub media_type: Option<&'a str>,
    /// In bytes.
    pub size: u64,
}

impl<'a> From<&'a ViewerFile> for Source<'a> {
    fn from(file: &'a ViewerFile) -> Self {
        Source {
            request: &file.request,
            file_name: file.file_name.as_deref(),
            media_type: file.media_type.as_deref(),
            size: file.size,
        }
    }
}

impl<'a> From<&'a ViewerOriginal> for Source<'a> {
    fn from(file: &'a ViewerOriginal) -> Self {
        Source {
            request: &file.request,
            file_name: file.file_name.as_deref(),
            media_type: file.media_type.as_deref(),
            size: file.size,
        }
    }
}

/// The path of the file `which` of item `id` whose name is `name`.
pub fn cache_path(
    root: &Path,
    id: &str,
    which: Which,
    name: Option<&str>,
    media_type: Option<&str>,
) -> PathBuf {
    let mut dir = root.join(safe_name(None, id, None));
    if which == Which::Original {
        dir.push("original");
    }
    dir.join(safe_name(name, id, media_type))
}

/// Whether the original at `path` is already fetched: a complete file is there, since a
/// partial one has a temporary name.
pub fn fetched(path: &Path) -> bool {
    path.is_file()
}

/// The temporary name `path` is fetched under: one of its own to each fetch, so that the
/// late cleanup of a fetch that was cancelled cannot remove the file of the next.
fn part_path(path: &Path, number: u64) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!("{PART}{number}"));
    PathBuf::from(name)
}

/// The name the toast of a slow fetch gives the file: its own, else "File".
pub fn toast_name(name: Option<&str>) -> &str {
    name.filter(|name| !name.trim().is_empty())
        .unwrap_or(strings::viewer_kind_file())
}

/// Why a file was not fetched.
#[derive(Debug)]
pub enum FetchError {
    Http(HttpError),
    /// The server answered something but the file.
    Status(u16),
    Io(std::io::Error),
    /// The body had other than the length the item's file has.
    Size {
        expected: u64,
        got: u64,
    },
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Http(error) => write!(f, "{error}"),
            FetchError::Status(status) => write!(f, "the server answered {status}"),
            FetchError::Io(error) => write!(f, "{error}"),
            FetchError::Size { expected, got } => {
                write!(f, "the file has {expected} bytes and {got} came")
            }
        }
    }
}

/// Removes the temporary file when dropped, unless it was renamed: a fetch that fails,
/// or is cancelled by its future being dropped, leaves no file behind.
struct Partial<'a> {
    path: &'a Path,
    kept: bool,
}

impl Drop for Partial<'_> {
    fn drop(&mut self) {
        if !self.kept {
            let _ = std::fs::remove_file(self.path);
        }
    }
}

/// What the disk's thread runs: a job on the file it holds, and where to say how it went.
type Job = (
    Box<dyn FnOnce(&mut Option<std::fs::File>) -> std::io::Result<()> + Send>,
    oneshot::Sender<std::io::Result<()>>,
);

/// A thread of its own for one fetch's writes, so that neither the main thread nor a
/// worker of the core's runtime waits for the disk. It holds the file, and ends when this
/// is dropped: it runs the jobs already sent, closes the file, and removes the temporary
/// file `part` unless a job renamed it. A fetch cancelled while a job was still queued
/// (the file's creation, say) so leaves nothing behind, whatever the order.
struct Disk {
    jobs: Option<std::sync::mpsc::Sender<Job>>,
}

impl Disk {
    fn new(part: PathBuf) -> Result<Disk, FetchError> {
        let (jobs, work) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("hoard-original".to_owned())
            .spawn(move || {
                let mut file = None;
                for (job, reply) in work {
                    let _ = reply.send(job(&mut file));
                }
                drop(file);
                // Gone already when it was renamed, or never made.
                let _ = std::fs::remove_file(&part);
            })
            .map_err(FetchError::Io)?;
        Ok(Disk { jobs: Some(jobs) })
    }

    /// Runs `job` on the disk's thread and waits for it.
    async fn run(
        &self,
        job: impl FnOnce(&mut Option<std::fs::File>) -> std::io::Result<()> + Send + 'static,
    ) -> Result<(), FetchError> {
        let gone = || FetchError::Io(std::io::Error::other("the disk's thread ended"));
        let (reply, done) = oneshot::channel();
        self.jobs
            .as_ref()
            .ok_or_else(gone)?
            .send((Box::new(job), reply))
            .map_err(|_| gone())?;
        done.await.map_err(|_| gone())?.map_err(FetchError::Io)
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.jobs.take();
    }
}

/// Streams `request`'s body into `dest`, through a temporary file of its own renamed at
/// the end, once the body has the `expected` length when that is known.
///
/// Dropping the future cancels it: the temporary file is removed first, and then the
/// body is released, which stops the stream. A write still queued on the disk's thread
/// at that moment is followed by that thread's own removal of the file.
pub async fn download(
    http: Arc<dyn HttpClient>,
    request: HttpRequest,
    dest: PathBuf,
    expected: Option<u64>,
) -> Result<(), FetchError> {
    static FETCHES: AtomicU64 = AtomicU64::new(0);
    let timeouts = StreamTimeouts {
        head: REQUEST_TIMEOUT,
        idle: REQUEST_TIMEOUT,
    };
    let response = http
        .open(request, timeouts)
        .await
        .map_err(FetchError::Http)?;
    // Declared before the guard, so that the guard drops, and removes the file, first.
    let mut body = Body::new(response.body);
    if response.head.status != 200 {
        body.release();
        return Err(FetchError::Status(response.head.status));
    }
    let part = part_path(&dest, FETCHES.fetch_add(1, Ordering::Relaxed));
    let mut guard = Partial {
        path: &part,
        kept: false,
    };
    let disk = Disk::new(part.clone())?;
    disk.run({
        let (dest, part) = (dest.clone(), part.clone());
        move |file| {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            *file = Some(std::fs::File::create(&part)?);
            Ok(())
        }
    })
    .await?;
    let mut got = 0u64;
    while let Some(chunk) = body.next_chunk().await.map_err(FetchError::Http)? {
        got += chunk.len() as u64;
        disk.run(move |file| match file {
            Some(file) => file.write_all(&chunk),
            None => Err(std::io::Error::other("no file")),
        })
        .await?;
    }
    if let Some(expected) = expected
        && expected != got
    {
        return Err(FetchError::Size { expected, got });
    }
    disk.run({
        let (dest, part) = (dest.clone(), part.clone());
        move |file| {
            // Closed before it is renamed.
            file.take();
            std::fs::rename(&part, &dest)
        }
    })
    .await?;
    guard.kept = true;
    Ok(())
}

/// How asking for an original ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The file is at this path.
    Ready(PathBuf),
    Failed,
    /// It was cancelled, or the cache went.
    Cancelled,
}

/// A fetch under way and those waiting for it.
struct Running {
    waiters: Vec<oneshot::Sender<Outcome>>,
    task: glib::JoinHandle<()>,
}

/// The files kept, and the fetches under way, by item id and which file.
pub struct Originals {
    root: PathBuf,
    thumbnails: Rc<Thumbnails>,
    running: RefCell<HashMap<(String, Which), Running>>,
}

impl Originals {
    pub fn new(root: PathBuf, thumbnails: Rc<Thumbnails>) -> Rc<Originals> {
        Rc::new(Originals {
            root,
            thumbnails,
            running: RefCell::new(HashMap::new()),
        })
    }

    /// The file `which` of item `id`: where it is kept if it is there, else fetched,
    /// sharing a fetch of it already under way. The fetch starts at once; dropping the
    /// returned future does not stop it, [`Originals::cancel`] does.
    pub fn get(
        self: &Rc<Self>,
        id: &str,
        which: Which,
        file: Source<'_>,
    ) -> impl Future<Output = Outcome> + use<> {
        let path = cache_path(&self.root, id, which, file.file_name, file.media_type);
        let key = (id.to_owned(), which);
        let (send, receive) = oneshot::channel();
        if fetched(&path) {
            let _ = send.send(Outcome::Ready(path));
        } else {
            let mut running = self.running.borrow_mut();
            if let Some(running) = running.get_mut(&key) {
                running.waiters.push(send);
            } else {
                let download =
                    self.thumbnails
                        .download(file.request.clone(), path.clone(), Some(file.size));
                let (weak, done) = (Rc::downgrade(self), key.clone());
                let task = glib::spawn_future_local(async move {
                    let outcome = match download.await {
                        Ok(Ok(())) => Outcome::Ready(path),
                        Ok(Err(error)) => {
                            eprintln!("hoard-gnome: could not fetch a file: {error}");
                            Outcome::Failed
                        }
                        Err(error) => {
                            eprintln!("hoard-gnome: could not fetch a file: {error}");
                            Outcome::Failed
                        }
                    };
                    if let Some(originals) = weak.upgrade() {
                        originals.finish(&done, outcome);
                    }
                });
                running.insert(
                    key,
                    Running {
                        waiters: vec![send],
                        task,
                    },
                );
            }
        }
        async move { receive.await.unwrap_or(Outcome::Cancelled) }
    }

    /// Stops the fetch of the file `which` of item `id`, if one runs: its stream ends,
    /// its partial file goes and those waiting for it are told it was cancelled.
    pub fn cancel(&self, id: &str, which: Which) {
        let running = self.running.borrow_mut().remove(&(id.to_owned(), which));
        if let Some(running) = running {
            running.task.abort();
            // The waiters' senders drop with it: each hears `Cancelled`.
        }
    }

    /// Stops every fetch: the app is quitting or its window closed.
    pub fn cancel_all(&self) {
        let all: Vec<Running> = self.running.borrow_mut().drain().map(|(_, r)| r).collect();
        for running in all {
            running.task.abort();
        }
    }

    fn finish(&self, key: &(String, Which), outcome: Outcome) {
        let running = self.running.borrow_mut().remove(key);
        for waiter in running.into_iter().flat_map(|running| running.waiters) {
            let _ = waiter.send(outcome.clone());
        }
    }
}

impl Drop for Originals {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use hoard_core::http::HttpMethod;
    use hoard_core::http::testing::{MemoryHttpClient, Route, ScriptedServer};
    use hoard_core::runtime::Core;

    use super::*;
    use futures_util::future::{Either, select};
    use std::pin::pin;

    /// A bound that turns a hang into a failure.
    const LIMIT: Duration = hoard_core::http::testing::HANG;

    #[test]
    fn the_originals_are_kept_in_the_profiles_folder() {
        assert_eq!(
            root_for(Profile::App),
            glib::user_cache_dir().join("hoard/originals")
        );
        assert_eq!(
            root_for(Profile::Devel),
            glib::user_cache_dir().join("hoard-devel/originals")
        );
    }

    #[test]
    fn a_name_is_made_safe_for_a_path() {
        assert_eq!(
            safe_name(Some("hands-ref-07.png"), "12", None),
            "hands-ref-07.png"
        );
        // A separator makes a path: the last part is the file's name.
        assert_eq!(safe_name(Some("a/b/c.png"), "12", None), "c.png");
        assert_eq!(safe_name(Some("..\\..\\c.png"), "12", None), "c.png");
        // What is no name is the id.
        for name in [
            None,
            Some(""),
            Some("  "),
            Some("."),
            Some(".."),
            Some("a/"),
        ] {
            assert_eq!(safe_name(name, "12", None), "12", "{name:?}");
        }
        assert_eq!(safe_name(Some("a\0b"), "12", None), "ab");
    }

    #[test]
    fn a_long_name_keeps_its_extension_and_a_missing_one_gets_the_types() {
        let long = format!("{}.png", "x".repeat(300));
        let name = safe_name(Some(&long), "12", None);
        assert_eq!(name.len(), 240);
        assert!(name.ends_with("xx.png"), "{name}");
        // Cut on a character's edge.
        let wide = format!("{}.jpeg", "é".repeat(200));
        let name = safe_name(Some(&wide), "12", None);
        assert!(name.len() <= 240 && name.ends_with("é.jpeg"), "{name}");
        // No extension to keep, or one too long to be one.
        assert_eq!(safe_name(Some(&"y".repeat(300)), "12", None).len(), 240);
        let odd = format!("a.{}", "z".repeat(300));
        assert_eq!(safe_name(Some(&odd), "12", None).len(), 240);
        assert_eq!(safe_name(Some(&"x".repeat(240)), "12", None).len(), 240);
        // No name: the id, with the extension of the type where it is known.
        assert_eq!(safe_name(None, "12", Some("image/png")), "12.png");
        assert_eq!(
            safe_name(Some(" "), "12", Some("image/jpeg; q=1")),
            "12.jpg"
        );
        assert_eq!(safe_name(None, "12", Some("application/x-unknown")), "12");
        assert_eq!(safe_name(None, "12", None), "12");
        // A name of its own is not given another extension.
        assert_eq!(safe_name(Some("a"), "12", Some("image/png")), "a");
    }

    #[test]
    fn the_original_and_the_shown_file_of_one_name_are_kept_apart() {
        let root = Path::new("/cache/hoard/originals");
        let path = |which| cache_path(root, "7", which, Some("a.jpg"), None);
        assert_eq!(path(Which::Shown), root.join("7/a.jpg"));
        assert_eq!(path(Which::Original), root.join("7/original/a.jpg"));
    }

    #[test]
    fn an_items_file_is_kept_under_its_items_id() {
        let root = Path::new("/cache/hoard/originals");
        assert_eq!(
            cache_path(root, "7", Which::Shown, Some("a.png"), None),
            Path::new("/cache/hoard/originals/7/a.png")
        );
        assert_eq!(
            cache_path(root, "7", Which::Shown, None, Some("video/mp4")),
            Path::new("/cache/hoard/originals/7/7.mp4")
        );
        // Nothing climbs out of the cache.
        assert_eq!(
            cache_path(root, "../x", Which::Shown, Some("../../y"), None),
            Path::new("/cache/hoard/originals/x/y")
        );
    }

    /// A directory of this test's own, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "hoard-originals-test-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }

        /// Every file under the directory.
        fn files(&self) -> Vec<PathBuf> {
            fn walk(dir: &Path, into: &mut Vec<PathBuf>) {
                for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        walk(&path, into);
                    } else {
                        into.push(path);
                    }
                }
            }
            let mut files = Vec::new();
            walk(&self.0, &mut files);
            files
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn every_convertible_types_extension_is_known() {
        for (media_type, extension) in [
            ("image/apng", "png"),
            ("image/heif", "heif"),
            ("image/heif-sequence", "heif"),
            ("image/jxl", "jxl"),
            ("image/jp2", "jp2"),
            ("image/vnd.adobe.photoshop", "psd"),
            ("image/qoi", "qoi"),
            ("image/x-exr", "exr"),
            ("image/x-portable-bitmap", "pbm"),
            ("image/x-portable-graymap", "pgm"),
            ("image/x-portable-pixmap", "ppm"),
            ("image/x-portable-arbitrarymap", "pam"),
            ("image/vnd.microsoft.icon", "ico"),
            ("audio/mp4", "m4a"),
            ("video/ogg", "ogv"),
            ("video/x-msvideo", "avi"),
            ("video/x-flv", "flv"),
            ("video/mp2t", "ts"),
            ("video/mpeg", "mpg"),
            ("video/x-ms-wmv", "wmv"),
            ("audio/x-ms-wma", "wma"),
            ("audio/aiff", "aiff"),
            ("audio/aac", "aac"),
            ("audio/ac3", "ac3"),
            ("audio/eac3", "eac3"),
            ("audio/vnd.dts", "dts"),
            ("audio/x-wavpack", "wv"),
            ("audio/x-ape", "ape"),
            ("audio/x-tak", "tak"),
            ("audio/x-tta", "tta"),
            ("audio/x-caf", "caf"),
        ] {
            assert_eq!(extension_of(media_type), Some(extension), "{media_type}");
        }
    }

    #[test]
    fn an_original_is_there_once_its_file_is_complete() {
        let scratch = Scratch::new();
        let path = cache_path(&scratch.0, "7", Which::Shown, Some("a.png"), None);
        assert!(!fetched(&path));
        // A directory, or a partial file, is not it.
        std::fs::create_dir_all(&path).unwrap();
        assert!(!fetched(&path));
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(part_path(&path, 1), b"half").unwrap();
        assert!(!fetched(&path));
        std::fs::write(&path, b"whole").unwrap();
        assert!(fetched(&path));
    }

    #[test]
    fn the_toast_names_the_file_or_says_file() {
        assert_eq!(toast_name(Some("hands-ref-07.png")), "hands-ref-07.png");
        assert_eq!(toast_name(None), "File");
        assert_eq!(toast_name(Some(" ")), "File");
    }

    #[test]
    fn clearing_removes_the_originals_and_minds_none_kept() {
        let scratch = Scratch::new();
        let root = scratch.0.join("originals");
        clear(&root);
        std::fs::create_dir_all(root.join("7")).unwrap();
        std::fs::write(root.join("7/a.png"), b"x").unwrap();
        clear(&root);
        assert!(!root.exists());
    }

    /// A server with `route` for `/file`, on a core.
    fn serve(route: Route) -> (Arc<Core>, Arc<ScriptedServer>) {
        let core = Arc::new(Core::new().unwrap());
        let server = Arc::new(
            core.block_on(ScriptedServer::start(vec![route]))
                .unwrap()
                .unwrap(),
        );
        (core, server)
    }

    fn request(server: &ScriptedServer) -> HttpRequest {
        HttpRequest::new(HttpMethod::Get, server.url("/file"))
    }

    fn client() -> Arc<dyn HttpClient> {
        Arc::new(MemoryHttpClient::new())
    }

    #[test]
    fn a_complete_fetch_leaves_the_file_and_no_partial_one() {
        let (core, server) = serve(
            Route::new("/file")
                .sized(200, 11)
                .chunk(b"hello ")
                .chunk(b"world")
                .finish(),
        );
        let scratch = Scratch::new();
        let dest = scratch.0.join("7/a.txt");
        let (http, request) = (client(), request(&server));
        let done = core
            .block_on({
                let dest = dest.clone();
                async move {
                    download(http, request, dest, Some(11))
                        .await
                        .map_err(|e| e.to_string())
                }
            })
            .unwrap();
        assert_eq!(done, Ok(()));
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
        assert_eq!(scratch.files(), [dest]);
    }

    #[test]
    fn a_failed_fetch_leaves_no_file() {
        // The connection breaks inside the body.
        let (core, server) = serve(
            Route::new("/file")
                .sized(200, 11)
                .chunk(b"hello ")
                .drop_connection(),
        );
        let scratch = Scratch::new();
        let dest = scratch.0.join("7/a.txt");
        let (http, request_) = (client(), request(&server));
        let failed = core
            .block_on({
                let dest = dest.clone();
                async move { download(http, request_, dest, None).await.is_err() }
            })
            .unwrap();
        assert!(failed);
        assert!(scratch.files().is_empty(), "{:?}", scratch.files());

        // The server answers something but the file.
        let (core, server) = serve(Route::new("/file").sized(404, 0).finish());
        let (http, request_) = (client(), request(&server));
        let status = core
            .block_on({
                let dest = dest.clone();
                async move {
                    match download(http, request_, dest, None).await {
                        Err(FetchError::Status(status)) => Some(status),
                        _ => None,
                    }
                }
            })
            .unwrap();
        assert_eq!(status, Some(404));
        assert!(scratch.files().is_empty(), "{:?}", scratch.files());
    }

    #[test]
    fn a_cancelled_fetch_leaves_no_file_and_closes_the_stream() {
        // The first chunk is written before the server reaches its gate, and the rest
        // never comes.
        let (core, server) = serve(
            Route::new("/file")
                .sized(200, 100)
                .chunk(b"hello ")
                .gate(1)
                .hang(),
        );
        let scratch = Scratch::new();
        let dest = scratch.0.join("7/a.txt");
        let (http, request) = (client(), request(&server));
        let fetching = core.run(async move { download(http, request, dest, None).await.is_ok() });
        core.block_on({
            let server = server.clone();
            async move { server.wait_for_gate(1, LIMIT).await }
        })
        .unwrap()
        .unwrap();
        let connection = server.requests()[0].connection;
        drop(fetching);
        core.block_on({
            let server = server.clone();
            async move { server.wait_for_close(connection, LIMIT).await }
        })
        .unwrap()
        .unwrap();
        // The disk's thread may still be running a job that was queued when the fetch
        // was cancelled, and removes the file once it has: nothing announces that end.
        let deadline = std::time::Instant::now() + LIMIT;
        while !scratch.files().is_empty() && std::time::Instant::now() < deadline {
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll inside a deadline for the disk thread's removal, which nothing announces"
            )]
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(scratch.files().is_empty(), "{:?}", scratch.files());
    }

    #[test]
    fn a_body_of_another_length_than_the_files_is_not_kept() {
        let (core, server) = serve(
            Route::new("/file")
                .sized(200, 11)
                .chunk(b"hello ")
                .chunk(b"world")
                .finish(),
        );
        let scratch = Scratch::new();
        let dest = scratch.0.join("7/a.txt");
        let (http, request) = (client(), request(&server));
        let result = core
            .block_on(async move { download(http, request, dest, Some(5)).await })
            .unwrap();
        assert!(
            matches!(
                result,
                Err(FetchError::Size {
                    expected: 5,
                    got: 11
                })
            ),
            "{result:?}"
        );
        assert!(scratch.files().is_empty(), "{:?}", scratch.files());
    }

    #[test]
    fn each_fetch_has_a_temporary_name_of_its_own() {
        let scratch = Scratch::new();
        let dest = scratch.0.join("a.txt");
        let (old, new) = (part_path(&dest, 1), part_path(&dest, 2));
        assert_ne!(old, new);
        assert_ne!(old, dest);
        std::fs::write(&old, b"x").unwrap();
        std::fs::write(&new, b"y").unwrap();
        // The cleanup of the fetch that was cancelled leaves the next one's file.
        drop(Partial {
            path: &old,
            kept: false,
        });
        assert!(!old.exists());
        assert_eq!(std::fs::read(&new).unwrap(), b"y");
    }

    /// Runs `future` on a main context of its own, which is the thread's default for
    /// as long as it runs, as the app's main loop is.
    fn on_context<T>(
        context: &glib::MainContext,
        future: impl std::future::Future<Output = T>,
    ) -> T {
        context.block_on(future)
    }

    /// The pieces the `Originals` tests share: a server, the core that waits on it, a
    /// scratch cache and the originals over it.
    struct Fixture {
        core: Arc<Core>,
        server: Arc<ScriptedServer>,
        _scratch: Scratch,
        originals: Rc<Originals>,
        file: ViewerFile,
    }

    fn fixture(route: Route) -> Fixture {
        let (core, server) = serve(route);
        let scratch = Scratch::new();
        let originals = Originals::new(
            scratch.0.join("originals"),
            Thumbnails::over(client()).unwrap(),
        );
        let file = ViewerFile {
            request: request(&server),
            file_name: Some("a.txt".to_owned()),
            media_type: Some("text/plain".to_owned()),
            type_name: None,
            size: 11,
            width: None,
            height: None,
            duration_ms: None,
        };
        Fixture {
            core,
            server,
            _scratch: scratch,
            originals,
            file,
        }
    }

    impl Fixture {
        /// Waits until the server reaches gate 1, while `fetch` waits to hear how the
        /// fetch ended. A fetch that ends first never reaches the gate: the wait fails
        /// with its outcome, and the fetch's own error is on standard error.
        fn wait_for_gate(
            &self,
            context: &glib::MainContext,
            fetch: &mut (impl Future<Output = Outcome> + Unpin),
        ) {
            let server = self.server.clone();
            let reached = self
                .core
                .run(async move { server.wait_for_gate(1, LIMIT).await });
            match on_context(context, select(pin!(reached), fetch)) {
                Either::Left((reached, _)) => reached.unwrap().unwrap(),
                Either::Right((outcome, _)) => {
                    panic!("the fetch ended before the gate: {outcome:?}")
                }
            }
        }
    }

    #[test]
    #[should_panic(expected = "the fetch ended before the gate: Failed")]
    fn a_wait_for_the_gate_ends_when_the_fetch_does() {
        let fixture = fixture(Route::new("/file").sized(404, 0).finish());
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let mut fetch = Box::pin(fixture.originals.get(
                    "7",
                    Which::Shown,
                    (&fixture.file).into(),
                ));
                fixture.wait_for_gate(&context, &mut fetch);
            })
            .unwrap();
    }

    #[test]
    fn two_callers_share_one_fetch() {
        let fixture = fixture(
            Route::new("/file")
                .sized(200, 11)
                .chunk(b"hello ")
                .gate(1)
                .chunk(b"world")
                .finish(),
        );
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let mut first = Box::pin(fixture.originals.get(
                    "7",
                    Which::Shown,
                    (&fixture.file).into(),
                ));
                let second = fixture
                    .originals
                    .get("7", Which::Shown, (&fixture.file).into());
                fixture.wait_for_gate(&context, &mut first);
                fixture.server.open_gate(1);
                let (first, second) = on_context(&context, async {
                    futures_util::future::join(first, second).await
                });
                assert!(matches!(first, Outcome::Ready(_)), "{first:?}");
                assert_eq!(first, second);
                assert_eq!(fixture.server.requests().len(), 1);
                // The file is kept: a third ask finds it and sends no request.
                let third = on_context(
                    &context,
                    fixture
                        .originals
                        .get("7", Which::Shown, (&fixture.file).into()),
                );
                assert_eq!(third, first);
                assert_eq!(fixture.server.requests().len(), 1);
            })
            .unwrap();
    }

    #[test]
    fn cancel_while_another_waits_gives_both_cancelled_and_asking_again_starts_anew() {
        let fixture = fixture(
            Route::new("/file")
                .sized(200, 11)
                .chunk(b"hello ")
                .gate(1)
                .hang(),
        );
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let mut first = Box::pin(fixture.originals.get(
                    "7",
                    Which::Shown,
                    (&fixture.file).into(),
                ));
                let second = fixture
                    .originals
                    .get("7", Which::Shown, (&fixture.file).into());
                fixture.wait_for_gate(&context, &mut first);
                let connection = fixture.server.requests()[0].connection;
                fixture.originals.cancel("7", Which::Shown);
                let (first, second) = on_context(&context, async {
                    futures_util::future::join(first, second).await
                });
                assert_eq!((first, second), (Outcome::Cancelled, Outcome::Cancelled));
                let server = fixture.server.clone();
                fixture
                    .core
                    .block_on(async move { server.wait_for_close(connection, LIMIT).await })
                    .unwrap()
                    .unwrap();
                assert!(fixture.originals.running.borrow().is_empty());
                // Asking again starts a fetch of its own.
                let again = fixture
                    .originals
                    .get("7", Which::Shown, (&fixture.file).into());
                assert!(
                    fixture
                        .originals
                        .running
                        .borrow()
                        .contains_key(&("7".to_owned(), Which::Shown))
                );
                fixture.originals.cancel_all();
                assert_eq!(on_context(&context, again), Outcome::Cancelled);
            })
            .unwrap();
    }

    #[test]
    fn asking_again_after_a_failure_starts_anew() {
        let fixture = fixture(
            Route::new("/file")
                .sized(200, 11)
                .chunk(b"hello ")
                .drop_connection(),
        );
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let first = on_context(
                    &context,
                    fixture
                        .originals
                        .get("7", Which::Shown, (&fixture.file).into()),
                );
                assert_eq!(first, Outcome::Failed);
                assert!(fixture.originals.running.borrow().is_empty());
                let second = on_context(
                    &context,
                    fixture
                        .originals
                        .get("7", Which::Shown, (&fixture.file).into()),
                );
                assert_eq!(second, Outcome::Failed);
                assert_eq!(fixture.server.requests().len(), 2);
            })
            .unwrap();
    }

    #[test]
    fn cancelling_one_of_an_items_files_leaves_the_other() {
        let core = Arc::new(Core::new().unwrap());
        let route = |path: &str, gate| {
            Route::new(path)
                .sized(200, 11)
                .chunk(b"hello ")
                .gate(gate)
                .chunk(b"world")
                .finish()
        };
        let server = core
            .block_on(ScriptedServer::start(vec![
                route("/file", 1),
                route("/original", 2),
            ]))
            .unwrap()
            .unwrap();
        let server = Arc::new(server);
        let scratch = Scratch::new();
        let originals = Originals::new(
            scratch.0.join("originals"),
            Thumbnails::over(client()).unwrap(),
        );
        let request = |path| HttpRequest::new(HttpMethod::Get, server.url(path));
        let (shown, original) = (request("/file"), request("/original"));
        let source = |request| Source {
            request,
            file_name: Some("a.jpg"),
            media_type: None,
            size: 11,
        };
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let first = originals.get("7", Which::Shown, source(&shown));
                let second = originals.get("7", Which::Original, source(&original));
                for gate in [1, 2] {
                    let server = server.clone();
                    core.block_on(async move { server.wait_for_gate(gate, LIMIT).await })
                        .unwrap()
                        .unwrap();
                }
                originals.cancel("7", Which::Original);
                assert_eq!(on_context(&context, second), Outcome::Cancelled);
                server.open_gate(1);
                assert_eq!(
                    on_context(&context, first),
                    Outcome::Ready(scratch.0.join("originals/7/a.jpg"))
                );
            })
            .unwrap();
    }

    #[test]
    fn dropping_the_originals_stops_the_fetches() {
        let fixture = fixture(
            Route::new("/file")
                .sized(200, 11)
                .chunk(b"hello ")
                .gate(1)
                .hang(),
        );
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let mut waiting = Box::pin(fixture.originals.get(
                    "7",
                    Which::Shown,
                    (&fixture.file).into(),
                ));
                fixture.wait_for_gate(&context, &mut waiting);
                let connection = fixture.server.requests()[0].connection;
                let Fixture {
                    originals,
                    core,
                    server,
                    ..
                } = fixture;
                drop(originals);
                assert_eq!(on_context(&context, waiting), Outcome::Cancelled);
                core.block_on(async move { server.wait_for_close(connection, LIMIT).await })
                    .unwrap()
                    .unwrap();
            })
            .unwrap();
    }
}
