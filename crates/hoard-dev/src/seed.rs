//! `hoard-dev seed`: fills a library inside a `hoard-devel` folder with generated
//! pictures and videos, tags and collections, so that the grid, the viewer and the
//! sidebar have something to show. The seed is always the same set.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::time::Duration;

use hoard_api::{
    CollectionId, CommitOutcome, CommitRequest, DeviceChange, GridQuery, ItemStateChange,
    JobHappened, NewCollection, ServerEvent, TagChoice, TagId, TagsQuery, UserChange,
};
use hoard_core::api::{ApiClient, ClientError, GridPlace};
use hoard_core::events::{Connection, EventStream, Subscription, Update};
use hoard_core::uploads::{FileSource, UploadMetadata, Uploader};
use serde_json::{Value, json};

use crate::Failure;

/// The folder a seeded library must be inside.
const DEVEL_FOLDER: &str = "hoard-devel";

/// The socket `seed` may call, or why it may not: only `--socket`, never `--server`, a
/// socket that exists (a server is running), and one whose resolved path (symbolic
/// links and `..` followed, the file's own name included) has a `hoard-devel` folder
/// among the folders above the file; the file's own name never counts. This stops
/// mistakes, not a link or hard link made to fool it.
pub fn check_socket(socket: Option<&Path>, server: Option<&str>) -> Result<PathBuf, String> {
    if server.is_some() {
        return Err("seed takes --socket, never --server: it empties libraries".into());
    }
    let socket = socket
        .ok_or("seed needs --socket <hoard-devel library>/server.sock: it empties libraries")?;
    let resolved = std::fs::canonicalize(socket).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!("no server is running at {}", socket.display())
        } else {
            format!("cannot resolve {}: {error}", socket.display())
        }
    })?;
    if resolved.parent().is_some_and(|parent| {
        parent
            .components()
            .any(|part| part.as_os_str() == DEVEL_FOLDER)
    }) {
        Ok(resolved)
    } else {
        Err(format!(
            "{} is not inside a {DEVEL_FOLDER} folder; seed only fills a development copy's library",
            resolved.display()
        ))
    }
}

/// How a generated file is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    /// H.264 and AAC in MP4.
    Mp4,
    /// VP9 and Opus in WebM.
    Webm,
}

