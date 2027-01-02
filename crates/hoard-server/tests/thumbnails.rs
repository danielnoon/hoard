//! The `thumbnails` job through the API: every page of a committed item gets AVIF
//! thumbnails of 256 and 512 px (docs/design/server.md#derivatives). The media is made at
//! test time with `ffmpeg`, which these tests need; ffprobe and ffmpeg read the results.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use hoard_server::local_endpoint;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use rusqlite::types::Value as Sql;
use serde_json::{Value, json};
use support::{HANG, Reply, Scratch, TestServer};

const OFFSET_TYPE: &str = "application/offset+octet-stream";

/// How long a test waits for a job.
const JOB_WAIT: Duration = HANG;

/// Makes a file with `ffmpeg` in `dir` and returns its bytes. `args` come before the
/// output's name.
fn make(dir: &Scratch, name: &str, args: &[&str]) -> Vec<u8> {
    let path: PathBuf = dir.path().join(name);
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(&path)
        .status()
        .expect("ffmpeg is installed: these tests need it");
    assert!(status.success(), "ffmpeg made {name}");
    std::fs::read(path).unwrap()
}

fn picture(dir: &Scratch, name: &str, frames: u32) -> Vec<u8> {
    let frames = frames.to_string();
    make(
        dir,
        name,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=5:duration=1",
            "-frames:v",
            &frames,
        ],
    )
}

/// A JPEG whose EXIF holds `fields`, put in an APP1 segment after the start of image.
fn jpeg_with_exif(dir: &Scratch, name: &str, fields: Vec<(exif::Tag, exif::Value)>) -> Vec<u8> {
    let jpeg = picture(dir, name, 1);
    let fields: Vec<_> = fields
        .into_iter()
        .map(|(tag, value)| exif::Field {
            tag,
            ifd_num: exif::In::PRIMARY,
            value,
        })
        .collect();
    let mut writer = exif::experimental::Writer::new();
    for field in &fields {
        writer.push_field(field);
    }
    let mut tiff = std::io::Cursor::new(Vec::new());
    writer.write(&mut tiff, false).unwrap();
    let tiff = tiff.into_inner();
    let length = u16::try_from(2 + 6 + tiff.len()).unwrap().to_be_bytes();
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1, length[0], length[1]]);
    out.extend(b"Exif\0\0");
    out.extend(&tiff);
    out.extend(&jpeg[2..]);
    out
}

