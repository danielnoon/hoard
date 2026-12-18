//! The `probe` job through the API: a file is committed, read by `ffprobe` (and a photo's
//! EXIF), and the item shows what it found (docs/design/server.md#derivatives). The media
//! is made at test time with `ffmpeg`, which these tests need.

mod support;

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use hoard_server::blobs::BlobId;
use hoard_server::thumbnails::Size;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use rusqlite::types::Value as Sql;
use serde_json::{Value, json};
use support::{Reply, Scratch, TestServer};
use tokio::net::UnixStream;

const OFFSET_TYPE: &str = "application/offset+octet-stream";

/// How long a test waits for a job.
const JOB_WAIT: Duration = Duration::from_secs(20);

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

fn ascii(text: &str) -> exif::Value {
    exif::Value::Ascii(vec![text.as_bytes().to_vec()])
}

/// A raw HTTP request over the server's socket.
async fn raw(
    server: &TestServer,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> Reply {
    let stream = UnixStream::connect(server.socket()).await.unwrap();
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

/// Queues another probe of `item`, as a commit would, waits for it, and answers its ID.
async fn probe_again(server: &TestServer, item: &str, zone: Option<&str>) -> i64 {
    let payload = json!({"item": item, "time_zone": zone}).to_string();
    server
        .sql(
            "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES ('probe', ?1, 0, 0)",
            vec![Sql::Text(payload)],
        )
        .await;
    // Nothing else enqueues meanwhile, so the last ID given is this job's.
    let job = server
        .sql_integer("SELECT seq FROM sqlite_sequence WHERE name = 'jobs'")
        .await;
    probed(server).await;
    job
}

async fn item(server: &TestServer, id: &str) -> Value {
    let reply = server.get(&format!("/api/items/{id}")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

/// The one version of the item's one page.
fn version(item: &Value) -> &Value {
    &item["pages"][0]["versions"][0]
}

/// Milliseconds since the Unix epoch of an RFC 3339 moment.
fn at(moment: &str) -> i64 {
    moment.parse::<jiff::Timestamp>().unwrap().as_millisecond()
}

#[tokio::test(flavor = "multi_thread")]
async fn each_file_is_read_for_its_kind_media_type_size_and_duration() {
    let server = TestServer::start().await;
    let dir = Scratch::new();

    // No filetype, no extension: committed as `image`, the guess's fallback.
    let png = commit(&server, &picture(&dir, "a.png", 1), None).await;
    let png = item(&server, &png).await;
    assert_eq!(png["kind"], "image");
    let v = version(&png);
    assert_eq!(v["media_type"], "image/png");
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(64), Some(48))
    );
    assert_eq!(v["duration_ms"], Value::Null);

    let mp4 = make(
        &dir,
        "a.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=5:duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-shortest",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
        ],
    );
    let mp4 = item(&server, &commit(&server, &mp4, None).await).await;
    assert_eq!(mp4["kind"], "video");
    let v = version(&mp4);
    assert_eq!(v["media_type"], "video/mp4");
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(64), Some(48))
    );
    let ms = v["duration_ms"].as_u64().expect("a video has a duration");
    assert!((900..=1100).contains(&ms), "{ms}");

    let ogg = make(
        &dir,
        "a.ogg",
        &["-f", "lavfi", "-i", "sine=d=1", "-c:a", "libvorbis"],
    );
    let ogg = item(&server, &commit(&server, &ogg, None).await).await;
    assert_eq!(ogg["kind"], "audio");
    let v = version(&ogg);
    assert_eq!(v["media_type"], "audio/ogg");
    assert_eq!(
        (v["width"].clone(), v["height"].clone()),
        (Value::Null, Value::Null)
    );
    let ms = v["duration_ms"].as_u64().expect("audio has a duration");
    assert!((900..=1100).contains(&ms), "{ms}");

    let animated = item(
        &server,
        &commit(&server, &picture(&dir, "3.gif", 3), None).await,
    )
    .await;
    assert_eq!(animated["kind"], "animation");
    assert_eq!(version(&animated)["media_type"], "image/gif");
    // An AVIF is an MP4 to ffprobe; its brand says it is a picture.
    let avif = item(
        &server,
        &commit(&server, &picture(&dir, "1.avif", 1), None).await,
    )
    .await;
    assert_eq!(avif["kind"], "image");
    let v = version(&avif);
    assert_eq!(v["media_type"], "image/avif");
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(64), Some(48))
    );
    assert_eq!(v["duration_ms"], Value::Null);

    // ffprobe reports an animated WebP as 0 by 0 with no frame count; its header says more.
    let webp = make(
        &dir,
        "3.webp",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=5:duration=1",
            "-frames:v",
            "3",
            "-c:v",
            "libwebp",
            "-loop",
            "0",
        ],
    );
    let webp = item(&server, &commit(&server, &webp, None).await).await;
    assert_eq!(webp["kind"], "animation");
    let v = version(&webp);
    assert_eq!(v["media_type"], "image/webp");
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(64), Some(48))
    );

    let still = item(
        &server,
        &commit(&server, &picture(&dir, "1.gif", 1), None).await,
    )
    .await;
    assert_eq!(still["kind"], "image");
    assert_eq!(version(&still)["media_type"], "image/gif");
}

