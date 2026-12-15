//! An item's original file, fetched into the app's cache for Copy and Open in Another
//! App (docs/design/gnome-screens.md, The tile's menu).
//!
//! It is kept at `<user cache dir>/hoard/originals/<item id>/<file name>`, streamed to
//! disk on the core's runtime and never whole in memory, under a temporary name that is
//! renamed once the body is complete. An item is fetched once a session: a second ask
//! finds the file there, and an ask made while it is fetched shares that fetch. The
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

use futures_channel::oneshot;
use gtk::glib;
use hoard_core::api::REQUEST_TIMEOUT;
use hoard_core::http::{Body, HttpClient, HttpError, HttpRequest, StreamTimeouts};
use hoard_core::viewer::ViewerFile;

use crate::grid::thumbnails::Thumbnails;
use crate::strings;

/// The longest a file's name may be, in bytes, to be kept as it is: Linux's limit is 255
/// for a name, and the temporary one adds [`PART`].
const LONGEST_NAME: usize = 240;

/// What the temporary name of a file being fetched ends in.
const PART: &str = ".part";

/// Where the originals are kept: under the user's cache directory.
pub fn root() -> PathBuf {
    glib::user_cache_dir().join("hoard").join("originals")
}

/// Removes every original kept. Nothing is left to remove at a clean start.
pub fn clear(root: &Path) {
    if let Err(error) = std::fs::remove_dir_all(root)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("hoard-gnome: could not remove the originals: {error}");
    }
}

/// `name` made safe for a path: no separator, not empty, not `.` or `..`, not too long
/// for the file system; `id` when it cannot be made so, or when there is none.
pub fn safe_name(name: Option<&str>, id: &str) -> String {
    let own = |name: &str| {
        // A name with a separator is a path; what follows the last one is the file's.
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let name: String = name.chars().filter(|c| *c != '\0').collect();
        let name = name.trim();
        (!matches!(name, "" | "." | "..") && name.len() <= LONGEST_NAME).then(|| name.to_owned())
    };
    name.and_then(own)
        .or_else(|| own(id))
        .unwrap_or_else(|| "item".to_owned())
}

/// The path of the original of item `id` whose file is called `name`.
pub fn cache_path(root: &Path, id: &str, name: Option<&str>) -> PathBuf {
    root.join(safe_name(None, id)).join(safe_name(name, id))
}

/// Whether the original at `path` is already fetched: a complete file is there, since a
/// partial one has the temporary name.
pub fn fetched(path: &Path) -> bool {
    path.is_file()
}

/// The temporary name `path` is fetched under.
fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PART);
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
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Http(error) => write!(f, "{error}"),
            FetchError::Status(status) => write!(f, "the server answered {status}"),
            FetchError::Io(error) => write!(f, "{error}"),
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

/// Streams `request`'s body into `dest`, through a temporary file renamed at the end.
/// The writes are small and blocking, on the core's runtime and not the main thread.
///
/// Dropping the future cancels it: the temporary file is removed first, and then the
/// body is released, which stops the stream.
pub async fn download(
    http: Arc<dyn HttpClient>,
    request: HttpRequest,
    dest: PathBuf,
) -> Result<(), FetchError> {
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
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(FetchError::Io)?;
    }
    let part = part_path(&dest);
    let mut guard = Partial {
        path: &part,
        kept: false,
    };
    let mut file = std::fs::File::create(&part).map_err(FetchError::Io)?;
    while let Some(chunk) = body.next_chunk().await.map_err(FetchError::Http)? {
        file.write_all(&chunk).map_err(FetchError::Io)?;
    }
    file.flush().map_err(FetchError::Io)?;
    drop(file);
    std::fs::rename(&part, &dest).map_err(FetchError::Io)?;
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

/// The originals kept, and the fetches under way, by item id.
pub struct Originals {
    root: PathBuf,
    thumbnails: Rc<Thumbnails>,
    running: RefCell<HashMap<String, Running>>,
}

impl Originals {
    pub fn new(root: PathBuf, thumbnails: Rc<Thumbnails>) -> Rc<Originals> {
        Rc::new(Originals {
            root,
            thumbnails,
            running: RefCell::new(HashMap::new()),
        })
    }

