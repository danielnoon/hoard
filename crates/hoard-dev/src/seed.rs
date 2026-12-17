//! `hoard-dev seed`: fills a library inside a `hoard-devel` folder with generated
//! pictures and videos, tags and collections, so that the grid, the viewer and the
//! sidebar have something to show. The seed is always the same set.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::time::Duration;

use hoard_api::{
    CollectionId, CommitRequest, GridQuery, ItemStateChange, NewCollection, TagChoice, TagId,
    TagsQuery,
};
use hoard_core::api::{ApiClient, GridPlace};
use hoard_core::uploads::{FileSource, UploadMetadata, Uploader};
use serde_json::{Value, json};

use crate::Failure;

/// The folder a seeded library must be inside.
const DEVEL_FOLDER: &str = "hoard-devel";

/// The socket `seed` may call, or why it may not: only `--socket`, never `--server`, and
/// only one whose resolved path (symbolic links and `..` followed) has a `hoard-devel`
/// folder in it. The socket file itself need not exist: its folder is resolved.
pub fn check_socket(socket: Option<&Path>, server: Option<&str>) -> Result<PathBuf, String> {
    if server.is_some() {
        return Err("seed takes --socket, never --server: it empties libraries".into());
    }
    let socket = socket
        .ok_or("seed needs --socket <hoard-devel library>/server.sock: it empties libraries")?;
    let name = socket
        .file_name()
        .ok_or_else(|| format!("{} names no socket file", socket.display()))?;
    let parent = match socket.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let parent = std::fs::canonicalize(parent)
        .map_err(|error| format!("cannot resolve {}: {error}", parent.display()))?;
    let resolved = parent.join(name);
    if resolved
        .components()
        .any(|part| part.as_os_str() == DEVEL_FOLDER)
    {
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

/// Fills the library behind `client`, emptying it first when `reset`.
pub async fn seed(client: &ApiClient, reset: bool) -> Result<Value, Failure> {
    if reset {
        empty(client).await?;
    } else if !is_empty(client).await? {
        return Err(Failure::Usage(
            "the library is not empty; use --reset".into(),
        ));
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
        client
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
        eprintln!("{}/{total}: {}", index + 1, file.name);
    }
    Ok(json!({
        "items": total,
        "tags": seed.tag_names().len(),
        "collections": seed.collections.len(),
    }))
}

const RANGE: u32 = 500;

fn first_range() -> GridQuery {
    GridQuery {
        offset: 0,
        limit: RANGE,
        sort: None,
        until: None,
    }
}

/// Whether the library holds no item (in the grid or the Trash), tag or collection.
async fn is_empty(client: &ApiClient) -> Result<bool, Failure> {
    let query = GridQuery {
        limit: 1,
        ..first_range()
    };
    let all = client.grid(GridPlace::All, query.clone()).await?;
    let trash = client.grid(GridPlace::Trash, query).await?;
    let tags = client.tags(tags_query()).await?;
    let collections = client.collections(collections_query()).await?;
    Ok(all.total == 0 && trash.total == 0 && tags.total == 0 && collections.total == 0)
}

fn tags_query() -> TagsQuery {
    TagsQuery {
        parent: None,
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

/// Every item to the Trash, the Trash emptied (and waited for, so that files seeded next
/// are not found in it), every collection and tag deleted. Uploads are left alone.
async fn empty(client: &ApiClient) -> Result<(), Failure> {
    loop {
        // Trashed items leave the grid, so the first range is always the next.
        let range = client.grid(GridPlace::All, first_range()).await?;
        if range.items.is_empty() {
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
    client.empty_trash().await?;
    let mut waited = 0;
    while client
        .grid(
            GridPlace::Trash,
            GridQuery {
                limit: 1,
                ..first_range()
            },
        )
        .await?
        .total
        > 0
    {
        waited += 1;
        if waited > 600 {
            return Err(Failure::Usage("the Trash did not empty in a minute".into()));
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll of the Trash, which nothing announces to a command-line client, inside a deadline"
        )]
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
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

    #[test]
    fn a_socket_inside_hoard_devel_passes() {
        let dir = Directory::new();
        let library = dir.0.join("hoard-devel/library");
        fs::create_dir_all(&library).unwrap();
        let socket = library.join("server.sock");
        let checked = check_socket(Some(&socket), None).unwrap();
        assert!(checked.ends_with("hoard-devel/library/server.sock"));
    }

    #[test]
    fn a_socket_in_the_owners_library_fails() {
        let dir = Directory::new();
        let library = dir.0.join("hoard/library");
        fs::create_dir_all(&library).unwrap();
        assert!(check_socket(Some(&library.join("server.sock")), None).is_err());
    }

    #[test]
    fn hoard_devel_named_only_through_dot_dot_fails() {
        let dir = Directory::new();
        fs::create_dir_all(dir.0.join("hoard-devel")).unwrap();
        fs::create_dir_all(dir.0.join("hoard/library")).unwrap();
        let socket = dir.0.join("hoard-devel/../hoard/library/server.sock");
        let error = check_socket(Some(&socket), None).unwrap_err();
        assert!(error.contains("hoard/library/server.sock"), "{error}");
    }

    #[test]
    fn a_link_named_hoard_devel_to_a_hoard_folder_fails() {
        let dir = Directory::new();
        fs::create_dir_all(dir.0.join("hoard/library")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("hoard"), dir.0.join("hoard-devel")).unwrap();
        let socket = dir.0.join("hoard-devel/library/server.sock");
        assert!(check_socket(Some(&socket), None).is_err());
    }

    #[test]
    fn a_missing_socket_option_and_a_server_option_fail() {
        assert!(check_socket(None, None).is_err());
        let dir = Directory::new();
        let library = dir.0.join("hoard-devel");
        fs::create_dir_all(&library).unwrap();
        let socket = library.join("server.sock");
        let error = check_socket(Some(&socket), Some("http://x:1")).unwrap_err();
        assert!(error.contains("never --server"), "{error}");
        assert!(check_socket(None, Some("http://x:1")).is_err());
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
}