impl Kind {
    fn extension(self) -> &'static str {
        match self {
            Kind::Png => "png",
            Kind::Jpeg => "jpg",
            Kind::Mp4 => "mp4",
            Kind::Webm => "webm",
        }
    }

    fn is_video(self) -> bool {
        matches!(self, Kind::Mp4 | Kind::Webm)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedFile {
    pub name: String,
    pub kind: Kind,
    pub width: u32,
    pub height: u32,
    pub tags: Vec<&'static str>,
    pub collections: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedCollection {
    pub name: &'static str,
    pub parent: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seed {
    pub files: Vec<SeedFile>,
    pub collections: Vec<SeedCollection>,
}

impl Seed {
    /// The distinct tag names, in order.
    pub fn tag_names(&self) -> BTreeSet<&'static str> {
        self.files
            .iter()
            .flat_map(|file| file.tags.iter().copied())
            .collect()
    }
}

const PICTURES: usize = 36;
const VIDEOS: usize = 6;
/// The sizes the pictures cycle through.
const SIZES: [(u32, u32); 8] = [
    (1920, 1080),
    (1080, 1920),
    (1200, 1200),
    (3000, 1000),
    (640, 480),
    (480, 640),
    (64, 64),
    (4000, 3000),
];

/// The set the seed makes: always the same.
pub fn plan() -> Seed {
    let mut files = Vec::with_capacity(PICTURES + VIDEOS);
    for index in 0..PICTURES {
        let (width, height) = SIZES[index % SIZES.len()];
        let kind = if index % 2 == 0 {
            Kind::Png
        } else {
            Kind::Jpeg
        };
        files.push(SeedFile {
            name: format!("seed-picture-{index:02}.{}", kind.extension()),
            kind,
            width,
            height,
            tags: Vec::new(),
            collections: Vec::new(),
        });
    }
    for number in 1..=VIDEOS {
        let (width, height) = if (number - 1) / 2 % 2 == 0 {
            (640, 360)
        } else {
            (360, 640)
        };
        let kind = if number % 2 == 1 {
            Kind::Mp4
        } else {
            Kind::Webm
        };
        files.push(SeedFile {
            name: format!("seed-video-{number}.{}", kind.extension()),
            kind,
            width,
            height,
            tags: Vec::new(),
            collections: Vec::new(),
        });
    }
    for (index, file) in files.iter_mut().enumerate() {
        let (width, height) = (file.width, file.height);
        file.tags.push(if width >= 2 * height {
            "Panorama"
        } else if width > height {
            "Landscape"
        } else if width < height {
            "Portrait"
        } else {
            "Square"
        });
        if width <= 64 {
            file.tags.push("Tiny");
        }
        if width * height >= 10_000_000 {
            file.tags.push("Large");
        }
        if file.kind.is_video() {
            file.tags.push("Video");
        }
        if index % 5 == 4 {
            file.tags.push("Favourite");
        }
        if index % 7 == 3 {
            file.tags.push("Café au lait");
        }
        if index % 11 == 5 {
            file.tags.push("Night sky");
        }
        if file.kind.is_video() {
            file.collections.push("Videos");
        } else {
            if index % 4 == 0 {
                file.collections.push("Trips");
            }
            if index % 8 == 0 {
                file.collections.push("Summer");
            }
            if index % 6 == 1 {
                file.collections.push("Studies");
            }
        }
    }
    Seed {
        files,
        collections: vec![
            SeedCollection {
                name: "Trips",
                parent: None,
            },
            SeedCollection {
                name: "Summer",
                parent: Some("Trips"),
            },
            SeedCollection {
                name: "Studies",
                parent: None,
            },
            SeedCollection {
                name: "Videos",
                parent: None,
            },
            SeedCollection {
                name: "Empty",
                parent: None,
            },
        ],
    }
}

/// The `ffmpeg` arguments that write `file`, the `index`th of the seed, to `out`.
pub fn ffmpeg_args(file: &SeedFile, index: usize, out: &Path) -> Vec<String> {
    let size = format!("{}x{}", file.width, file.height);
    let hue = format!("hue=h={}", index * 37 % 360);
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-y"]
        .map(String::from)
        .into();
    let mut add = |more: &[&str]| args.extend(more.iter().map(|arg| (*arg).to_owned()));
    if file.kind.is_video() {
        add(&["-f", "lavfi", "-i"]);
        add(&[&format!("testsrc2=size={size}:rate=25:duration=3")]);
        add(&["-f", "lavfi", "-i", "sine=frequency=440:duration=3"]);
        add(&["-vf", &hue, "-pix_fmt", "yuv420p"]);
        if file.kind == Kind::Mp4 {
            add(&["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"]);
        } else {
            add(&[
                "-c:v",
                "libvpx-vp9",
                "-deadline",
                "realtime",
                "-c:a",
                "libopus",
            ]);
        }
        add(&["-shortest"]);
    } else {
        let source = ["testsrc2", "smptebars", "mandelbrot", "rgbtestsrc"][index % 4];
        add(&["-f", "lavfi", "-i", &format!("{source}=size={size}")]);
        add(&["-vf", &hue, "-frames:v", "1"]);
        if file.kind == Kind::Png {
            add(&["-c:v", "png", "-pix_fmt", "rgb24"]);
        } else {
            add(&["-c:v", "mjpeg", "-q:v", "3", "-pix_fmt", "yuvj420p"]);
        }
    }
    args.push(out.display().to_string());
    args
}

/// A folder removed when it goes out of scope.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, Failure> {
        let path = std::env::temp_dir().join(format!("hoard-dev-seed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)
            .map_err(|error| Failure::Usage(format!("{}: {error}", path.display())))?;
        Ok(Scratch(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_file(file: &SeedFile, index: usize, out: &Path) -> Result<(), Failure> {
    let output = Process::new("ffmpeg")
        .args(ffmpeg_args(file, index, out))
        .output()
        .map_err(|error| Failure::Usage(format!("cannot run ffmpeg: {error}")))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Failure::Usage(format!(
            "ffmpeg failed on {}: {}",
            file.name,
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

/// The most a wait for the server's work may last.
const WAIT: Duration = Duration::from_secs(600);

/// Fills the library behind `client`, emptying it first when `reset`, which needs the
/// event `stream`.
pub async fn seed(
    client: ApiClient,
    reset: bool,
    stream: Option<EventStream>,
) -> Result<Value, Failure> {
    let client = &client;
    match (reset, &stream) {
        (true, Some(stream)) => reset_library(client, stream).await?,
        (true, None) => {
            return Err(Failure::Usage("--reset needs the event stream".into()));
        }
        (false, _) => {
            if !is_empty(client).await? {
                return Err(Failure::Usage(
                    "the library is not empty; use --reset".into(),
                ));
            }
        }
    }
    let seed = plan();
    let scratch = Scratch::new()?;
    let mut ids = std::collections::HashMap::new();
    for collection in &seed.collections {
        let made = client
            .make_collection(NewCollection {
                name: collection.name.to_owned(),
                parent: collection.parent.map(|parent| ids[parent]),
                smart: None,
            })
            .await?;
        ids.insert(collection.name, made.id);
    }
    let uploader = Uploader::new(client.clone());
    let total = seed.files.len();
    let mut items = 0;
    for (index, file) in seed.files.iter().enumerate() {
        let path = scratch.0.join(&file.name);
        make_file(file, index, &path)?;
        let source = FileSource::open(&path)
            .map_err(|e| Failure::Usage(format!("{}: {e}", path.display())))?;
        let metadata = UploadMetadata {
            filename: Some(file.name.clone()),
            filetype: None,
        };
        let id = uploader.create(&source, &metadata).await?;
        uploader.send(&id, &source, &|_| {}).await?;
        drop(source);
        let _ = std::fs::remove_file(&path);
        let committed = client
            .commit(CommitRequest {
                uploads: vec![id.to_string()],
                tags: file
                    .tags
                    .iter()
                    .map(|tag| TagChoice::Name((*tag).to_owned()))
                    .collect(),
                collections: file
                    .collections
                    .iter()
                    .map(|collection| ids[collection])
                    .collect(),
                time_zone: None,
            })
            .await?;
        if counts(committed.outcome) {
            items += 1;
        } else if committed.outcome == CommitOutcome::Unknown {
            eprintln!(
                "{}: the server answered an outcome this build does not know; not counted",
                file.name
            );
        } else {
            eprintln!(
                "{}: an item you cannot see holds this file; not counted",
                file.name
            );
        }
        eprintln!("{}/{total}: {}", index + 1, file.name);
    }
    Ok(json!({
        "items": items,
        "tags": seed.tag_names().len(),
        "collections": seed.collections.len(),
    }))
}

/// Whether a commit's item is one the seed made or matched in view, and so may claim.
fn counts(outcome: CommitOutcome) -> bool {
    matches!(
        outcome,
        CommitOutcome::Added | CommitOutcome::Existing | CommitOutcome::Restored
    )
}

const RANGE: u32 = 500;

fn first_range() -> GridQuery {
    GridQuery {
        offset: 0,
        limit: Some(RANGE),
        sort: None,
        until: None,
        only: None,
    }
}

/// Whether the library holds no item the caller sees (in the grid or the Trash) and none
/// still processing, and no tag or collection.
async fn is_empty(client: &ApiClient) -> Result<bool, Failure> {
    let query = GridQuery {
        limit: Some(1),
        ..first_range()
    };
    let all = client.grid(GridPlace::All, query.clone()).await?;
    let trash = client.grid(GridPlace::Trash, query).await?;
    let processing = client.processing_items().await?.count;
    let tags = client.tags(tags_query()).await?;
    let collections = client.collections(collections_query()).await?;
    Ok(all.total == 0
        && trash.total == 0
        && processing == 0
        && tags.total == 0
        && collections.total == 0)
}

fn tags_query() -> TagsQuery {
    TagsQuery {
        parent: None,
        text: None,
        offset: 0,
        limit: RANGE,
        until: None,
    }
}

fn collections_query() -> hoard_api::CollectionsQuery {
    hoard_api::CollectionsQuery {
        parent: None,
        offset: 0,
        limit: RANGE,
        until: None,
    }
}

/// The owner's two switches for seeing sensitive items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Switches {
    /// The owner's right to see them.
    granted: bool,
    /// This device's opt-in.
    shows: bool,
}

/// What to send to take the switches from `from` to `to`: the owner's grant and the
/// device's opt-in, each only if it differs.
fn changes_to(from: Switches, to: Switches) -> (Option<bool>, Option<bool>) {
    (
        (from.granted != to.granted).then_some(to.granted),
        (from.shows != to.shows).then_some(to.shows),
    )
}

/// Sends what takes the switches from `from` to `to`, both whatever the first answers,
/// and names each one that failed.
async fn set_switches(client: &ApiClient, user: i64, from: Switches, to: Switches) -> Vec<String> {
    let (granted, shows) = changes_to(from, to);
    let mut failed = Vec::new();
    if let Some(sensitive_granted) = granted {
        let change = UserChange {
            sensitive_granted: Some(sensitive_granted),
            ..UserChange::default()
        };
        if let Err(error) = client.change_user(user, change).await {
            failed.push(format!(
                "the owner's right to see sensitive items (to {sensitive_granted}): {error}"
            ));
        }
    }
    if let Some(shows_sensitive) = shows {
        let change = DeviceChange {
            shows_sensitive: Some(shows_sensitive),
            ..DeviceChange::default()
        };
        if let Err(error) = client.change_this_device(change).await {
            failed.push(format!(
                "this device's opt-in (to {shows_sensitive}): {error}"
            ));
        }
    }
    failed
}

/// Empties the library with the sensitive items shown, and puts the switches back as
/// they were, whatever happened, a Ctrl-C included (a panic is not covered).
async fn reset_library(client: &ApiClient, stream: &EventStream) -> Result<(), Failure> {
    let work = async {
        tokio::select! {
            biased;
            () = crate::ctrl_c() => Err(Failure::Usage(
                "interrupted; the sensitive switches are put back, the library is part-way emptied"
                    .into(),
            )),
            result = empty(client, stream) => result,
        }
    };
    with_sensitive_shown(client, work).await
}

/// Runs `work` with the owner's right to see sensitive items and this device's opt-in
/// both on, and puts them back as they were afterwards, said on stderr if that fails.
async fn with_sensitive_shown(
    client: &ApiClient,
    work: impl Future<Output = Result<(), Failure>>,
) -> Result<(), Failure> {
    let me = client.me().await?;
    let before = Switches {
        granted: me.user.sensitive_granted,
        shows: me.device.shows_sensitive,
    };
    let shown = Switches {
        granted: true,
        shows: true,
    };
    let failed = set_switches(client, me.user.id, before, shown).await;
    let result = if failed.is_empty() {
        work.await
    } else {
        Err(Failure::Usage(format!(
            "could not turn sensitive items on: {}",
            failed.join("; ")
        )))
    };
    for failure in set_switches(client, me.user.id, shown, before).await {
        eprintln!("hoard-dev: could not put back {failure}");
    }
    result
}

/// What the waits read: the number of items still processing.
trait Source: Send + Sync {
    fn processing(&self) -> impl Future<Output = Result<u64, ClientError>> + Send;
}

impl Source for ApiClient {
    async fn processing(&self) -> Result<u64, ClientError> {
        Ok(self.processing_items().await?.count)
    }
}

/// What the waits listen to: the updates of the event stream.
trait Updates: Send {
    fn update(&mut self) -> impl Future<Output = Option<Update>> + Send;
}

impl Updates for Subscription {
    fn update(&mut self) -> impl Future<Output = Option<Update>> + Send {
        self.next()
    }
}

/// How long the event stream may take to connect.
const CONNECT: Duration = Duration::from_secs(60);

/// Waits for the stream to be connected, so that every event after it is seen.
async fn wait_for_connected(updates: &mut impl Updates, limit: Duration) -> Result<(), Failure> {
    let waiting = async {
        loop {
            match updates.update().await {
                Some(Update::Connection(Connection::Connected)) => return Ok(()),
                Some(Update::Connection(Connection::Ended { error })) => {
                    return Err(Failure::Client(error));
                }
                Some(_) => {}
                None => return Err(Failure::Usage("the event stream ended".into())),
            }
        }
    };
    match tokio::time::timeout(limit, waiting).await {
        Ok(result) => result,
        Err(_) => Err(Failure::Usage(
            "the event stream could not be opened".into(),
        )),
    }
}

/// Waits until no item is processing, reading the count again after every update the
/// stream gives, whatever it is, for up to `limit`.
async fn wait_for_processing(
    source: &impl Source,
    updates: &mut impl Updates,
    limit: Duration,
) -> Result<(), Failure> {
    let mut last = 0;
    let waiting = async {
        loop {
            last = source.processing().await?;
            if last == 0 {
                return Ok(());
            }
            eprintln!("waiting for {last} items to finish processing");
            match updates.update().await {
                Some(Update::Connection(Connection::Ended { error })) => {
                    return Err(Failure::Client(error));
                }
                // Any update: a processing item purged silently announces nothing of
                // its own, so only reading again is sure.
                Some(_) => {}
                None => return Err(Failure::Usage("the event stream ended".into())),
            }
        }
    };
    match tokio::time::timeout(limit, waiting).await {
        Ok(result) => result,
        Err(_) => Err(Failure::Usage(format!(
            "{last} items were still processing after {} seconds",
            limit.as_secs()
        ))),
    }
}

/// Waits for the `Succeeded` event of `job`; `Failed` is an error and `Retrying` waits on.
async fn wait_for_job(
    job: i64,
    updates: &mut impl Updates,
    limit: Duration,
) -> Result<(), Failure> {
    let waiting = async {
        loop {
            match updates.update().await {
                Some(Update::Event(ServerEvent::Job {
                    job: named,
                    happened,
                    ..
                })) if named == job => match happened {
                    JobHappened::Succeeded => return Ok(()),
                    JobHappened::Failed { error } => {
                        return Err(Failure::Usage(format!(
                            "emptying the Trash failed: {error}"
                        )));
                    }
                    _ => {}
                },
                Some(Update::Event(ServerEvent::Reset)) => {
                    return Err(Failure::Usage(
                        "lost track of the Trash's emptying (the stream fell behind); run --reset again"
                            .into(),
                    ));
                }
                Some(Update::Connection(Connection::Ended { error })) => {
                    return Err(Failure::Client(error));
                }
                Some(_) => {}
                None => return Err(Failure::Usage("the event stream ended".into())),
            }
        }
    };
    match tokio::time::timeout(limit, waiting).await {
        Ok(result) => result,
        Err(_) => Err(Failure::Usage(format!(
            "the Trash was not emptied within {} seconds",
            limit.as_secs()
        ))),
    }
}

/// Waits for every item to be ready, then moves every item to the Trash, empties it
/// (waiting for the job), and deletes every collection and tag. Uploads are left alone.
/// The caller has the sensitive items shown.
async fn empty(client: &ApiClient, stream: &EventStream) -> Result<(), Failure> {
    // Subscribed before the count is read, so that no change between is missed.
    let mut updates = stream.subscribe();
    wait_for_connected(&mut updates, CONNECT).await?;
    wait_for_processing(client, &mut updates, WAIT).await?;
    drop(updates);
    loop {
        // Trashed items leave the grid, so the first range is always the next.
        let range = client.grid(GridPlace::All, first_range()).await?;
        if range.total == 0 || range.items.is_empty() {
            break;
        }
        for item in range.items {
            client
                .change_item(
                    item.id,
                    ItemStateChange {
                        trashed: Some(true),
                        ..ItemStateChange::default()
                    },
                )
                .await?;
        }
    }
    // Subscribed before the job exists, so its end cannot come first.
    let mut updates = stream.subscribe();
    let job = client.empty_trash().await?.job;
    wait_for_job(job, &mut updates, WAIT).await?;
    // Deleting a collection deletes those beneath it.
    loop {
        let range = client.collections(collections_query()).await?;
        if range.collections.is_empty() {
            break;
        }
        for collection in range.collections {
            client
                .delete_collection(CollectionId(collection.id.0))
                .await?;
        }
    }
    // Deleting a tag moves its children up, so the top level is all there is in time.
    loop {
        let range = client.tags(tags_query()).await?;
        if range.tags.is_empty() {
            break;
        }
        for tag in range.tags {
            client.delete_tag(TagId(tag.id.0)).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use hoard_core::api::DeviceToken;
    use hoard_core::http::testing::{MemoryHttpClient, Route, ScriptedServer};

    use super::*;

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Directory {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("hoard-dev-seed-test-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Directory(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A file at `path`, its folders made.
    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }

    #[test]
    fn a_socket_inside_hoard_devel_passes() {
        let dir = Directory::new();
        let socket = dir.0.join("hoard-devel/library/server.sock");
        touch(&socket);
        let checked = check_socket(Some(&socket), None).unwrap();
        assert!(checked.ends_with("hoard-devel/library/server.sock"));
    }

    #[test]
    fn a_socket_in_the_owners_library_fails() {
        let dir = Directory::new();
        let socket = dir.0.join("hoard/library/server.sock");
        touch(&socket);
        assert!(check_socket(Some(&socket), None).is_err());
    }

    #[test]
    fn hoard_devel_named_only_through_dot_dot_fails() {
        let dir = Directory::new();
        fs::create_dir_all(dir.0.join("hoard-devel")).unwrap();
        touch(&dir.0.join("hoard/library/server.sock"));
        let socket = dir.0.join("hoard-devel/../hoard/library/server.sock");
        let error = check_socket(Some(&socket), None).unwrap_err();
        assert!(error.contains("hoard/library/server.sock"), "{error}");
    }

    #[test]
    fn a_link_named_hoard_devel_to_a_hoard_folder_fails() {
        let dir = Directory::new();
        touch(&dir.0.join("hoard/library/server.sock"));
        std::os::unix::fs::symlink(dir.0.join("hoard"), dir.0.join("hoard-devel")).unwrap();
        let socket = dir.0.join("hoard-devel/library/server.sock");
        assert!(check_socket(Some(&socket), None).is_err());
    }

    #[test]
    fn a_link_in_the_sockets_own_name_to_the_owners_socket_fails() {
        let dir = Directory::new();
        let real = dir.0.join("hoard/library/server.sock");
        touch(&real);
        let link = dir.0.join("hoard-devel/library/server.sock");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(check_socket(Some(&link), None).is_err());
    }

    #[test]
    fn a_file_named_hoard_devel_does_not_count() {
        let dir = Directory::new();
        let socket = dir.0.join("hoard/library/hoard-devel");
        touch(&socket);
        assert!(check_socket(Some(&socket), None).is_err());
    }

    #[test]
    fn a_missing_socket_is_no_server_running() {
        let dir = Directory::new();
        let socket = dir.0.join("hoard-devel/library/server.sock");
        let error = check_socket(Some(&socket), None).unwrap_err();
        assert!(error.starts_with("no server is running at "), "{error}");
    }

    #[test]
    fn a_missing_socket_option_and_a_server_option_fail() {
        assert!(check_socket(None, None).is_err());
        let dir = Directory::new();
        let socket = dir.0.join("hoard-devel/server.sock");
        touch(&socket);
        let error = check_socket(Some(&socket), Some("http://x:1")).unwrap_err();
        assert!(error.contains("never --server"), "{error}");
        assert!(check_socket(None, Some("http://x:1")).is_err());
    }

    #[test]
    fn only_the_switches_that_differ_are_sent() {
        let off = Switches {
            granted: false,
            shows: false,
        };
        let on = Switches {
            granted: true,
            shows: true,
        };
        let granted = Switches {
            granted: true,
            shows: false,
        };
        assert_eq!(changes_to(off, on), (Some(true), Some(true)));
        assert_eq!(changes_to(on, off), (Some(false), Some(false)));
        // Already granted: only the device's switch is turned on, and only it put back.
        assert_eq!(changes_to(granted, on), (None, Some(true)));
        assert_eq!(changes_to(on, granted), (None, Some(false)));
        assert_eq!(changes_to(on, on), (None, None));
    }

    #[test]
    fn a_hidden_match_is_not_counted_and_the_rest_are() {
        assert!(counts(CommitOutcome::Added));
        assert!(counts(CommitOutcome::Existing));
        assert!(counts(CommitOutcome::Restored));
        assert!(!counts(CommitOutcome::Hidden));
    }

    /// Updates from a channel, so a test sends exactly what it wants read.
    struct Fed(tokio::sync::mpsc::UnboundedReceiver<Update>);

    impl Updates for Fed {
        async fn update(&mut self) -> Option<Update> {
            self.0.recv().await
        }
    }

    fn changed() -> Update {
        Update::Event(ServerEvent::ItemsChanged {
            items: Vec::new(),
            many: false,
            places: Vec::new(),
            device: None,
        })
    }

    fn job(job: i64, happened: JobHappened) -> Update {
        Update::Event(ServerEvent::Job {
            job,
            kind: "purge".into(),
            happened,
        })
    }

    /// Counts read in turn, the last repeating; and how many were read.
    struct Counts(std::sync::Mutex<(Vec<u64>, usize)>);

    impl Source for Counts {
        async fn processing(&self) -> Result<u64, ClientError> {
            let mut state = self.0.lock().unwrap();
            let at = state.1.min(state.0.len() - 1);
            state.1 += 1;
            Ok(state.0[at])
        }
    }

    #[tokio::test]
    async fn the_count_is_read_again_after_each_change_until_it_is_zero() {
        let (send, receive) = tokio::sync::mpsc::unbounded_channel();
        // Any update wakes the wait, one that says nothing about items too.
        send.send(Update::Event(ServerEvent::TagsChanged { device: None }))
            .unwrap();
        send.send(changed()).unwrap();
        let source = Counts(std::sync::Mutex::new((vec![3, 1, 0], 0)));
        wait_for_processing(&source, &mut Fed(receive), WAIT)
            .await
            .unwrap();
        assert_eq!(source.0.lock().unwrap().1, 3);
    }

    #[tokio::test]
    async fn a_wait_for_processing_that_is_out_of_time_says_how_many_are_left() {
        let (_send, receive) = tokio::sync::mpsc::unbounded_channel();
        let source = Counts(std::sync::Mutex::new((vec![2], 0)));
        let error = wait_for_processing(&source, &mut Fed(receive), Duration::ZERO)
            .await
            .unwrap_err();
        let Failure::Usage(message) = error else {
            panic!("a usage failure")
        };
        assert!(
            message.starts_with("2 items were still processing"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn the_wait_for_the_job_ends_on_its_own_success_only() {
        let (send, receive) = tokio::sync::mpsc::unbounded_channel();
        for update in [
            job(8, JobHappened::Succeeded),
            job(9, JobHappened::Started { attempt: 1 }),
            job(
                9,
                JobHappened::Retrying {
                    at: 1,
                    error: "busy".into(),
                },
            ),
            changed(),
            job(9, JobHappened::Succeeded),
        ] {
            send.send(update).unwrap();
        }
        let mut updates = Fed(receive);
        wait_for_job(9, &mut updates, WAIT).await.unwrap();
        // Nothing after the success was read.
        assert!(updates.0.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_failed_job_and_a_ended_stream_are_errors() {
        let (send, receive) = tokio::sync::mpsc::unbounded_channel();
        send.send(job(
            9,
            JobHappened::Failed {
                error: "disk".into(),
            },
        ))
        .unwrap();
        let error = wait_for_job(9, &mut Fed(receive), WAIT).await.unwrap_err();
        let Failure::Usage(message) = error else {
            panic!("a usage failure")
        };
        assert!(message.contains("disk"), "{message}");
        let (send, receive) = tokio::sync::mpsc::unbounded_channel();
        drop(send);
        assert!(wait_for_job(9, &mut Fed(receive), WAIT).await.is_err());
    }

    #[test]
    fn the_plan_is_the_same_each_call() {
        assert_eq!(plan(), plan());
    }

    #[test]
    fn the_plan_holds_every_picture_size_and_both_orientations_of_video() {
        let seed = plan();
        let pictures: Vec<_> = seed.files.iter().filter(|f| !f.kind.is_video()).collect();
        assert_eq!(pictures.len(), 36);
        for size in SIZES {
            assert!(
                pictures.iter().any(|f| (f.width, f.height) == size),
                "{size:?}"
            );
        }
        assert!(pictures.iter().any(|f| f.kind == Kind::Png));
        assert!(pictures.iter().any(|f| f.kind == Kind::Jpeg));
        let videos: Vec<_> = seed.files.iter().filter(|f| f.kind.is_video()).collect();
        assert_eq!(videos.len(), 6);
        assert_eq!(videos.iter().filter(|f| f.kind == Kind::Mp4).count(), 3);
        assert_eq!(videos.iter().filter(|f| f.kind == Kind::Webm).count(), 3);
        for size in [(640, 360), (360, 640)] {
            assert!(videos.iter().any(|f| (f.width, f.height) == size));
        }
    }

    #[test]
    fn every_item_has_a_tag_and_every_name_is_unique() {
        let seed = plan();
        assert!(seed.files.iter().all(|file| !file.tags.is_empty()));
        let names: BTreeSet<_> = seed.files.iter().map(|f| &f.name).collect();
        assert_eq!(names.len(), seed.files.len());
        let tags = seed.tag_names();
        for tag in [
            "Landscape",
            "Portrait",
            "Square",
            "Panorama",
            "Tiny",
            "Large",
            "Video",
        ] {
            assert!(tags.contains(tag), "{tag}");
        }
        assert!(tags.contains("Favourite") && tags.contains("Café au lait"));
        assert!(tags.contains("Night sky"));
        let collections: BTreeSet<_> = seed.collections.iter().map(|c| c.name).collect();
        assert_eq!(collections.len(), seed.collections.len());
    }

    #[test]
    fn every_collection_but_empty_holds_an_item() {
        let seed = plan();
        for collection in &seed.collections {
            let holds = seed
                .files
                .iter()
                .any(|file| file.collections.contains(&collection.name));
            assert_eq!(holds, collection.name != "Empty", "{}", collection.name);
        }
        for file in &seed.files {
            for name in &file.collections {
                assert!(seed.collections.iter().any(|c| c.name == *name));
            }
        }
    }

    fn pair(args: &[String], flag: &str, value: &str) -> bool {
        args.windows(2).any(|w| w[0] == flag && w[1] == value)
    }

    fn args_of(name: &str) -> Vec<String> {
        let seed = plan();
        let index = seed.files.iter().position(|f| f.name == name).unwrap();
        ffmpeg_args(&seed.files[index], index, Path::new("/t/out"))
    }

    #[test]
    fn each_file_is_written_in_the_format_the_plan_gives() {
        let png = args_of("seed-picture-00.png");
        assert!(pair(&png, "-c:v", "png"));
        assert!(png.contains(&"testsrc2=size=1920x1080".to_owned()));
        assert_eq!(png.last().unwrap(), "/t/out");
        let jpeg = args_of("seed-picture-01.jpg");
        assert!(pair(&jpeg, "-c:v", "mjpeg"));
        assert!(pair(&jpeg, "-vf", "hue=h=37"));
        let mp4 = args_of("seed-video-1.mp4");
        assert!(pair(&mp4, "-c:v", "libx264") && pair(&mp4, "-preset", "ultrafast"));
        assert!(pair(&mp4, "-c:a", "aac") && pair(&mp4, "-pix_fmt", "yuv420p"));
        let webm = args_of("seed-video-2.webm");
        assert!(pair(&webm, "-c:v", "libvpx-vp9") && pair(&webm, "-deadline", "realtime"));
        assert!(pair(&webm, "-c:a", "libopus") && pair(&webm, "-pix_fmt", "yuv420p"));
    }

    #[tokio::test]
    async fn the_wait_for_connected_skips_other_updates_and_fails_when_it_ends() {
        let (send, receive) = tokio::sync::mpsc::unbounded_channel();
        send.send(Update::Connection(Connection::Connecting))
            .unwrap();
        send.send(changed()).unwrap();
        send.send(Update::Connection(Connection::Connected))
            .unwrap();
        send.send(changed()).unwrap();
        let mut updates = Fed(receive);
        wait_for_connected(&mut updates, CONNECT).await.unwrap();
        // The change after the connection is left for the next wait.
        assert!(updates.0.try_recv().is_ok());
        let (_send, receive) = tokio::sync::mpsc::unbounded_channel();
        let error = wait_for_connected(&mut Fed(receive), Duration::ZERO)
            .await
            .unwrap_err();
        assert!(matches!(error, Failure::Usage(m) if m.contains("could not be opened")));
    }

    #[test]
    fn an_unknown_outcome_is_not_counted() {
        assert!(!counts(CommitOutcome::Unknown));
    }

    const JSON: &[(&str, &str)] = &[("content-type", "application/json")];

    fn route(path: &str, status: u16, body: &str) -> Route {
        let length = body.len().to_string();
        Route::new(path)
            .head(status, &[JSON[0], ("content-length", &length)])
            .chunk(body)
            .finish()
    }

    fn me_body(granted: bool, shows: bool) -> String {
        json!({
            "user": {"id": 1, "name": "Owner", "role": "admin", "sensitive_granted": granted,
                     "owner": true, "created_at": 0},
            "device": {"id": 2, "user_id": 1, "name": "Local", "local": true,
                       "shows_sensitive": shows, "created_at": 0, "last_seen_at": null},
            "capabilities": [],
            "sees_sensitive": false,
            "addresses": [],
        })
        .to_string()
    }

    fn user_body(granted: bool) -> String {
        json!({"id": 1, "name": "Owner", "role": "admin", "sensitive_granted": granted,
               "owner": true, "created_at": 0})
        .to_string()
    }

    fn device_body(shows: bool) -> String {
        json!({"id": 2, "user_id": 1, "name": "Local", "local": true,
               "shows_sensitive": shows, "created_at": 0, "last_seen_at": null})
        .to_string()
    }

    /// A client of a scripted server that answers `routes`.
    async fn scripted(routes: Vec<Route>) -> (ScriptedServer, ApiClient) {
        let server = ScriptedServer::start(routes).await.unwrap();
        let client = ApiClient::with_token(
            Arc::new(MemoryHttpClient::new()),
            server.url("/"),
            DeviceToken::new("t".into()),
        );
        (server, client)
    }

    fn routes_of(server: &ScriptedServer) -> Vec<(String, String)> {
        server
            .requests()
            .iter()
            .map(|r| {
                (
                    r.method.clone(),
                    String::from_utf8_lossy(&r.body).into_owned(),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn both_switches_are_sent_back_when_the_first_fails_and_each_failure_is_named() {
        let error = r#"{"code":"internal","message":"no"}"#;
        let (server, client) = scripted(vec![
            route("/api/users/1", 500, error),
            route("/api/me/device", 500, error),
        ])
        .await;
        let off = Switches {
            granted: false,
            shows: false,
        };
        let on = Switches {
            granted: true,
            shows: true,
        };
        let failed = set_switches(&client, 1, on, off).await;
        assert_eq!(server.requests().len(), 2, "both were sent");
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert!(failed[0].contains("owner's right") && failed[1].contains("opt-in"));
    }

    #[tokio::test]
    async fn the_switches_are_put_back_as_they_were_when_the_work_fails() {
        let (server, client) = scripted(vec![
            route("/api/me", 200, &me_body(false, true)),
            route("/api/users/1", 200, &user_body(true)),
            route("/api/me/device", 200, &device_body(true)),
        ])
        .await;
        let result = with_sensitive_shown(&client, async {
            Err(Failure::Usage("the wait failed".into()))
        })
        .await;
        assert!(matches!(result, Err(Failure::Usage(m)) if m == "the wait failed"));
        // The grant was off and the opt-in on: the grant is turned on and put back; the
        // opt-in is left alone.
        let seen = routes_of(&server);
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert_eq!(seen[0].0, "GET");
        assert_eq!(seen[1].1, r#"{"sensitive_granted":true}"#);
        assert_eq!(seen[2].1, r#"{"sensitive_granted":false}"#);
    }
}