/// A raw HTTP request over the server's socket.
async fn raw(
    server: &TestServer,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> Reply {
    let stream = local_endpoint::connect(server.socket()).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = sender
        .send_request(request.body(Full::new(Bytes::from(body))).unwrap())
        .await
        .unwrap();
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    Reply {
        status,
        headers,
        body,
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, byte)| n | u32::from(*byte) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                text.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Uploads `bytes`, with `metadata` as the upload's pairs in plain text; its ID.
async fn upload(server: &TestServer, bytes: &[u8], metadata: &[(&str, &str)]) -> String {
    let length = bytes.len().to_string();
    let metadata = metadata
        .iter()
        .map(|(key, value)| format!("{key} {}", base64(value.as_bytes())))
        .collect::<Vec<_>>()
        .join(",");
    let mut headers = vec![("tus-resumable", "1.0.0"), ("upload-length", &length)];
    if !metadata.is_empty() {
        headers.push(("upload-metadata", &metadata));
    }
    let made = raw(server, Method::POST, "/api/uploads", &headers, Vec::new()).await;
    assert_eq!(made.status, 201, "{made:?}");
    let id = made
        .header("location")
        .unwrap()
        .strip_prefix("/api/uploads/")
        .unwrap()
        .to_owned();
    let sent = raw(
        server,
        Method::PATCH,
        &format!("/api/uploads/{id}"),
        &[
            ("tus-resumable", "1.0.0"),
            ("upload-offset", "0"),
            ("content-type", OFFSET_TYPE),
        ],
        bytes.to_vec(),
    )
    .await;
    assert_eq!(sent.status, 204, "{sent:?}");
    id
}

async fn commit_body(server: &TestServer, body: Value) -> Reply {
    server.send(Method::POST, "/api/items", body).await
}

/// Uploads `bytes` without a name or type, commits them in `zone`, waits for the probe,
/// and returns the item's ID.
async fn commit(server: &TestServer, bytes: &[u8], zone: Option<&str>) -> String {
    commit_as(server, bytes, &[], zone).await
}

async fn commit_as(
    server: &TestServer,
    bytes: &[u8],
    metadata: &[(&str, &str)],
    zone: Option<&str>,
) -> String {
    let id = upload(server, bytes, metadata).await;
    let reply = commit_body(server, json!({"uploads": [id], "time_zone": zone})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let item = reply.json()["item"].as_str().unwrap().to_owned();
    probed(server).await;
    item
}

/// Waits until no job is left, which is when each has succeeded; a failed one fails the
/// test.
async fn probed(server: &TestServer) {
    let waiting = async {
        loop {
            let failed = server
                .sql_integer("SELECT count(*) FROM jobs WHERE state = 'failed'")
                .await;
            assert_eq!(failed, 0, "a job failed");
            if server.sql_integer("SELECT count(*) FROM jobs").await == 0 {
                return;
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that the jobs finished; JOB_WAIT bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(JOB_WAIT, waiting)
        .await
        .expect("the job finished");
}

/// The thumbnail files of `blob`, if made: (256, 512).
fn thumbnail_files(server: &TestServer, blob: &str) -> [PathBuf; 2] {
    let hex = blob.strip_prefix("b3:").expect("a b3 blob");
    let dir = server
        .library()
        .join("derivatives/thumbnails")
        .join(&hex[..2]);
    [256, 512].map(|size| dir.join(format!("{hex}-{size}.avif")))
}

/// What ffprobe says of the streams of `path`: a list of (codec, width, height, pix_fmt).
fn streams(path: &Path) -> Vec<(String, u64, u64, String)> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_streams", "-of", "json"])
        .arg(path)
        .output()
        .expect("ffprobe is installed");
    assert!(out.status.success(), "ffprobe read {}", path.display());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    report["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["codec_name"].as_str().unwrap().to_owned(),
                s["width"].as_u64().unwrap(),
                s["height"].as_u64().unwrap(),
                s["pix_fmt"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

/// The size of the AVIF at `path`, which has to be AV1.
fn size_of(path: &Path) -> (u64, u64) {
    let streams = streams(path);
    let (codec, width, height, _) = &streams[0];
    assert_eq!(codec, "av1", "{}", path.display());
    (*width, *height)
}

/// Commits `bytes` and returns (the item's ID, its page's blob).
async fn committed(server: &TestServer, bytes: &[u8]) -> (String, String) {
    let id = commit(server, bytes, None).await;
    let item = server.get(&format!("/api/items/{id}")).await.json();
    let blob = &item["pages"][0]["versions"][0]["blob"];
    (id, blob.as_str().unwrap().to_owned())
}

fn png(dir: &Scratch, name: &str, size: &str) -> Vec<u8> {
    make(
        dir,
        name,
        &[
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc=size={size}:rate=1:duration=1"),
            "-frames:v",
            "1",
        ],
    )
}

async fn sizes_of_thumbnails(server: &TestServer, bytes: &[u8]) -> [(u64, u64); 2] {
    let (_, blob) = committed(server, bytes).await;
    thumbnail_files(server, &blob).map(|file| {
        assert!(file.is_file(), "{} exists", file.display());
        size_of(&file)
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_gets_both_sizes_scaled_down_keeping_its_shape() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    assert_eq!(
        sizes_of_thumbnails(&server, &png(&dir, "a.png", "640x480")).await,
        [(256, 192), (512, 384)]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_small_picture_is_never_scaled_up() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    assert_eq!(
        sizes_of_thumbnails(&server, &png(&dir, "a.png", "100x50")).await,
        [(100, 50), (100, 50)]
    );
}

/// The red, green, blue of the pixel at (x, y) of the AVIF at `path`.
fn pixel(path: &Path, x: u64, y: u64) -> [u8; 3] {
    let (width, _) = size_of(path);
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let at = usize::try_from((y * width + x) * 3).unwrap();
    [out.stdout[at], out.stdout[at + 1], out.stdout[at + 2]]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_longer_than_two_to_one_is_cut_from_the_middle() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    // Green, with the left and right fifths (the longer side's) red.
    let wide = make(
        &dir,
        "w.png",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=green:s=1000x200:d=1",
            "-vf",
            "drawbox=x=0:y=0:w=200:h=200:color=red:t=fill,drawbox=x=800:y=0:w=200:h=200:color=red:t=fill",
            "-frames:v",
            "1",
        ],
    );
    let (_, blob) = committed(&server, &wide).await;
    let files = thumbnail_files(&server, &blob);
    assert_eq!(
        [size_of(&files[0]), size_of(&files[1])],
        [(256, 128), (512, 256)]
    );
    for (file, edge) in files.iter().zip([255, 511]) {
        for x in [0, edge] {
            let [r, g, _] = pixel(file, x, 64);
            assert!(
                g > 100 && r < 60,
                "{x} of {} shows the middle",
                file.display()
            );
        }
    }

    let tall = make(
        &dir,
        "t.png",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=green:s=200x1000:d=1",
            "-vf",
            "drawbox=x=0:y=0:w=200:h=200:color=red:t=fill,drawbox=x=0:y=800:w=200:h=200:color=red:t=fill",
            "-frames:v",
            "1",
        ],
    );
    let (_, blob) = committed(&server, &tall).await;
    let files = thumbnail_files(&server, &blob);
    assert_eq!(
        [size_of(&files[0]), size_of(&files[1])],
        [(128, 256), (256, 512)]
    );
    let [r, g, _] = pixel(&files[0], 64, 0);
    assert!(g > 100 && r < 60, "the top shows the middle");
    let [r, g, _] = pixel(&files[0], 64, 255);
    assert!(g > 100 && r < 60, "the bottom shows the middle");
}

#[tokio::test(flavor = "multi_thread")]
async fn exif_orientation_is_applied() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let turned = jpeg_with_exif(
        &dir,
        "o.jpg",
        vec![(exif::Tag::Orientation, exif::Value::Short(vec![6]))],
    );
    assert_eq!(
        sizes_of_thumbnails(&server, &turned).await,
        [(48, 64), (48, 64)]
    );
}

fn video(dir: &Scratch, name: &str, seconds: &str) -> Vec<u8> {
    make(
        dir,
        name,
        &[
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc=size=320x240:rate=10:duration={seconds}"),
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ],
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_video_gets_a_poster_frame_even_when_shorter_than_the_moment_it_is_taken() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    assert_eq!(
        sizes_of_thumbnails(&server, &video(&dir, "a.mp4", "2")).await,
        [(256, 192), (320, 240)]
    );
    assert_eq!(
        sizes_of_thumbnails(&server, &video(&dir, "b.mp4", "0.5")).await,
        [(256, 192), (320, 240)]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_avif_original_is_decoded_by_ffmpeg() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let avif = make(
        &dir,
        "a.avif",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=1:duration=1",
            "-frames:v",
            "1",
        ],
    );
    assert_eq!(
        sizes_of_thumbnails(&server, &avif).await,
        [(256, 192), (320, 240)]
    );
}

/// A FLAC picture block holding `png`, which is how an Ogg file carries cover art (as
/// the base64 of this in a METADATA_BLOCK_PICTURE comment).
fn picture_block(png: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut block = Vec::new();
    block.extend(3u32.to_be_bytes()); // front cover
    block.extend(9u32.to_be_bytes());
    block.extend(b"image/png");
    block.extend(0u32.to_be_bytes()); // no description
    for value in [width, height, 24, 0] {
        block.extend(value.to_be_bytes());
    }
    block.extend(u32::try_from(png.len()).unwrap().to_be_bytes());
    block.extend(png);
    block
}

fn ogg_with_cover(dir: &Scratch, name: &str) -> Vec<u8> {
    let cover = png(dir, &format!("{name}.cover.png"), "300x300");
    let comment = format!(
        "METADATA_BLOCK_PICTURE={}",
        base64(&picture_block(&cover, 300, 300))
    );
    make(
        dir,
        name,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-c:a",
            "libvorbis",
            "-metadata",
            &comment,
        ],
    )
}

fn mp3_with_cover(dir: &Scratch, name: &str) -> Vec<u8> {
    png(dir, &format!("{name}.cover.png"), "300x300");
    let cover = dir.path().join(format!("{name}.cover.png"));
    make(
        dir,
        name,
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-i",
            cover.to_str().unwrap(),
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c:a",
            "libmp3lame",
            "-c:v",
            "png",
            "-disposition:v",
            "attached_pic",
        ],
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_gets_its_cover_art_and_without_cover_nothing() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    assert_eq!(
        sizes_of_thumbnails(&server, &mp3_with_cover(&dir, "c.mp3")).await,
        [(256, 256), (300, 300)]
    );
    assert_eq!(
        sizes_of_thumbnails(&server, &ogg_with_cover(&dir, "c.ogg")).await,
        [(256, 256), (300, 300)]
    );

    let plain = make(
        &dir,
        "p.ogg",
        &["-f", "lavfi", "-i", "sine=d=1", "-c:a", "libvorbis"],
    );
    let (_, blob) = committed(&server, &plain).await;
    assert!(thumbnail_files(&server, &blob).iter().all(|f| !f.exists()));
}

#[tokio::test(flavor = "multi_thread")]
async fn transparency_is_kept() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let rgba = make(
        &dir,
        "t.png",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=red@0.5:s=64x64:d=1,format=rgba",
            "-frames:v",
            "1",
        ],
    );
    let (_, blob) = committed(&server, &rgba).await;
    let files = thumbnail_files(&server, &blob);
    let found = streams(&files[0]);
    // ffprobe shows the alpha plane of an AVIF as a stream of its own, or in the format.
    assert!(
        found.len() > 1 || found[0].3.contains('a'),
        "an alpha plane: {found:?}"
    );
}

/// The alpha of the pixel at (`x`, `y`) in the AVIF at `path`, whose alpha plane is a
/// stream of its own.
fn avif_alpha(dir: &Scratch, path: &Path, x: u32, y: u32) -> u8 {
    let out = dir.path().join("thumbnail-rgba.png");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(path)
        .args(["-filter_complex", "[0:v:0][0:v:1]alphamerge,format=rgba"])
        .args(["-frames:v", "1"])
        .arg(&out)
        .status()
        .expect("ffmpeg is installed: these tests need it");
    assert!(status.success());
    image::open(out).unwrap().to_rgba8().get_pixel(x, y).0[3]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_thumbnail_of_an_avif_with_an_alpha_plane_keeps_its_transparency() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let rgba = dir.path().join("rgba.png");
    image::RgbaImage::from_pixel(512, 512, image::Rgba([200, 40, 40, 128]))
        .save(&rgba)
        .unwrap();
    let with_alpha = make(
        &dir,
        "alpha.avif",
        &[
            "-i",
            rgba.to_str().unwrap(),
            "-filter_complex",
            "[0:v]format=rgba,split[c][a];[c]format=yuv420p[cy];\
             [a]alphaextract,format=gray,setparams=colorspace=bt709[al]",
            "-map",
            "[cy]",
            "-map",
            "[al]",
            "-c:v",
            "libaom-av1",
            "-still-picture",
            "1",
        ],
    );
    let (_, blob) = committed(&server, &with_alpha).await;
    let files = thumbnail_files(&server, &blob);
    assert_eq!(size_of(&files[0]), (256, 256));
    let alpha = avif_alpha(&dir, &files[0], 128, 128);
    assert!((112..=144).contains(&alpha), "{alpha}");

    // The same picture without its alpha plane still makes both thumbnails.
    let plain = make(
        &dir,
        "plain.avif",
        &[
            "-i",
            rgba.to_str().unwrap(),
            "-vf",
            "format=yuv420p",
            "-c:v",
            "libaom-av1",
            "-still-picture",
            "1",
        ],
    );
    let (_, blob) = committed(&server, &plain).await;
    for file in thumbnail_files(&server, &blob) {
        assert!(file.is_file(), "{} exists", file.display());
    }
}

/// Queues a `thumbnails` job for `item`, waits for it, and answers its ID.
async fn thumbnails_again(server: &TestServer, item: &str) -> i64 {
    server
        .sql(
            "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES ('thumbnails', ?1, 0, 0)",
            vec![Sql::Text(json!({"item": item}).to_string())],
        )
        .await;
    // Nothing else enqueues meanwhile, so the last ID given is this job's.
    let job = server
        .sql_integer("SELECT seq FROM sqlite_sequence WHERE name = 'jobs'")
        .await;
    probed(server).await;
    job
}

#[tokio::test(flavor = "multi_thread")]
async fn running_again_leaves_the_files_and_says_nothing() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let (id, blob) = committed(&server, &png(&dir, "r.png", "320x240")).await;
    let files = thumbnail_files(&server, &blob);
    let before: Vec<_> = files
        .iter()
        .map(|f| std::fs::metadata(f).unwrap().modified().unwrap())
        .collect();
    let mut events = server.events(None).await;
    let job = thumbnails_again(&server, &id).await;
    let after: Vec<_> = files
        .iter()
        .map(|f| std::fs::metadata(f).unwrap().modified().unwrap())
        .collect();
    assert_eq!(before, after);
    loop {
        let event = events.data().await;
        if event["type"] == "job"
            && event["job"] == job
            && event["happened"]["state"] == "succeeded"
        {
            break;
        }
        assert!(
            !(event["type"] == "items_changed" && event["device"] == Value::Null),
            "{event}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn making_files_for_a_ready_item_publishes_nothing() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let (id, blob) = committed(&server, &png(&dir, "n.png", "320x240")).await;
    for file in thumbnail_files(&server, &blob) {
        std::fs::remove_file(file).unwrap();
    }
    let mut events = server.events(None).await;
    let job = thumbnails_again(&server, &id).await;
    assert!(
        thumbnail_files(&server, &blob)
            .iter()
            .all(|file| file.exists())
    );
    // A notice of the job's own would come before its end. The ready notice names the
    // committing device, and may still be on its way.
    loop {
        let event = events.data().await;
        if event["type"] == "job"
            && event["job"] == job
            && event["happened"]["state"] == "succeeded"
        {
            break;
        }
        assert!(
            !(event["type"] == "items_changed" && event["device"] == Value::Null),
            "{event}"
        );
    }
}

/// The next notice `events` carries.
async fn next_notice(events: &mut support::EventStream) -> Value {
    loop {
        let event = events.data().await;
        if event["type"] == "items_changed" {
            return event;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_item_whose_first_page_shares_a_blob_is_announced_too() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let device = server.get("/api/me").await.json()["device"]["id"].clone();
    let mut events = server.events(None).await;
    let shared = png(&dir, "shared.png", "320x240");
    let first = commit(&server, &shared, None).await;
    assert_eq!(next_notice(&mut events).await["items"], json!([first]));
    // Two pages, so the commit makes an item rather than finding the first: its
    // thumbnails job finds the files made already.
    let pages = [
        upload(&server, &shared, &[]).await,
        upload(&server, &png(&dir, "other.png", "64x64"), &[]).await,
    ];
    let reply = commit_body(&server, json!({"uploads": pages})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let second = reply.json()["item"].as_str().unwrap().to_owned();
    assert_ne!(second, first);
    assert_eq!(
        next_notice(&mut events).await,
        json!({
            "type": "items_changed", "items": [second], "places": ["all", "inbox"],
            "device": device,
        })
    );
}

/// Commits `files` as the pages of one item, waits for its jobs, and returns its ID and
/// each page's default version's blob.
async fn committed_pages(server: &TestServer, files: &[&[u8]]) -> (String, Vec<String>) {
    let mut uploads = Vec::new();
    for bytes in files {
        uploads.push(upload(server, bytes, &[]).await);
    }
    let reply = commit_body(server, json!({"uploads": uploads})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["item"].as_str().unwrap().to_owned();
    probed(server).await;
    let item = server.get(&format!("/api/items/{id}")).await.json();
    assert_eq!(item["processing"], false, "{item}");
    let blobs = item["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["versions"][0]["blob"].as_str().unwrap().to_owned())
        .collect();
    (id, blobs)
}

/// The status the API answers for each size of `blob`'s thumbnail of `item`.
async fn served(server: &TestServer, item: &str, blob: &str) -> [u16; 2] {
    let mut statuses = [0; 2];
    for (status, size) in statuses.iter_mut().zip([256, 512]) {
        *status = server
            .get(&format!("/api/items/{item}/files/{blob}/thumbnails/{size}"))
            .await
            .status;
    }
    statuses
}

#[tokio::test(flavor = "multi_thread")]
async fn every_page_of_an_item_gets_both_sizes() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let (first, second, third) = (
        png(&dir, "1.png", "64x48"),
        png(&dir, "2.png", "48x64"),
        png(&dir, "3.png", "64x64"),
    );
    let (id, blobs) = committed_pages(&server, &[&first, &second, &third]).await;
    assert_eq!(blobs.len(), 3);
    // Each page's are of its own picture.
    for (blob, shape) in blobs.iter().zip([(64, 48), (48, 64), (64, 64)]) {
        assert_eq!(
            served_shapes(&server, &dir, &id, blob).await,
            [shape, shape],
            "{blob}"
        );
    }
}

/// The size of each thumbnail of `blob` of `item` as the API serves it.
async fn served_shapes(
    server: &TestServer,
    dir: &Scratch,
    item: &str,
    blob: &str,
) -> [(u64, u64); 2] {
    let mut shapes = [(0, 0); 2];
    for (shape, size) in shapes.iter_mut().zip([256, 512]) {
        let reply = server
            .get(&format!("/api/items/{item}/files/{blob}/thumbnails/{size}"))
            .await;
        assert_eq!(reply.status, 200, "{blob} at {size}");
        let file = dir.path().join("served.avif");
        std::fs::write(&file, &reply.body).unwrap();
        *shape = size_of(&file);
    }
    shapes
}

#[tokio::test(flavor = "multi_thread")]
async fn running_again_makes_only_the_pages_thumbnails_that_are_missing() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let (first, second, third) = (
        png(&dir, "1.png", "64x48"),
        png(&dir, "2.png", "48x64"),
        png(&dir, "3.png", "64x64"),
    );
    let (id, blobs) = committed_pages(&server, &[&first, &second, &third]).await;
    let modified = |blob: &str| {
        thumbnail_files(&server, blob).map(|file| std::fs::metadata(file).unwrap().modified().ok())
    };
    let kept = [modified(&blobs[0]), modified(&blobs[2])];
    for file in thumbnail_files(&server, &blobs[1]) {
        std::fs::remove_file(file).unwrap();
    }
    thumbnails_again(&server, &id).await;
    assert!(
        thumbnail_files(&server, &blobs[1])
            .iter()
            .all(|file| file.is_file())
    );
    assert_eq!([modified(&blobs[0]), modified(&blobs[2])], kept);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_with_no_picture_leaves_the_other_pages_their_thumbnails() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let sound = make(
        &dir,
        "p.ogg",
        &["-f", "lavfi", "-i", "sine=d=1", "-c:a", "libvorbis"],
    );
    let (first, third) = (png(&dir, "1.png", "64x48"), png(&dir, "3.png", "48x64"));
    let (id, blobs) = committed_pages(&server, &[&first, &sound, &third]).await;
    assert_eq!(served(&server, &id, &blobs[0]).await, [200, 200]);
    assert_eq!(served(&server, &id, &blobs[1]).await, [404, 404]);
    assert_eq!(served(&server, &id, &blobs[2]).await, [200, 200]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_converted_page_gets_its_thumbnails_whichever_page_it_is() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let first = png(&dir, "1.png", "64x48");
    // A linear EXR becomes a PNG of sRGB samples: its grey is about 188 there, and about
    // 128 read from the EXR itself.
    let exr = make(
        &dir,
        "2.exr",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=0x808080:size=16x8",
            "-frames:v",
            "1",
            "-pix_fmt",
            "gbrpf32le",
        ],
    );
    // AC-3 becomes Opus, which carries no picture: the original's cover is used.
    png(&dir, "cover.png", "300x300");
    let cover = dir.path().join("cover.png");
    let sound = make(
        &dir,
        "3.m4a",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-i",
            cover.to_str().unwrap(),
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c:a",
            "ac3",
            "-c:v",
            "png",
            "-disposition:v",
            "attached_pic",
        ],
    );
    let (id, blobs) = committed_pages(&server, &[&first, &exr, &sound]).await;
    let item = server.get(&format!("/api/items/{id}")).await.json();
    for page in [1, 2] {
        let versions = item["pages"][page]["versions"].as_array().unwrap();
        assert_eq!(versions.len(), 2, "converted: {item}");
    }
    for blob in &blobs {
        assert_eq!(served(&server, &id, blob).await, [200, 200], "{blob}");
    }
    let [red, _, _] = pixel(&thumbnail_files(&server, &blobs[1])[0], 8, 4);
    assert!(
        (175..=200).contains(&red),
        "made of the conversion, not {red}"
    );
    // The sound's are of its original's cover, which is square.
    assert_eq!(
        served_shapes(&server, &dir, &id, &blobs[2]).await,
        [(256, 256), (300, 300)]
    );
}

/// What a page's thumbnails cost, measured by hand: it is slow and its numbers belong to
/// a machine. Run it in release mode:
///
/// ```text
/// cargo test --release -p hoard-server --test thumbnails -- --ignored --nocapture
/// ```
///
/// One item of 100 different 12 MP JPEGs, `ffmpeg`'s `testsrc2` with noise. They are no
/// photographs, whose detail takes more time to encode and more bytes.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "encodes a hundred 12 MP pictures; run by hand"]
async fn what_a_page_costs() {
    const PAGES: usize = 100;
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("testsrc2=size=4000x3000:rate=1:duration={PAGES}"))
        .args(["-vf", "noise=alls=20:allf=t+u", "-q:v", "3"])
        .arg(dir.path().join("%03d.jpg"))
        .status()
        .expect("ffmpeg is installed: these tests need it");
    assert!(status.success(), "ffmpeg made the pictures");
    let mut uploads = Vec::new();
    let mut jpeg_bytes = 0;
    for n in 1..=PAGES {
        let bytes = std::fs::read(dir.path().join(format!("{n:03}.jpg"))).unwrap();
        jpeg_bytes += bytes.len();
        uploads.push(upload(&server, &bytes, &[]).await);
    }
    let reply = commit_body(&server, json!({"uploads": uploads})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["item"].as_str().unwrap().to_owned();

    let running = "SELECT count(*) FROM jobs WHERE kind = 'thumbnails' AND state = 'running'";
    let waiting = async {
        let mut started = None;
        loop {
            let failed = server
                .sql_integer("SELECT count(*) FROM jobs WHERE state = 'failed'")
                .await;
            assert_eq!(failed, 0, "a job failed");
            if started.is_none() && server.sql_integer(running).await == 1 {
                started = Some(std::time::Instant::now());
            }
            if server.sql_integer("SELECT count(*) FROM jobs").await == 0 {
                return started.expect("the job was seen running").elapsed();
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing times a job; the bound around the loop ends it"
            )]
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let took = tokio::time::timeout(Duration::from_secs(1200), waiting)
        .await
        .expect("the job finished");

    let item = server.get(&format!("/api/items/{id}")).await.json();
    let mut bytes = [Vec::new(), Vec::new()];
    for page in item["pages"].as_array().unwrap() {
        let blob = page["versions"][0]["blob"].as_str().unwrap();
        for (sizes, file) in bytes.iter_mut().zip(thumbnail_files(&server, blob)) {
            sizes.push(std::fs::metadata(file).unwrap().len());
        }
    }
    println!(
        "{PAGES} pages, {:.2} MB of JPEG each: the job took {took:?}, {:?} a page",
        jpeg_bytes as f64 / PAGES as f64 / 1e6,
        took / PAGES as u32,
    );
    for (size, sizes) in [256, 512].iter().zip(&mut bytes) {
        sizes.sort();
        let total: u64 = sizes.iter().sum();
        println!(
            "{size} px: {:.1} KiB a page, {:.1} to {:.1}",
            total as f64 / PAGES as f64 / 1024.0,
            sizes[0] as f64 / 1024.0,
            sizes[PAGES - 1] as f64 / 1024.0,
        );
    }
}