#[tokio::test(flavor = "multi_thread")]
async fn embedded_tags_fill_the_empty_title_artist_and_date() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let ogg = make(
        &dir,
        "t.ogg",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-c:a",
            "libvorbis",
            "-metadata",
            "title=Song",
            "-metadata",
            "artist=Band",
            "-metadata",
            "date=2019",
        ],
    );
    let ogg = item(&server, &commit(&server, &ogg, Some("Europe/Berlin")).await).await;
    assert_eq!(ogg["title"], "Song");
    assert_eq!(ogg["artist"], "Band");
    // 2019-01-01 00:00 in Berlin, in winter time.
    assert_eq!(ogg["content_at"], at("2018-12-31T23:00:00+00:00"));

    let mp4 = make(
        &dir,
        "t.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=5:duration=1",
            "-c:v",
            "libx264",
            "-metadata",
            "creation_time=2020-05-01T10:00:00Z",
        ],
    );
    let mp4 = item(&server, &commit(&server, &mp4, Some("Asia/Tokyo")).await).await;
    assert_eq!(mp4["content_at"], at("2020-05-01T10:00:00+00:00"));
    assert_eq!(mp4["title"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_photos_exif_date_is_read_in_the_commits_zone_unless_it_has_an_offset() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let taken = |note: &str| {
        vec![
            (exif::Tag::DateTimeOriginal, ascii("2021:06:15 12:00:00")),
            // Makes the bytes differ, so that each is its own item.
            (exif::Tag::ImageDescription, ascii(note)),
        ]
    };

    let berlin = jpeg_with_exif(&dir, "b.jpg", taken("berlin"));
    let berlin = item(
        &server,
        &commit(&server, &berlin, Some("Europe/Berlin")).await,
    )
    .await;
    assert_eq!(berlin["content_at"], at("2021-06-15T10:00:00+00:00"));
    assert_eq!(berlin["kind"], "image");
    assert_eq!(version(&berlin)["media_type"], "image/jpeg");

    let none = jpeg_with_exif(&dir, "n.jpg", taken("none"));
    let none = item(&server, &commit(&server, &none, None).await).await;
    assert_eq!(none["content_at"], at("2021-06-15T12:00:00+00:00"));

    let mut with_offset = taken("offset");
    with_offset.push((exif::Tag::OffsetTimeOriginal, ascii("-05:00")));
    let with_offset = jpeg_with_exif(&dir, "o.jpg", with_offset);
    let with_offset = item(
        &server,
        &commit(&server, &with_offset, Some("Europe/Berlin")).await,
    )
    .await;
    assert_eq!(with_offset["content_at"], at("2021-06-15T17:00:00+00:00"));

    // Turned a quarter, a photo's width and height trade places.
    let mut turned = taken("turned");
    turned.push((exif::Tag::Orientation, exif::Value::Short(vec![6])));
    let turned = jpeg_with_exif(&dir, "t.jpg", turned);
    let turned = item(&server, &commit(&server, &turned, None).await).await;
    let v = version(&turned);
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(48), Some(64))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_field_already_set_is_kept_and_a_second_probe_changes_nothing() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let ogg = make(
        &dir,
        "k.ogg",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-c:a",
            "libvorbis",
            "-metadata",
            "title=Song",
            "-metadata",
            "artist=Band",
        ],
    );
    let id = commit(&server, &ogg, None).await;
    let probed_once = item(&server, &id).await;
    assert_eq!(probed_once["title"], "Song");
    // The probe is not an edit.
    assert_eq!(probed_once["changed_at"], probed_once["added_at"]);
    assert_eq!(probed_once["changed_by"], probed_once["added_by"]);

    // A title set by hand, an artist emptied: the probe keeps the one, refills the other.
    let patched = server
        .send(
            Method::PATCH,
            &format!("/api/items/{id}/fields"),
            json!({"set": [{"key": "title", "value": "Mine"}], "clear": ["artist"]}),
        )
        .await;
    assert_eq!(patched.status, 204, "{patched:?}");
    let before = item(&server, &id).await;
    probe_again(&server, &id, None).await;
    let after = item(&server, &id).await;
    assert_eq!(after["title"], "Mine");
    assert_eq!(after["artist"], "Band");
    assert_eq!(after["changed_at"], before["changed_at"]);
    assert_eq!(after["changed_by"], before["changed_by"]);

    // Run again, nothing is left to fill: the item is equal.
    probe_again(&server, &id, None).await;
    assert_eq!(item(&server, &id).await, after);
}