    /// The original of item `id`: the file where it is kept if it is there, else
    /// fetched, sharing a fetch already under way for the item. The fetch starts at
    /// once; dropping the returned future does not stop it, [`Originals::cancel`] does.
    pub fn get(self: &Rc<Self>, id: &str, file: &ViewerFile) -> impl Future<Output = Outcome> {
        let path = cache_path(&self.root, id, file.file_name.as_deref());
        let (send, receive) = oneshot::channel();
        if fetched(&path) {
            let _ = send.send(Outcome::Ready(path));
        } else {
            let mut running = self.running.borrow_mut();
            if let Some(running) = running.get_mut(id) {
                running.waiters.push(send);
            } else {
                let download = self.thumbnails.download(file.request.clone(), path.clone());
                let (weak, key) = (Rc::downgrade(self), id.to_owned());
                let task = glib::spawn_future_local(async move {
                    let outcome = match download.await {
                        Ok(Ok(())) => Outcome::Ready(path),
                        Ok(Err(error)) => {
                            eprintln!("hoard-gnome: could not fetch an original: {error}");
                            Outcome::Failed
                        }
                        Err(error) => {
                            eprintln!("hoard-gnome: could not fetch an original: {error}");
                            Outcome::Failed
                        }
                    };
                    if let Some(originals) = weak.upgrade() {
                        originals.finish(&key, outcome);
                    }
                });
                running.insert(
                    id.to_owned(),
                    Running {
                        waiters: vec![send],
                        task,
                    },
                );
            }
        }
        async move { receive.await.unwrap_or(Outcome::Cancelled) }
    }

    /// Stops the fetch of `id`, if one runs: its stream ends, its partial file goes and
    /// those waiting for it are told it was cancelled.
    pub fn cancel(&self, id: &str) {
        let running = self.running.borrow_mut().remove(id);
        if let Some(running) = running {
            running.task.abort();
            // The waiters' senders drop with it: each hears `Cancelled`.
        }
    }

    fn finish(&self, id: &str, outcome: Outcome) {
        let running = self.running.borrow_mut().remove(id);
        for waiter in running.into_iter().flat_map(|running| running.waiters) {
            let _ = waiter.send(outcome.clone());
        }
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

    /// A bound that turns a hang into a failure.
    const LIMIT: Duration = Duration::from_secs(10);

    #[test]
    fn a_name_is_made_safe_for_a_path() {
        assert_eq!(
            safe_name(Some("hands-ref-07.png"), "12"),
            "hands-ref-07.png"
        );
        // A separator makes a path: the last part is the file's name.
        assert_eq!(safe_name(Some("a/b/c.png"), "12"), "c.png");
        assert_eq!(safe_name(Some("..\\..\\c.png"), "12"), "c.png");
        // What is no name is the id.
        for name in [
            None,
            Some(""),
            Some("  "),
            Some("."),
            Some(".."),
            Some("a/"),
        ] {
            assert_eq!(safe_name(name, "12"), "12", "{name:?}");
        }
        assert_eq!(safe_name(Some("a\0b"), "12"), "ab");
        // Too long for the file system.
        assert_eq!(safe_name(Some(&"x".repeat(300)), "12"), "12");
        assert_eq!(safe_name(Some(&"x".repeat(240)), "12").len(), 240);
    }

    #[test]
    fn an_original_is_kept_under_its_items_id() {
        let root = Path::new("/cache/hoard/originals");
        assert_eq!(
            cache_path(root, "7", Some("a.png")),
            Path::new("/cache/hoard/originals/7/a.png")
        );
        assert_eq!(
            cache_path(root, "7", None),
            Path::new("/cache/hoard/originals/7/7")
        );
        // Nothing climbs out of the cache.
        assert_eq!(
            cache_path(root, "../x", Some("../../y")),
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
    fn an_original_is_there_once_its_file_is_complete() {
        let scratch = Scratch::new();
        let path = cache_path(&scratch.0, "7", Some("a.png"));
        assert!(!fetched(&path));
        // A directory, or a partial file, is not it.
        std::fs::create_dir_all(&path).unwrap();
        assert!(!fetched(&path));
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(part_path(&path), b"half").unwrap();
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
                    download(http, request, dest)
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
                async move { download(http, request_, dest).await.is_err() }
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
                    match download(http, request_, dest).await {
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
        let fetching = core.run(async move { download(http, request, dest).await.is_ok() });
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
        assert!(scratch.files().is_empty(), "{:?}", scratch.files());
    }
}
