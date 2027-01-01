//! The `probe` job through the API: a file is committed, read by `ffprobe` (and a photo's
//! own metadata), and the item shows what it found (docs/design/server.md#derivatives).
//! The media is made at test time with `ffmpeg`, which these tests need, but for the
//! samples in `media/`.

mod support;

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use hoard_server::blobs::BlobId;
use hoard_server::local_endpoint;
use hoard_server::probe::Programs;
use hoard_server::thumbnails::Size;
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

    let mov = make(
        &dir,
        "a.mov",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=5:duration=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let mov = item(&server, &commit(&server, &mov, None).await).await;
    assert_eq!(mov["kind"], "video");
    // A MOV is outside the set, so it is converted; the original keeps its type.
    let original = mov["pages"][0]["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|version| version["media_type"] == "video/quicktime");
    assert!(original.is_some(), "{mov}");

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

/// The state of a page of `id`: its `state`, or the code it is gone with.
async fn page_state(server: &TestServer, id: &str, page: &Value) -> String {
    let reply = server.get(&format!("/api/items/{id}/pages/{page}")).await;
    let said = match reply.status {
        200 => "state",
        410 => "code",
        _ => panic!("{reply:?}"),
    };
    reply.json()[said].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_of_two_pictures_and_a_text_file_is_made_of_the_pictures() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let device = server.get("/api/me").await.json()["device"]["id"].clone();
    let mut events = server.events(None).await;
    let (first, second) = (picture(&dir, "a.png", 1), picture(&dir, "b.jpg", 1));
    let text = b"The second file is no picture.\n".repeat(20);
    let mut uploads = Vec::new();
    for file in [&first, &text, &second] {
        uploads.push(upload(&server, file, &[]).await);
    }
    let reply = commit_body(&server, json!({"uploads": uploads})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["item"].as_str().unwrap().to_owned();
    let pages = reply.json()["pages"].as_array().unwrap().clone();
    assert_eq!(pages.len(), 3);

    // The refusal first, then the item ready without that page.
    assert_eq!(
        notices_until(&mut events, &["probe", "thumbnails"]).await,
        vec![
            json!({
                "type": "page_refused", "item": id, "page": pages[1], "reason": "not_media",
                "device": device,
            }),
            json!({
                "type": "items_changed", "items": [id], "places": ["all", "inbox"],
                "device": device,
            }),
        ]
    );
    ready_with_thumbnails(&server, &id, &first).await;
    ready_with_thumbnails(&server, &id, &second).await;
    let found = item(&server, &id).await;
    let kept: Vec<_> = found["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| {
            let blob = page["versions"][0]["blob"].as_str().unwrap().to_owned();
            (page["id"].clone(), page["position"].clone(), blob)
        })
        .collect();
    assert_eq!(
        kept,
        [
            (
                pages[0].clone(),
                json!(0),
                BlobId::of(&first[..]).to_string()
            ),
            (
                pages[2].clone(),
                json!(1),
                BlobId::of(&second[..]).to_string()
            ),
        ]
    );
    let blob = BlobId::of(&text);
    let rows = server
        .sql_integer(&format!("SELECT count(*) FROM blobs WHERE id = '{blob}'"))
        .await;
    assert_eq!(rows, 0);
    assert!(server.state().blobs.local_path(&blob).is_none());
    for size in Size::ALL {
        assert!(server.state().thumbnails.path(&blob, size).is_none());
    }
    assert_eq!(page_state(&server, &id, &pages[0]).await, "joined");
    assert_eq!(page_state(&server, &id, &pages[1]).await, "not_media");
    assert_eq!(page_state(&server, &id, &pages[2]).await, "joined");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_of_no_file_that_is_fine_is_refused_whole_and_announced_once() {
    let server = TestServer::start().await;
    let mut events = server.events(None).await;
    let (a, b) = (b"No picture.\n".repeat(20), b"Nor this.\n".repeat(20));
    let committed = commit_pages(&server, &mut events, &[&a, &b], false).await;
    let id = committed.0.clone();
    refused(&server, committed, &[&a, &b]).await;
    for page in [1, 2] {
        assert_eq!(page_state(&server, &id, &json!(page)).await, "not_media");
    }
    let never = server.get(&format!("/api/items/{id}/pages/3")).await;
    assert_eq!(never.status, 404, "{never:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_items_fields_and_cover_come_from_its_first_page_that_is_fine() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let jpeg = picture(&dir, "cover.jpg", 1);
    let text = b"The first file is no media.\n".repeat(20);
    let song = sound_with_cover(&dir, "a.mp3", "libmp3lame", "cover.jpg", "Song");
    make_tag(&server, "Test Keyword 1", &[]).await;
    let photo = sample("photoshop.jpg");
    for (good, title, tags) in [
        (&song, "Song", vec![]),
        (&photo, "", vec!["Test Keyword 1"]),
    ] {
        let mut uploads = Vec::new();
        for file in [&text, good, &jpeg] {
            uploads.push(upload(&server, file, &[]).await);
        }
        let reply = commit_body(&server, json!({"uploads": uploads})).await;
        assert_eq!(reply.status, 201, "{reply:?}");
        let id = reply.json()["item"].as_str().unwrap().to_owned();
        probed(&server).await;
        let found = item(&server, &id).await;
        assert_eq!(found["pages"].as_array().unwrap().len(), 2, "{found}");
        assert_eq!(tag_names(&found), tags);
        if title.is_empty() {
            assert!(found["title"].is_string(), "{found}");
            assert!(found["content_at"].is_i64(), "{found}");
        } else {
            assert_eq!(found["title"], title);
            has_cover(&server, &id, &jpeg, "image/jpeg", "cover.jpg").await;
        }
    }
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
            "items_changed" | "item_refused" | "page_refused" => notices.push(event),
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

/// The bytes of a file in `media/`.
fn sample(name: &str) -> Vec<u8> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/media/");
    std::fs::read(format!("{folder}{name}")).unwrap()
}

/// Adds `bytes` as a processing item, runs its probe alone, in `zone`, and answers the
/// item with its page's `convertible`. A `convert` job of the item's that is not due
/// keeps the probe's end from enqueueing one, so that nothing changes it after.
async fn probed_alone(server: &TestServer, bytes: &[u8], zone: Option<&str>) -> (Value, bool) {
    let id = server
        .add_item(support::ItemSpec::default().bytes(bytes, None).processing())
        .await;
    server
        .sql(
            "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES ('convert', ?1, ?2, 0)",
            vec![
                Sql::Text(json!({"item": id, "page": 0}).to_string()),
                Sql::Integer(i64::MAX / 2),
            ],
        )
        .await;
    run_probe(server, &id.to_string(), zone).await;
    let blob = BlobId::of(bytes);
    let convertible = server
        .sql_integer(&format!(
            "SELECT convertible FROM versions WHERE blob_id = '{blob}'"
        ))
        .await;
    (item(server, &id.to_string()).await, convertible == 1)
}

/// Queues a probe of `item` and waits until it has succeeded.
async fn run_probe(server: &TestServer, item: &str, zone: Option<&str>) {
    let mut events = server.events(None).await;
    server
        .sql(
            "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES ('probe', ?1, 0, 0)",
            vec![Sql::Text(
                json!({"item": item, "time_zone": zone}).to_string(),
            )],
        )
        .await;
    notices_until(&mut events, &["probe"]).await;
}

fn size(version: &Value) -> (Option<u64>, Option<u64>) {
    (version["width"].as_u64(), version["height"].as_u64())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_photoshop_jpeg_gives_its_title_description_artist_and_date() {
    let server = TestServer::start().await;
    let id = commit(&server, &sample("photoshop.jpg"), None).await;
    let found = item(&server, &id).await;
    assert_eq!(
        found["title"],
        "Test document title string for metadata-extractor"
    );
    assert_eq!(
        found["description"],
        "Test description string for metadata-extractor"
    );
    // The whole of the XMP's: IPTC cuts it at 32 bytes.
    assert_eq!(found["artist"], "Test author string for metadata-extractor");
    assert_eq!(found["rating"], Value::Null);
    assert_eq!(found["content_at"], at("2015-06-29T18:15:36+01:00"));
}

/// Makes a tag named `name` with `aliases`; its ID.
async fn make_tag(server: &TestServer, name: &str, aliases: &[&str]) -> i64 {
    let made = server
        .send(Method::POST, "/api/tags", json!({"name": name}))
        .await;
    assert_eq!(made.status, 201, "{made:?}");
    let id = made.json()["id"].as_i64().unwrap();
    let changed = server
        .send(
            Method::PATCH,
            &format!("/api/tags/{id}"),
            json!({"add_aliases": aliases}),
        )
        .await;
    assert_eq!(changed.status, 200, "{changed:?}");
    id
}

/// Commits `photoshop.jpg` with the tag `chosen`, waits for it to be ready, and answers
/// the item's ID and the names of its tags.
async fn commit_tagged(server: &TestServer, chosen: i64) -> (String, Vec<String>) {
    let upload = upload(server, &sample("photoshop.jpg"), &[]).await;
    let reply = commit_body(server, json!({"uploads": [upload], "tags": [chosen]})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["item"].as_str().unwrap().to_owned();
    probed(server).await;
    let found = item(server, &id).await;
    assert_eq!(found["processing"], false);
    (id, tag_names(&found))
}

fn tag_names(item: &Value) -> Vec<String> {
    let tags = item["tags"].as_array().unwrap();
    tags.iter()
        .map(|tag| tag["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pictures_keywords_tag_it_with_the_tags_the_library_has() {
    let server = TestServer::start().await;
    let chosen = make_tag(&server, "Chosen", &[]).await;
    let first = make_tag(&server, "Test Keyword 1", &[]).await;
    make_tag(&server, "Second", &["TEST KEYWORD 2"]).await;
    let (id, tags) = commit_tagged(&server, chosen).await;
    assert_eq!(tags, ["Chosen", "Second", "Test Keyword 1"]);

    // A ready item is not tagged again, with a tag removed since.
    let removed = server
        .send(
            Method::PATCH,
            &format!("/api/items/{id}/tags"),
            json!({"remove": [first]}),
        )
        .await;
    assert_eq!(removed.status, 200, "{removed:?}");
    let before = item(&server, &id).await;
    probe_again(&server, &id, None).await;
    assert_eq!(item(&server, &id).await, before);
    assert_eq!(tag_names(&before), ["Chosen", "Second"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_first_pages_keywords_tag_an_item() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    make_tag(&server, "Test Keyword 1", &[]).await;
    let first = upload(&server, &picture(&dir, "a.png", 1), &[]).await;
    let second = upload(&server, &sample("photoshop.jpg"), &[]).await;
    let reply = commit_body(&server, json!({"uploads": [first, second]})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["item"].as_str().unwrap().to_owned();
    probed(&server).await;
    let found = item(&server, &id).await;
    assert_eq!(found["processing"], false);
    assert_eq!(found["pages"].as_array().unwrap().len(), 2);
    assert_eq!(tag_names(&found), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_keywords_tag_is_the_adders_and_no_edit_of_the_item() {
    let server = TestServer::start().await;
    make_tag(&server, "Test Keyword 1", &[]).await;
    let id = server
        .add_item(
            support::ItemSpec::default()
                .bytes(&sample("photoshop.jpg"), None)
                .processing(),
        )
        .await
        .to_string();
    // A changed date the probe's moment cannot be.
    server
        .sql("UPDATE items SET changed_at = 5", Vec::new())
        .await;
    let before = item(&server, &id).await;
    probe_again(&server, &id, None).await;
    let found = item(&server, &id).await;
    assert_eq!(tag_names(&found), ["Test Keyword 1"]);
    assert_eq!(found["changed_at"], before["changed_at"]);
    assert_eq!(found["changed_by"], before["changed_by"]);
    let adders = server
        .sql_integer(
            "SELECT count(*) FROM item_tags JOIN items ON items.id = item_tags.item_id \
             WHERE item_tags.added_by = items.added_by",
        )
        .await;
    assert_eq!(adders, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_keyword_that_is_no_tag_makes_none() {
    let server = TestServer::start().await;
    let chosen = make_tag(&server, "Chosen", &[]).await;
    let (_, tags) = commit_tagged(&server, chosen).await;
    assert_eq!(tags, ["Chosen"]);
    assert_eq!(server.sql_integer("SELECT count(*) FROM tags").await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_iphones_heic_has_the_size_of_its_picture_and_not_of_a_tile() {
    let server = TestServer::start().await;
    let (found, convertible) =
        probed_alone(&server, &sample("iphone.heic"), Some("Europe/Berlin")).await;
    let v = version(&found);
    assert_eq!(v["kind"], "image");
    assert_eq!(v["media_type"], "image/heic");
    assert_eq!(size(v), (Some(3024), Some(4032)));
    assert!(convertible);
    // Its EXIF gives an offset, so the zone is not used.
    assert_eq!(found["content_at"], at("2020-05-04T18:39:11-04:00"));
    for field in ["title", "description", "artist", "rating"] {
        assert_eq!(found[field], Value::Null, "{field}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heif_is_turned_by_its_irot_and_not_by_its_exif_orientation() {
    let server = TestServer::start().await;
    let iphone = sample("iphone.heic");
    // Its `irot` box, angle 0, and its EXIF orientation, 1.
    let irot = iphone.windows(4).position(|w| w == b"irot").unwrap() + 4;
    let tag = [0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01];
    let orientation = iphone.windows(8).position(|w| w == tag).unwrap() + 9;
    assert_eq!((iphone[irot], iphone[orientation]), (0, 1));

    let mut turned = iphone.clone();
    turned[irot] = 1;
    let mut exif_only = iphone;
    exif_only[orientation] = 6;
    for (bytes, shape) in [(turned, (4032, 3024)), (exif_only, (3024, 4032))] {
        let (found, _) = probed_alone(&server, &bytes, None).await;
        assert_eq!(size(version(&found)), (Some(shape.0), Some(shape.1)));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_avif_and_a_heif_sequence_are_animations() {
    let server = TestServer::start().await;
    let avif = sample("sequence.avif");
    let mut heif = avif.clone();
    assert_eq!(&heif[8..12], b"avis");
    heif[8..12].copy_from_slice(b"msf1");
    for (bytes, media_type) in [(avif, "image/avif"), (heif, "image/heif-sequence")] {
        let (found, convertible) = probed_alone(&server, &bytes, None).await;
        let v = version(&found);
        assert_eq!(v["kind"], "animation", "{media_type}");
        assert_eq!(v["media_type"], media_type);
        assert_eq!(size(v), (Some(150), Some(150)), "{media_type}");
        assert!(convertible, "{media_type}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_matroska_file_of_no_known_codec_is_a_video_to_convert() {
    let server = TestServer::start().await;
    let (found, convertible) = probed_alone(&server, &sample("libwebm.mkv"), None).await;
    let v = version(&found);
    assert_eq!(v["kind"], "video");
    assert_eq!(v["media_type"], "video/x-matroska");
    assert_eq!(size(v), (Some(320), Some(180)));
    assert!(convertible);
}

/// `jpeg` with an XMP packet of these properties, as attributes, after its start.
fn jpeg_with_xmp(jpeg: &[u8], properties: &str) -> Vec<u8> {
    let xmp = format!(
        "http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x='adobe:ns:meta/'>\
         <rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description xmlns:dc='http://purl.org/dc/elements/1.1/' \
         xmlns:xmp='http://ns.adobe.com/xap/1.0/' {properties}/></rdf:RDF></x:xmpmeta>"
    );
    let length = u16::try_from(2 + xmp.len()).unwrap().to_be_bytes();
    [
        &jpeg[..2],
        &[0xFF, 0xE1, length[0], length[1]],
        xmp.as_bytes(),
        &jpeg[2..],
    ]
    .concat()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_description_and_a_rating_set_before_the_probe_ends_are_kept() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let jpeg = jpeg_with_xmp(
        &picture(&dir, "r.jpg", 1),
        "dc:title='Harbour' dc:description='At dusk' xmp:Rating='4'",
    );
    // Not touched, they are the file's.
    let id = commit(&server, &jpeg, None).await;
    let found = item(&server, &id).await;
    assert_eq!(found["title"], "Harbour");
    assert_eq!(found["description"], "At dusk");
    assert_eq!(found["rating"], 4);

    let by_hand = server
        .add_item(support::ItemSpec::default().bytes(&jpeg, None).processing())
        .await
        .to_string();
    let patched = server
        .send(
            Method::PATCH,
            &format!("/api/items/{by_hand}/fields"),
            json!({"set": [{"key": "description", "value": "Mine"}, {"key": "rating", "value": 2}]}),
        )
        .await;
    assert_eq!(patched.status, 204, "{patched:?}");
    probe_again(&server, &by_hand, None).await;
    let kept = item(&server, &by_hand).await;
    assert_eq!(kept["title"], "Harbour");
    assert_eq!(kept["description"], "Mine");
    assert_eq!(kept["rating"], 2);
    // Again, as a ready item: nothing changes.
    probe_again(&server, &by_hand, None).await;
    assert_eq!(item(&server, &by_hand).await, kept);
}

/// An XMP packet of a title, a date and the keyword `Heron`.
const XMP: &[u8] = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'>\
    <rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
    <rdf:Description xmlns:dc='http://purl.org/dc/elements/1.1/' \
    xmlns:xmp='http://ns.adobe.com/xap/1.0/' dc:title='Harbour' xmp:CreateDate='2004'>\
    <dc:subject><rdf:Bag><rdf:li>Heron</rdf:li></rdf:Bag></dc:subject>\
    </rdf:Description></rdf:RDF></x:xmpmeta>";

#[tokio::test(flavor = "multi_thread")]
async fn a_videos_and_an_animations_xmp_fill_the_item_and_tag_it() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    make_tag(&server, "Heron", &[]).await;
    let source = ["-f", "lavfi", "-i", "testsrc=size=64x48:rate=5:duration=1"];

    let mut mp4 = make(
        &dir,
        "x.mp4",
        &[
            &source[..],
            &["-c:v", "libx264", "-pix_fmt", "yuv420p"],
            &["-metadata", "creation_time=2011-02-03T04:05:06Z"],
        ]
        .concat(),
    );
    // A `uuid` box of XMP at its end.
    let uuid = *b"\xBE\x7A\xCF\xCB\x97\xA9\x42\xE8\x9C\x71\x99\x94\x91\xE3\xAF\xAC";
    let size = u32::try_from(8 + uuid.len() + XMP.len()).unwrap();
    mp4.extend([&size.to_be_bytes(), &b"uuid"[..], &uuid, XMP].concat());

    let gif = make(&dir, "x.gif", &source);
    // The XMP extension after the header, the logical screen and the palette.
    let palette = 3 << ((gif[10] & 7) + 1);
    assert_ne!(gif[10] & 0x80, 0);
    let trailer: Vec<u8> = [1].into_iter().chain((0..=255).rev()).chain([0]).collect();
    let mut with_xmp = gif[..13 + palette].to_vec();
    with_xmp.extend(b"\x21\xFF\x0BXMP DataXMP");
    with_xmp.extend(XMP);
    with_xmp.extend(trailer);
    with_xmp.extend(&gif[13 + palette..]);

    for (bytes, kind, date) in [
        // The container dates a video better than its XMP does.
        (mp4, "video", "2011-02-03T04:05:06Z"),
        (with_xmp, "animation", "2004-01-01T00:00:00Z"),
    ] {
        let id = commit(&server, &bytes, None).await;
        let found = item(&server, &id).await;
        assert_eq!(found["kind"], kind);
        assert_eq!(found["title"], "Harbour", "{kind}");
        assert_eq!(found["content_at"], at(date), "{kind}");
        assert_eq!(tag_names(&found), ["Heron"], "{kind}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_files_long_texts_are_cut_at_their_bound() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let line = "é".repeat(999);
    // The bound ends in the spaces, which are trimmed off.
    let title = format!("title={line} é");
    let artist = format!("artist={}", "a".repeat(1001));
    let album = format!("album={}", "b".repeat(1001));
    let description = format!("description={}", "d".repeat(10_001));
    let bytes = sound(
        &dir,
        "long.mp3",
        "libmp3lame",
        &[
            "-metadata",
            &title,
            "-metadata",
            &artist,
            "-metadata",
            &album,
            "-metadata",
            &description,
        ],
    );
    let id = commit(&server, &bytes, None).await;
    let found = item(&server, &id).await;
    assert_eq!(found["title"], line);
    assert_eq!(found["artist"], "a".repeat(1000));
    assert_eq!(found["album"], "b".repeat(1000));
    assert_eq!(found["description"], "d".repeat(10_000));
}

/// A second of sound `name` with `codec`, and `tags` as ffmpeg's options.
fn sound(dir: &Scratch, name: &str, codec: &str, tags: &[&str]) -> Vec<u8> {
    let mut args = vec!["-f", "lavfi", "-i", "sine=d=1", "-c:a", codec];
    args.extend(tags);
    make(dir, name, &args)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sounds_album_tag_fills_the_album_and_a_videos_fills_nothing() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let tag = ["-metadata", "album=Tides"];
    // A title beside the album shows that the probe read the tags.
    let title = ["-metadata", "title=Song"];
    for (name, codec) in [
        ("a.mp3", "libmp3lame"),
        ("a.m4a", "aac"),
        ("a.flac", "flac"),
    ] {
        let bytes = sound(&dir, name, codec, &tag);
        let id = commit(&server, &bytes, None).await;
        assert_eq!(item(&server, &id).await["album"], "Tides", "{name}");
    }

    let video = make(
        &dir,
        "a.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=5:duration=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            tag[0],
            tag[1],
            title[0],
            title[1],
        ],
    );
    assert_eq!(format_tag(&dir, "a.mp4", "album"), "Tides");
    let id = commit(&server, &video, None).await;
    let found = item(&server, &id).await;
    assert_eq!(found["title"], "Song");
    assert_eq!(found["album"], Value::Null);

    // Set by hand before the probe ends.
    let mp3 = sound(&dir, "b.mp3", "libmp3lame", &[tag, title].concat());
    let by_hand = server
        .add_item(support::ItemSpec::default().bytes(&mp3, None).processing())
        .await
        .to_string();
    let patched = server
        .send(
            Method::PATCH,
            &format!("/api/items/{by_hand}/fields"),
            json!({"set": [{"key": "album", "value": "Mine"}]}),
        )
        .await;
    assert_eq!(patched.status, 204, "{patched:?}");
    probe_again(&server, &by_hand, None).await;
    let found = item(&server, &by_hand).await;
    assert_eq!(found["title"], "Song");
    assert_eq!(found["album"], "Mine");
}

/// What `ffprobe` reads as the tag `key` of the file `name` in `dir`.
fn format_tag(dir: &Scratch, name: &str, key: &str) -> String {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries"])
        .arg(format!("format_tags={key}"))
        .args(["-of", "default=noprint_wrappers=1:nokey=1"])
        .arg(dir.path().join(name))
        .output()
        .expect("ffprobe is installed");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// The same, with the picture in the file `cover` of `dir` as its cover.
fn sound_with_cover(dir: &Scratch, name: &str, codec: &str, cover: &str, title: &str) -> Vec<u8> {
    let cover = dir.path().join(cover);
    let title = format!("title={title}");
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
            codec,
            "-c:v",
            "copy",
            "-disposition:v",
            "attached_pic",
            "-metadata",
            &title,
        ],
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_videos_and_a_sounds_description_tag_fills_the_description() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let tag = ["-metadata", "description=By the sea"];
    let video = make(
        &dir,
        "d.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=5:duration=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            tag[0],
            tag[1],
        ],
    );
    let m4a = sound(&dir, "d.m4a", "aac", &tag);
    let mp3 = sound(&dir, "d.mp3", "libmp3lame", &tag);
    for bytes in [video, m4a, mp3] {
        let id = commit(&server, &bytes, None).await;
        assert_eq!(item(&server, &id).await["description"], "By the sea");
    }
}

/// Renames the comment `XOMMENT` to `COMMENT` in a FLAC or an Ogg, since ffmpeg writes
/// its own `comment` as `DESCRIPTION`. An Ogg's page checksums are made right again.
fn with_a_comment(mut bytes: Vec<u8>) -> Vec<u8> {
    let at = bytes.windows(8).position(|w| w == b"XOMMENT=").unwrap();
    bytes[at] = b'C';
    let mut page = 0;
    while bytes.get(page..page + 4) == Some(b"OggS") {
        let segments = usize::from(bytes[page + 26]);
        let data: usize = bytes[page + 27..page + 27 + segments]
            .iter()
            .map(|size| usize::from(*size))
            .sum();
        let end = page + 27 + segments + data;
        bytes[page + 22..page + 26].fill(0);
        let mut crc = 0u32;
        for byte in &bytes[page..end] {
            crc ^= u32::from(*byte) << 24;
            for _ in 0..8 {
                crc = (crc << 1) ^ ((crc >> 31) * 0x04C1_1DB7);
            }
        }
        bytes[page + 22..page + 26].copy_from_slice(&crc.to_le_bytes());
        page = end;
    }
    bytes
}

#[tokio::test(flavor = "multi_thread")]
async fn an_oggs_and_a_flacs_description_fills_the_description_and_a_comment_does_not() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    // ffmpeg writes `comment` as `DESCRIPTION`.
    let described = ["-metadata", "comment=By the sea"];
    let commented = ["-metadata", "XOMMENT=A remark"];
    for (name, codec) in [
        ("a.flac", "flac"),
        ("a.ogg", "libvorbis"),
        ("a.opus", "libopus"),
    ] {
        for (tags, description) in [
            (
                [described, commented].concat(),
                Value::String("By the sea".into()),
            ),
            (commented.to_vec(), Value::Null),
        ] {
            let bytes = with_a_comment(sound(&dir, name, codec, &tags));
            let id = commit(&server, &bytes, None).await;
            let found = item(&server, &id).await;
            assert_eq!(found["description"], description, "{name}");
        }
    }
}

/// Asserts that the item is ready and its one attachment is a cover of these bytes.
async fn has_cover(server: &TestServer, id: &str, bytes: &[u8], media_type: &str, name: &str) {
    let found = item(server, id).await;
    assert_eq!(found["processing"], false, "{found}");
    let attachments = found["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1, "{found}");
    let cover = &attachments[0];
    assert_eq!(cover["role"], "cover");
    assert_eq!(cover["media_type"], media_type);
    assert_eq!(cover["file_name"], name);
    let blob = cover["blob"].as_str().unwrap();
    let served = server.get(&format!("/api/items/{id}/files/{blob}")).await;
    assert_eq!(served.status, 200, "{served:?}");
    assert_eq!(served.header("content-type"), Some(media_type));
    assert!(served.body == bytes, "the cover as embedded");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sounds_embedded_cover_is_its_cover_attachment() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let jpeg = picture(&dir, "cover.jpg", 1);
    let png = picture(&dir, "cover.png", 1);
    for (name, codec) in [
        ("a.mp3", "libmp3lame"),
        ("a.m4a", "aac"),
        ("a.flac", "flac"),
        // Converted, one into a sound that carries the cover and one into an Ogg.
        ("lossless.m4a", "alac"),
        ("lossy.m4a", "ac3"),
    ] {
        for (file, bytes, media_type) in [
            ("cover.jpg", &jpeg, "image/jpeg"),
            ("cover.png", &png, "image/png"),
        ] {
            let sound = sound_with_cover(&dir, name, codec, file, file);
            let id = commit(&server, &sound, None).await;
            has_cover(&server, &id, bytes, media_type, file).await;
        }
    }
    // Every sound with one cover shares its blob.
    for bytes in [&jpeg, &png] {
        let blob = BlobId::of(bytes);
        let query = |table: &str, column: &str| {
            format!("SELECT count(*) FROM {table} WHERE {column} = '{blob}'")
        };
        assert_eq!(server.sql_integer(&query("blobs", "id")).await, 1);
        assert_eq!(
            server.sql_integer(&query("attachments", "blob_id")).await,
            5
        );
    }
    let without = sound(&dir, "none.mp3", "libmp3lame", &[]);
    let id = commit(&server, &without, None).await;
    assert_eq!(item(&server, &id).await["attachments"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_probe_adds_no_second_cover_and_brings_no_removed_one_back() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let jpeg = picture(&dir, "cover.jpg", 1);
    let mp3 = sound_with_cover(&dir, "a.mp3", "libmp3lame", "cover.jpg", "Song");
    let id = commit(&server, &mp3, None).await;
    let before = item(&server, &id).await;
    probe_again(&server, &id, None).await;
    assert_eq!(item(&server, &id).await, before);
    has_cover(&server, &id, &jpeg, "image/jpeg", "cover.jpg").await;
    server.sql("DELETE FROM attachments", Vec::new()).await;
    probe_again(&server, &id, None).await;
    assert_eq!(item(&server, &id).await["attachments"], json!([]));

    // Nor one to a processing item that has one already, as when its probe runs twice.
    let again = server
        .add_item(support::ItemSpec::default().bytes(&mp3, None).processing())
        .await;
    let png = picture(&dir, "own.png", 1);
    server
        .add_item(support::ItemSpec::default().bytes(&png, None))
        .await;
    server
        .sql(
            "INSERT INTO attachments (item_id, role, blob_id, media_type, file_name, added_at) \
             VALUES (?1, 'cover', ?2, 'image/png', 'own.png', 0)",
            vec![
                Sql::Blob(again.as_bytes().to_vec()),
                Sql::Text(BlobId::of(&png).to_string()),
            ],
        )
        .await;
    let again = again.to_string();
    probe_again(&server, &again, None).await;
    has_cover(&server, &again, &png, "image/png", "own.png").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sound_whose_cover_cannot_be_kept_is_ready_without_one() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let jpeg = picture(&dir, "cover.jpg", 1);
    let mut mp3 = sound_with_cover(&dir, "a.mp3", "libmp3lame", "cover.jpg", "Song");
    // Stored, but for its cover: the store fails once.
    let id = server
        .add_item(support::ItemSpec::default().bytes(&mp3, None).processing())
        .await
        .to_string();
    server.state().blobs.fail_sync_after_rename_once();
    probe_again(&server, &id, None).await;
    let found = item(&server, &id).await;
    assert_eq!(found["processing"], false, "{found}");
    assert_eq!(found["title"], "Song");
    assert_eq!(found["attachments"], json!([]));

    // A cover said to be a JPEG that is none.
    let at = mp3
        .windows(jpeg.len())
        .position(|window| window == jpeg)
        .expect("the cover is in the sound as it is");
    mp3[at..at + jpeg.len()].fill(0);
    let id = commit(&server, &mp3, None).await;
    let found = item(&server, &id).await;
    assert_eq!(found["processing"], false, "{found}");
    assert_eq!(found["title"], "Song");
    assert_eq!(found["attachments"], json!([]));
}

/// A program no `PATH` has.
const NO_PROGRAM: &str = "hoard-no-such-program";

#[tokio::test(flavor = "multi_thread")]
async fn without_ffprobe_a_new_item_is_refused_as_not_convertible() {
    let server = TestServer::with_programs(Programs {
        ffprobe: NO_PROGRAM,
        ..Programs::default()
    })
    .await;
    let dir = Scratch::new();
    let device = server.get("/api/me").await.json()["device"]["id"].clone();
    let mut events = server.events(None).await;
    let upload = upload(&server, &picture(&dir, "a.png", 1), &[]).await;
    let reply = commit_body(&server, json!({"uploads": [upload]})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["item"].as_str().unwrap().to_owned();
    let refusal = loop {
        let event = events.data().await;
        if event["type"] == "item_refused" {
            break event;
        }
        assert_ne!(event["type"], "items_changed", "{event}");
    };
    assert_eq!(
        refusal,
        json!({"type": "item_refused", "item": id, "reason": "not_convertible", "device": device})
    );
    // Failed for good at once, not after its attempts: the refusal's write fails the job.
    assert_eq!(
        server
            .sql_integer("SELECT count(*) FROM jobs WHERE kind = 'probe'")
            .await,
        1
    );
    assert_eq!(
        server
            .sql_integer(
                "SELECT count(*) FROM jobs \
                 WHERE kind = 'probe' AND state = 'failed' AND attempts = 1"
            )
            .await,
        1
    );
    let reply = server.get(&format!("/api/items/{id}")).await;
    assert_eq!(reply.status, 410, "{reply:?}");
    assert_eq!(reply.json()["code"], "not_convertible", "{reply:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_ffmpeg_a_sound_with_a_cover_is_ready_without_one() {
    let server = TestServer::with_programs(Programs {
        ffmpeg: NO_PROGRAM,
        ..Programs::default()
    })
    .await;
    let dir = Scratch::new();
    picture(&dir, "cover.jpg", 1);
    let mp3 = sound_with_cover(&dir, "a.mp3", "libmp3lame", "cover.jpg", "Song");
    let id = commit(&server, &mp3, None).await;
    let found = item(&server, &id).await;
    assert_eq!(found["processing"], false, "{found}");
    assert_eq!(found["title"], "Song");
    assert!(version(&found)["duration_ms"].is_u64(), "{found}");
    assert_eq!(found["attachments"], json!([]));
}

/// Uploads each of `files` and adds them to `item` as pages; their IDs.
async fn add_pages(server: &TestServer, item: &str, files: &[&[u8]]) -> Vec<Value> {
    let mut uploads = Vec::new();
    for file in files {
        uploads.push(upload(server, file, &[]).await);
    }
    let path = format!("/api/items/{item}/pages");
    let body = json!({"uploads": uploads});
    let reply = server.send(Method::POST, &path, body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["pages"].as_array().unwrap().clone()
}

/// Queues a job of `kind` with `payload` that is not due, which keeps what it names waiting.
async fn hold(server: &TestServer, kind: &str, payload: Value) {
    queue(server, kind, payload, i64::MAX / 2).await;
}

/// Runs the job [`hold`] queued.
async fn let_go(server: &TestServer, kind: &str, payload: Value) {
    server
        .sql(
            "DELETE FROM jobs WHERE run_at = ?1",
            vec![Sql::Integer(i64::MAX / 2)],
        )
        .await;
    queue(server, kind, payload, 0).await;
}

async fn queue(server: &TestServer, kind: &str, payload: Value, run_at: i64) {
    server
        .sql(
            "INSERT INTO jobs (kind, payload, run_at, enqueued_at) VALUES (?1, ?2, ?3, 0)",
            vec![
                Sql::Text(kind.to_owned()),
                Sql::Text(payload.to_string()),
                Sql::Integer(run_at),
            ],
        )
        .await;
}

/// The ID the next page made gets.
async fn next_page(server: &TestServer) -> i64 {
    server
        .sql_integer("SELECT seq + 1 FROM sqlite_sequence WHERE name = 'pages'")
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn added_pages_are_left_out_until_they_join_in_the_order_given() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let device = server.get("/api/me").await.json()["device"]["id"].clone();
    make_tag(&server, "Test Keyword 1", &[]).await;
    let first = picture(&dir, "a.png", 1);
    let id = commit(&server, &first, None).await;
    // A photo that says much of itself, and a sound with a cover: neither is told to the item.
    let photo = sample("photoshop.jpg");
    picture(&dir, "cover.jpg", 1);
    let song = sound_with_cover(&dir, "a.mp3", "libmp3lame", "cover.jpg", "Song");
    server
        .sql(
            "UPDATE items SET changed_at = 5, changed_by = NULL",
            Vec::new(),
        )
        .await;
    let before = item(&server, &id).await;

    let held = json!({"item": id, "added": next_page(&server).await});
    hold(&server, "thumbnails", held.clone()).await;
    let mut events = server.events(None).await;
    let pages = add_pages(&server, &id, &[&photo, &song]).await;
    // The photo's probe, and all of the sound's.
    assert_eq!(
        notices_until(&mut events, &["probe", "probe", "thumbnails"]).await,
        Vec::<Value>::new()
    );
    assert_eq!(item(&server, &id).await, before);
    let listed = async |path: &str| {
        let reply = server.get(path).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        reply.json()
    };
    let grid = listed("/api/places/all/items").await;
    assert_eq!(grid["items"][0]["page_count"], 1);
    assert_eq!(listed("/api/search?q=pages:1").await["total"], 1);
    assert_eq!(listed("/api/search?q=pages:%3E1").await["total"], 0);
    for page in &pages {
        assert_eq!(page_state(&server, &id, page).await, "pending");
    }
    let file = format!("/api/items/{id}/files/{}", BlobId::of(&song));
    assert_eq!(server.get(&file).await.status, 200);
    let thumbnail = server.get(&format!("{file}/thumbnails/256")).await;
    assert_eq!(thumbnail.status, 200, "{thumbnail:?}");

    let_go(&server, "thumbnails", held).await;
    // One notice for both. The jobs of this test name no device; the pages do.
    assert_eq!(
        notices_until(&mut events, &["thumbnails"]).await,
        vec![json!({
            "type": "items_changed", "items": [id], "places": ["all", "inbox"], "device": device,
        })]
    );
    let after = item(&server, &id).await;
    let ids: Vec<&Value> = after["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| &page["id"])
        .collect();
    assert_eq!(ids, [&before["pages"][0]["id"], &pages[0], &pages[1]]);
    assert_eq!(after["page_count"], 3);
    assert_eq!(after["pages"][2]["versions"][0]["kind"], "audio");
    assert!(after["changed_at"].as_i64().unwrap() > 5);
    assert_eq!(after["changed_by"], 1);
    for key in [
        "kind",
        "title",
        "description",
        "artist",
        "album",
        "rating",
        "content_at",
        "tags",
        "attachments",
        "added_at",
    ] {
        assert_eq!(after[key], before[key], "{key}");
    }
    for page in &pages {
        assert_eq!(page_state(&server, &id, page).await, "joined");
    }
    let grid = listed("/api/places/all/items").await;
    assert_eq!(grid["items"][0]["page_count"], 3);
    assert_eq!(listed("/api/search?q=pages:3").await["total"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_added_page_that_is_no_media_goes_alone() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let device = server.get("/api/me").await.json()["device"]["id"].clone();
    let id = commit(&server, &picture(&dir, "a.png", 1), None).await;
    let before = item(&server, &id).await;
    let mut events = server.events(None).await;
    let text = b"The added file is no picture.\n".repeat(20);
    let page = add_pages(&server, &id, &[&text]).await.remove(0);
    assert_eq!(
        notices_until(&mut events, &["probe"]).await,
        vec![json!({
            "type": "page_refused", "item": id, "page": page, "reason": "not_media",
            "device": device,
        })]
    );
    assert_eq!(item(&server, &id).await, before);
    assert_eq!(page_state(&server, &id, &page).await, "not_media");
    assert!(
        server
            .state()
            .blobs
            .local_path(&BlobId::of(&text))
            .is_none()
    );
    assert_eq!(server.sql_integer("SELECT count(*) FROM blobs").await, 1);

    // One after it joins.
    let jpeg = picture(&dir, "b.jpg", 1);
    let pages = add_pages(&server, &id, &[&text, &jpeg]).await;
    probed(&server).await;
    let after = item(&server, &id).await;
    assert_eq!(after["page_count"], 2);
    assert_eq!(after["pages"][1]["id"], pages[1]);
    assert_eq!(after["pages"][1]["position"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_processing_item_whose_own_file_is_refused_is_made_of_the_added_page() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let text = b"The item's own file is no media.\n".repeat(20);
    let id = server
        .add_item(support::ItemSpec::default().bytes(&text, None).processing())
        .await
        .to_string();
    let own = json!({"item": id});
    hold(&server, "probe", own.clone()).await;
    let mut events = server.events(None).await;
    let png = picture(&dir, "a.png", 1);
    let page = add_pages(&server, &id, &[&png]).await.remove(0);
    assert_eq!(
        notices_until(&mut events, &["probe", "thumbnails"]).await,
        Vec::<Value>::new()
    );
    let waiting = item(&server, &id).await;
    assert_eq!(waiting["processing"], true);
    assert_eq!(waiting["page_count"], 1);
    assert_eq!(page_state(&server, &id, &page).await, "pending");

    let_go(&server, "probe", own).await;
    let notices = notices_until(&mut events, &["probe"]).await;
    let types: Vec<&Value> = notices.iter().map(|notice| &notice["type"]).collect();
    assert_eq!(types, ["page_refused", "items_changed"], "{notices:?}");
    let found = item(&server, &id).await;
    assert_eq!(found["processing"], false);
    assert_eq!(found["page_count"], 1);
    assert_eq!(found["pages"][0]["id"], page);
    assert_eq!(found["pages"][0]["position"], 0);
    ready_with_thumbnails(&server, &id, &png).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_deleted_for_good_takes_its_pending_pages_and_their_files() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let id = commit(&server, &picture(&dir, "a.png", 1), None).await;
    let held = json!({"item": id, "added": next_page(&server).await});
    hold(&server, "thumbnails", held.clone()).await;
    let mut events = server.events(None).await;
    let jpeg = picture(&dir, "b.jpg", 1);
    let page = add_pages(&server, &id, &[&jpeg]).await.remove(0);
    notices_until(&mut events, &["probe"]).await;
    let blob = BlobId::of(&jpeg);
    assert!(server.state().blobs.local_path(&blob).is_some());

    let path = format!("/api/items/{id}");
    let reply = server
        .send(Method::PATCH, &path, json!({"trashed": true}))
        .await;
    assert!(matches!(reply.status, 200 | 204), "{reply:?}");
    assert_eq!(page_state(&server, &id, &page).await, "pending");
    let reply = server.request(Method::DELETE, &path).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert!(server.state().blobs.local_path(&blob).is_none());
    for table in ["pages", "versions", "blobs"] {
        let left = server
            .sql_integer(&format!("SELECT count(*) FROM {table}"))
            .await;
        assert_eq!(left, 0, "{table}");
    }
    let state = server.get(&format!("{path}/pages/{page}")).await;
    assert_eq!(state.status, 404, "{state:?}");
    // Its job finds nothing to do.
    let_go(&server, "thumbnails", held).await;
    probed(&server).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_ffprobe_an_added_page_is_refused_as_not_convertible() {
    let server = TestServer::with_programs(Programs {
        ffprobe: NO_PROGRAM,
        ..Programs::default()
    })
    .await;
    let dir = Scratch::new();
    let id = server
        .add_item(support::ItemSpec::default())
        .await
        .to_string();
    let before = item(&server, &id).await;
    let mut events = server.events(None).await;
    let page = add_pages(&server, &id, &[&picture(&dir, "a.png", 1)])
        .await
        .remove(0);
    let refusal = loop {
        let event = events.data().await;
        if event["type"] != "job" {
            break event;
        }
    };
    assert_eq!(
        (&refusal["type"], &refusal["page"], &refusal["reason"]),
        (&json!("page_refused"), &page, &json!("not_convertible"))
    );
    assert_eq!(item(&server, &id).await, before);
    assert_eq!(page_state(&server, &id, &page).await, "not_convertible");
}