/// Uploads each of `pages` with a name, commits them as the pages of one item, and
/// waits for the end of its probe, and of its thumbnails when `ready`; the item's ID and
/// the notices the stream carried meanwhile.
async fn commit_pages(
    server: &TestServer,
    events: &mut support::EventStream,
    pages: &[&[u8]],
    ready: bool,
) -> (String, Vec<Value>) {
    let mut uploads = Vec::new();
    for page in pages {
        uploads.push(upload(server, page, &[("filename", "file.png")]).await);
    }
    let reply = commit_body(server, json!({"uploads": uploads})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let kinds: &[&str] = if ready {
        &["probe", "thumbnails"]
    } else {
        &["probe"]
    };
    let notices = notices_until(events, kinds).await;
    (reply.json()["item"].as_str().unwrap().to_owned(), notices)
}

/// Asserts that the stream was told of the item's refusal as not media, naming this
/// server's device, and of nothing else; that the item is gone with that reason; and
/// that the row and the file of each of `bytes` went with it.
async fn refused(server: &TestServer, (id, notices): (String, Vec<Value>), bytes: &[&[u8]]) {
    let device = server.get("/api/me").await.json()["device"]["id"].clone();
    assert_eq!(
        notices,
        vec![json!({"type": "item_refused", "item": id, "reason": "not_media", "device": device})]
    );
    let reply = server.get(&format!("/api/items/{id}")).await;
    assert_eq!(reply.status, 410, "{reply:?}");
    assert_eq!(reply.json()["code"], "not_media", "{reply:?}");
    for bytes in bytes {
        let blob = BlobId::of(bytes);
        let rows = server
            .sql_integer(&format!("SELECT count(*) FROM blobs WHERE id = '{blob}'"))
            .await;
        assert_eq!(rows, 0, "{blob}");
        assert!(server.state().blobs.local_path(&blob).is_none(), "{blob}");
    }
}

/// Asserts that the item is ready with both thumbnails of its first page.
async fn ready_with_thumbnails(server: &TestServer, id: &str, first: &[u8]) {
    let found = item(server, id).await;
    assert_eq!(found["processing"], false, "{found}");
    let blob = BlobId::of(first);
    for size in Size::ALL {
        assert!(
            server.state().thumbnails.path(&blob, size).is_some(),
            "{size:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_with_no_picture_or_sound_and_one_ffprobe_cannot_read_are_refused() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mut events = server.events(None).await;
    let text = b"Notes to self: nothing here is a picture or a sound.\n".repeat(20);
    let noise: Vec<u8> = (0..4000u32).map(|n| (n * 7919 % 251) as u8).collect();
    for bytes in [&text[..], &noise] {
        let committed = commit_pages(&server, &mut events, &[bytes], false).await;
        refused(&server, committed, &[bytes]).await;
    }
    let png = picture(&dir, "kept.png", 1);
    let (id, _) = commit_pages(&server, &mut events, &[&png], true).await;
    ready_with_thumbnails(&server, &id, &png).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_of_a_picture_and_a_text_file_is_refused_whole() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mut events = server.events(None).await;
    let png = picture(&dir, "page.png", 1);
    let text = b"The second page is no picture.\n".repeat(20);
    let committed = commit_pages(&server, &mut events, &[&png, &text], false).await;
    refused(&server, committed, &[&png, &text]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_convertible_tiff_becomes_ready_with_its_thumbnails() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mut events = server.events(None).await;
    let tiff = make(
        &dir,
        "a.tiff",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=1:duration=1",
            "-frames:v",
            "1",
        ],
    );
    let (id, _) = commit_pages(&server, &mut events, &[&tiff], true).await;
    ready_with_thumbnails(&server, &id, &tiff).await;
    let found = item(&server, &id).await;
    assert_eq!(version(&found)["media_type"], "image/tiff");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_video_is_stored_in_the_shape_it_is_shown_in() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let source = |filter: &str| {
        let mut args = vec!["-f", "lavfi", "-i", "testsrc=size=64x48:rate=5:duration=1"];
        if !filter.is_empty() {
            args.extend(["-vf", filter]);
        }
        args.extend(["-c:v", "mpeg4", "-frames:v", "5"]);
        args.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let made = |name: &str, filter: &str| {
        let args = source(filter);
        make(
            &dir,
            name,
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        dir.path().join(name)
    };

    // A display matrix of 90 degrees, copied onto a plain video.
    let plain = made("plain.mp4", "");
    let turned = dir.path().join("turned.mp4");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-display_rotation", "90", "-i"])
        .arg(&plain)
        .args(["-c", "copy"])
        .arg(&turned)
        .status()
        .expect("ffmpeg is installed: these tests need it");
    assert!(status.success());
    let id = commit(&server, &std::fs::read(&turned).unwrap(), None).await;
    let turned_item = item(&server, &id).await;
    assert_eq!(version(&turned_item)["kind"], "video");
    assert_eq!(
        (
            version(&turned_item)["width"].as_u64(),
            version(&turned_item)["height"].as_u64()
        ),
        (Some(48), Some(64))
    );

    // A pixel shape of 2:1 doubles the width.
    let wide = made("wide.mp4", "setsar=2/1");
    let id = commit(&server, &std::fs::read(&wide).unwrap(), None).await;
    let item_wide = item(&server, &id).await;
    assert_eq!(
        (
            version(&item_wide)["width"].as_u64(),
            version(&item_wide)["height"].as_u64()
        ),
        (Some(128), Some(48))
    );
}

/// The notices `events` carries until the job `job` has succeeded.
async fn notices_until_job(events: &mut support::EventStream, job: i64) -> Vec<Value> {
    let mut notices = Vec::new();
    loop {
        let event = events.data().await;
        match event["type"].as_str().unwrap() {
            "items_changed" => notices.push(event),
            "job" if event["job"] == job && event["happened"]["state"] == "succeeded" => {
                return notices;
            }
            _ => {}
        }
    }
}

/// The notices `events` carries until a job of each of `kinds` has succeeded: changes to
/// items and refusals.
async fn notices_until(events: &mut support::EventStream, kinds: &[&str]) -> Vec<Value> {
    let mut waiting: Vec<&str> = kinds.to_vec();
    let mut notices = Vec::new();
    while !waiting.is_empty() {
        let event = events.data().await;
        match event["type"].as_str().unwrap() {
            "items_changed" | "item_refused" => notices.push(event),
            "job" if event["happened"]["state"] == "succeeded" => {
                if let Some(at) = waiting.iter().position(|kind| event["kind"] == *kind) {
                    waiting.remove(at);
                }
            }
            _ => {}
        }
    }
    notices
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_item_is_announced_once_when_ready_with_the_device_that_committed_it() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let device = server.get("/api/me").await.json()["device"]["id"].clone();
    let mut events = server.events(None).await;
    let png = picture(&dir, "e.png", 1);
    let upload = upload(&server, &png, &[]).await;
    let reply = commit_body(&server, json!({"uploads": [upload]})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["item"].as_str().unwrap().to_owned();
    // The probe changes the item, but it is processing until both jobs have ended: the
    // one notice is the second's, and the commit publishes none.
    assert_eq!(
        notices_until(&mut events, &["probe", "thumbnails"]).await,
        vec![json!({
            "type": "items_changed", "items": [id], "places": ["all", "inbox"], "device": device,
        })]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_probe_that_changed_a_ready_item_publishes_one_notice_and_one_that_did_not_none() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let id = commit_as(&server, &picture(&dir, "e.png", 1), &[], None).await;
    let mut events = server.events(None).await;
    server
        .sql("UPDATE versions SET width = NULL", Vec::new())
        .await;
    let job = probe_again(&server, &id, None).await;
    // The ready notice names the committing device, and may still be on its way; the
    // commit's own jobs' ends too, so this waits for the re-probe's.
    let by_the_server = |notices: Vec<Value>| -> Vec<Value> {
        notices
            .into_iter()
            .filter(|notice| notice["device"] == Value::Null)
            .collect()
    };
    assert_eq!(
        by_the_server(notices_until_job(&mut events, job).await),
        vec![json!({
            "type": "items_changed", "items": [id], "places": ["all", "inbox"], "device": null,
        })]
    );

    // Nothing left to change: the job runs, and says nothing.
    let job = probe_again(&server, &id, None).await;
    assert_eq!(
        by_the_server(notices_until_job(&mut events, job).await),
        Vec::<Value>::new()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_probe_that_changed_a_processing_item_publishes_nothing() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let id = server
        .add_item(
            support::ItemSpec::default()
                .bytes(&picture(&dir, "p.png", 1), None)
                .processing(),
        )
        .await;
    // Its thumbnails job waits, so the probe's end leaves it processing.
    server
        .sql(
            "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES ('thumbnails', ?1, ?2, 0)",
            vec![
                Sql::Text(json!({"item": id}).to_string()),
                Sql::Integer(i64::MAX / 2),
            ],
        )
        .await;
    let mut events = server.events(None).await;
    server
        .sql(
            "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES ('probe', ?1, 0, 0)",
            vec![Sql::Text(json!({"item": id}).to_string())],
        )
        .await;
    // A notice of the probe's would come before its end.
    assert_eq!(
        notices_until(&mut events, &["probe"]).await,
        Vec::<Value>::new()
    );
    let item = item(&server, &id.to_string()).await;
    assert_eq!(item["processing"], true);
    assert_ne!(version(&item)["width"], Value::Null, "the probe changed it");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_time_zone_the_server_does_not_know_is_refused_and_consumes_nothing() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let id = upload(&server, &picture(&dir, "z.png", 1), &[]).await;
    let refused = commit_body(
        &server,
        json!({"uploads": [id], "time_zone": "Mars/Olympus"}),
    )
    .await;
    assert_eq!(refused.status, 400, "{refused:?}");
    assert_eq!(refused.json()["code"], "invalid_request");
    // The upload is still there, and commits.
    let head = raw(
        &server,
        Method::HEAD,
        &format!("/api/uploads/{id}"),
        &[("tus-resumable", "1.0.0")],
        Vec::new(),
    )
    .await;
    assert_eq!(head.status, 200, "{head:?}");
    let accepted = commit_body(&server, json!({"uploads": [id], "time_zone": "UTC"})).await;
    assert_eq!(accepted.status, 201, "{accepted:?}");
}
