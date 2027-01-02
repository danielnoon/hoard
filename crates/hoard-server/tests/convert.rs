//! The `convert` job through the API: a committed file outside the set becomes ready
//! with its conversion as the page's default version and the file as added as its
//! original (docs/design/server.md, "Converting"). The media is made at test time
//! with `ffmpeg`, which these tests need; `ffprobe` and `image` read the results.

mod support;

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use hoard_server::blobs::BlobId;
use hoard_server::local_endpoint;
use hoard_server::thumbnails::Size;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use support::{Reply, Scratch, TestServer};

const OFFSET_TYPE: &str = "application/offset+octet-stream";

/// How long a test waits for the jobs.
const JOB_WAIT: Duration = Duration::from_secs(60);

/// How long one of the tests' own `ffmpeg` runs may take.
const FFMPEG_WAIT: Duration = Duration::from_secs(60);

/// Runs `ffmpeg` to make `name` in `dir`, within [`FFMPEG_WAIT`]; its bytes, or `None`
/// when it fails.
fn try_make(dir: &Scratch, name: &str, args: &[&str]) -> Option<Vec<u8>> {
    let path: PathBuf = dir.path().join(name);
    let mut child = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .spawn()
        .expect("ffmpeg is installed: these tests need it");
    let deadline = std::time::Instant::now() + FFMPEG_WAIT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("ffmpeg did not make {name} in time");
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that ffmpeg exited; FFMPEG_WAIT bounds it"
        )]
        std::thread::sleep(Duration::from_millis(10));
    };
    status.success().then(|| std::fs::read(path).unwrap())
}

fn make(dir: &Scratch, name: &str, args: &[&str]) -> Vec<u8> {
    try_make(dir, name, args).unwrap_or_else(|| panic!("ffmpeg made {name}"))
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

/// Uploads `bytes` named `name`, commits them, waits for every job, and answers the
/// commit's reply.
async fn commit(server: &TestServer, bytes: &[u8], name: &str) -> Value {
    let id = upload(server, bytes, &[("filename", name)]).await;
    let reply = commit_body(server, json!({"uploads": [id]})).await;
    assert!(matches!(reply.status, 200 | 201), "{reply:?}");
    probed(server).await;
    reply.json()
}

async fn item(server: &TestServer, id: &str) -> Value {
    let reply = server.get(&format!("/api/items/{id}")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

/// Commits `bytes` and answers the ready item, which has one page of two versions.
async fn converted(server: &TestServer, bytes: &[u8], name: &str) -> Value {
    let committed = commit(server, bytes, name).await;
    assert_eq!(committed["outcome"], "added");
    let found = item(server, committed["item"].as_str().unwrap()).await;
    assert_eq!(found["processing"], false, "{found}");
    let versions = found["pages"][0]["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 2, "{found}");
    found
}

fn versions(item: &Value) -> (&Value, &Value) {
    let versions = &item["pages"][0]["versions"];
    (&versions[0], &versions[1])
}

fn blob(version: &Value) -> BlobId {
    version["blob"].as_str().unwrap().parse().unwrap()
}

/// The stored bytes of `version`.
fn bytes_of(server: &TestServer, version: &Value) -> Vec<u8> {
    let path = server
        .state()
        .blobs
        .local_path(&blob(version))
        .expect("stored");
    std::fs::read(path).unwrap()
}

/// What ffprobe says of the first stream of the stored file of `version`: its codec and
/// pixel format.
fn stream_of(server: &TestServer, version: &Value) -> (String, String) {
    let path = server
        .state()
        .blobs
        .local_path(&blob(version))
        .expect("stored");
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_streams", "-of", "json"])
        .arg(&path)
        .output()
        .expect("ffprobe is installed");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let stream = &report["streams"][0];
    (
        stream["codec_name"].as_str().unwrap_or("").to_owned(),
        stream["pix_fmt"].as_str().unwrap_or("").to_owned(),
    )
}

fn tiff(dir: &Scratch, name: &str, pix_fmt: &str) -> Vec<u8> {
    make(
        dir,
        name,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=1:duration=1",
            "-frames:v",
            "1",
            "-pix_fmt",
            pix_fmt,
        ],
    )
}

/// Makes the little-endian `tiff` say that its pixels are far past its end, so that its
/// header still tells what it is and no program decodes it.
fn undecodable(tiff: &mut [u8]) {
    const STRIP_OFFSETS: [u8; 2] = 273_u16.to_le_bytes();
    assert_eq!(tiff[..4], *b"II*\0");
    let directory = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
    let entry = tiff[directory + 2..]
        .as_chunks_mut::<12>()
        .0
        .iter_mut()
        .find(|entry| entry[..2] == STRIP_OFFSETS)
        .expect("a TIFF says where its pixels are");
    entry[8..].copy_from_slice(&0x7fff_ffff_u32.to_le_bytes());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tiff_becomes_a_png_first_with_the_tiff_kept_last_as_its_original() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let found = converted(&server, &tiff(&dir, "a.tiff", "rgb24"), "a.tiff").await;
    let (png, original) = versions(&found);
    assert_eq!(png["is_default"], true);
    assert_eq!(png["original"], false);
    assert_eq!(png["kind"], "image");
    assert_eq!(png["media_type"], "image/png");
    assert_eq!(png["file_name"], "a.png");
    assert_eq!(
        (png["width"].as_u64(), png["height"].as_u64()),
        (Some(64), Some(48))
    );
    assert_eq!(original["is_default"], false);
    assert_eq!(original["original"], true);
    assert_eq!(original["media_type"], "image/tiff");
    assert_eq!(found["kind"], "image");
    let decoded =
        image::load_from_memory_with_format(&bytes_of(&server, png), image::ImageFormat::Png)
            .unwrap();
    assert_eq!((decoded.width(), decoded.height()), (64, 48));
    // The thumbnails are made of the PNG.
    for size in Size::ALL {
        assert!(
            server.state().thumbnails.path(&blob(png), size).is_some(),
            "{size:?}"
        );
        assert!(
            server
                .state()
                .thumbnails
                .path(&blob(original), size)
                .is_none(),
            "{size:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_whose_conversion_fails_is_refused_by_itself() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let whole = tiff(&dir, "a.tiff", "rgb24");
    let mut broken = tiff(&dir, "b.tiff", "gray");
    undecodable(&mut broken);
    for broken_first in [true, false] {
        let mut files = vec![&broken, &whole];
        if !broken_first {
            files.reverse();
        }
        let mut uploads = Vec::new();
        for file in files {
            uploads.push(upload(&server, file, &[("filename", "a.tiff")]).await);
        }
        let mut events = server.events(None).await;
        let reply = commit_body(&server, json!({"uploads": uploads})).await;
        assert_eq!(reply.status, 201, "{reply:?}");
        let id = reply.json()["item"].clone();
        let pages = reply.json()["pages"].clone();
        let (bad, good) = if broken_first { (0, 1) } else { (1, 0) };
        let mut notices = Vec::new();
        while notices.last() != Some(&json!("items_changed")) {
            let event = events.data().await;
            match event["type"].as_str().unwrap() {
                "page_refused" => {
                    assert_eq!(event["item"], id);
                    assert_eq!(event["page"], pages[bad]);
                    assert_eq!(event["reason"], "not_convertible");
                    notices.push(event["type"].clone());
                }
                "items_changed" | "item_refused" => notices.push(event["type"].clone()),
                _ => {}
            }
        }
        assert_eq!(notices, ["page_refused", "items_changed"]);
        let found = item(&server, id.as_str().unwrap()).await;
        assert_eq!(found["processing"], false);
        assert_eq!(found["page_count"], 1);
        assert_eq!(found["pages"][0]["id"], pages[good]);
        assert_eq!(found["pages"][0]["position"], 0);
        assert_eq!(found["pages"][0]["versions"].as_array().unwrap().len(), 2);
        let state = server
            .get(&format!(
                "/api/items/{}/pages/{}",
                id.as_str().unwrap(),
                pages[bad]
            ))
            .await;
        assert_eq!(state.status, 410, "{state:?}");
        assert_eq!(state.json()["code"], "not_convertible");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_added_outside_the_set_joins_converted_or_is_refused() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let id = server
        .add_item(support::ItemSpec::default())
        .await
        .to_string();
    let whole = tiff(&dir, "a.tiff", "rgb24");
    let mut broken = tiff(&dir, "b.tiff", "gray");
    undecodable(&mut broken);
    let mut uploads = Vec::new();
    for file in [&broken, &whole] {
        uploads.push(upload(&server, file, &[("filename", "a.tiff")]).await);
    }
    let mut events = server.events(None).await;
    let path = format!("/api/items/{id}/pages");
    let body = json!({"uploads": uploads});
    let reply = server.send(Method::POST, &path, body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let pages = reply.json()["pages"].clone();
    let mut notices = Vec::new();
    while notices.len() < 2 {
        let event = events.data().await;
        if event["type"] != "job" {
            notices.push(event);
        }
    }
    assert_eq!(notices[0]["type"], "page_refused");
    assert_eq!(notices[0]["page"], pages[0]);
    assert_eq!(notices[0]["reason"], "not_convertible");
    assert_eq!(notices[1]["type"], "items_changed");
    let found = item(&server, &id).await;
    assert_eq!(found["page_count"], 2);
    let page = &found["pages"][1];
    assert_eq!(page["id"], pages[1]);
    assert_eq!(page["versions"][0]["media_type"], "image/png");
    assert_eq!(page["versions"][1]["original"], true);
    for size in Size::ALL {
        let png = blob(&page["versions"][0]);
        assert!(server.state().thumbnails.path(&png, size).is_some());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_16_bit_tiff_becomes_a_16_bit_png() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let found = converted(&server, &tiff(&dir, "deep.tiff", "rgb48le"), "deep.tiff").await;
    let (png, _) = versions(&found);
    let decoded =
        image::load_from_memory_with_format(&bytes_of(&server, png), image::ImageFormat::Png)
            .unwrap();
    assert_eq!(decoded.color(), image::ColorType::Rgb16);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_10_bit_avif_becomes_an_8_bit_avif() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let source = |encoder: &str| {
        let mut args = vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=1:duration=1",
            "-frames:v",
            "1",
            "-pix_fmt",
            "yuv420p10le",
            "-c:v",
            encoder,
        ];
        if encoder == "libaom-av1" {
            args.extend(["-still-picture", "1"]);
        }
        try_make(&dir, &format!("deep-{encoder}.avif"), &args)
    };
    // Made by libaom-av1, or libsvtav1 where ffmpeg has no libaom.
    let avif = source("libaom-av1")
        .or_else(|| source("libsvtav1"))
        .expect("ffmpeg has libaom-av1 or libsvtav1");
    let found = converted(&server, &avif, "deep.avif").await;
    let (converted, original) = versions(&found);
    assert_eq!(converted["is_default"], true);
    assert_eq!(converted["kind"], "image");
    assert_eq!(converted["media_type"], "image/avif");
    assert_eq!(converted["file_name"], "deep.avif");
    let (codec, pix_fmt) = stream_of(&server, converted);
    assert_eq!(codec, "av1");
    // 8 bits a channel and full chroma.
    assert_eq!(pix_fmt, "yuv444p");
    assert_eq!(original["original"], true);
    assert_eq!(stream_of(&server, original).1, "yuv420p10le");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_apng_becomes_a_lossless_animated_webp_with_its_transparency() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let apng = make(
        &dir,
        "a.png",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=5,format=rgba,colorchannelmixer=aa=0.5",
            "-frames:v",
            "3",
            "-plays",
            "0",
            "-f",
            "apng",
        ],
    );
    let found = converted(&server, &apng, "a.png").await;
    let (webp, original) = versions(&found);
    assert_eq!(webp["kind"], "animation");
    assert_eq!(webp["media_type"], "image/webp");
    assert_eq!(webp["file_name"], "a.webp");
    assert_eq!(
        (webp["width"].as_u64(), webp["height"].as_u64()),
        (Some(64), Some(48))
    );
    assert_eq!(original["original"], true);
    assert_eq!(found["kind"], "animation");
    // The first frames are the same pixels, half transparent.
    let first =
        image::load_from_memory_with_format(&bytes_of(&server, webp), image::ImageFormat::WebP)
            .unwrap()
            .to_rgba8();
    let source = image::load_from_memory_with_format(&apng, image::ImageFormat::Png)
        .unwrap()
        .to_rgba8();
    assert_eq!(first.get_pixel(10, 10).0[3], source.get_pixel(10, 10).0[3]);
    assert!(
        (120..=135).contains(&first.get_pixel(10, 10).0[3]),
        "{:?}",
        first.get_pixel(10, 10)
    );
    assert!(first == source, "the conversion is lossless");
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_the_original_or_the_conversion_again_finds_the_item() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let bytes = tiff(&dir, "a.tiff", "rgb24");
    let found = converted(&server, &bytes, "a.tiff").await;
    let id = found["id"].clone();
    let again = commit(&server, &bytes, "again.tiff").await;
    assert_eq!(
        (again["outcome"].as_str(), &again["item"]),
        (Some("existing"), &id)
    );
    let png = bytes_of(&server, versions(&found).0);
    let again = commit(&server, &png, "again.png").await;
    assert_eq!(
        (again["outcome"].as_str(), &again["item"]),
        (Some("existing"), &id)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grid_and_a_search_say_which_items_keep_an_original() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let converted = converted(&server, &tiff(&dir, "a.tiff", "rgb24"), "a.tiff").await;
    let png = make(
        &dir,
        "b.png",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:rate=1:duration=1",
            "-frames:v",
            "1",
        ],
    );
    let added = commit(&server, &png, "b.png").await;
    assert_eq!(added["outcome"], "added");

    for path in ["/api/places/all/items", "/api/search"] {
        let reply = server.get(path).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        let items = reply.json()["items"].clone();
        assert_eq!(items.as_array().unwrap().len(), 2, "{items}");
        for item in items.as_array().unwrap() {
            assert_eq!(
                item["has_original"],
                item["id"] == converted["id"],
                "{path}: {item}"
            );
        }
    }
}

/// The duration in milliseconds of each frame of the animated WebP `bytes`, from its
/// `ANMF` chunks.
fn webp_frames(bytes: &[u8]) -> Vec<u32> {
    let mut durations = Vec::new();
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        if &bytes[at..at + 4] == b"ANMF" {
            let body = &bytes[at + 8..at + 8 + size];
            durations.push(u32::from_le_bytes([body[12], body[13], body[14], 0]));
        }
        at += 8 + size + (size & 1);
    }
    durations
}

#[tokio::test(flavor = "multi_thread")]
async fn an_apng_keeps_each_frames_own_delay() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    // Frames at 0, 0.1 and 0.5 s: delays of 100 and 400 ms.
    let apng = make(
        &dir,
        "delays.png",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=32x24:rate=10",
            "-frames:v",
            "3",
            "-vf",
            "setpts='if(eq(N,2),5,N)/(10*TB)'",
            "-fps_mode",
            "passthrough",
            "-plays",
            "0",
            "-f",
            "apng",
        ],
    );
    let found = converted(&server, &apng, "delays.png").await;
    let durations = webp_frames(&bytes_of(&server, versions(&found).0));
    assert_eq!(durations.len(), 3, "{durations:?}");
    assert!(durations[0].abs_diff(100) <= 5, "{durations:?}");
    assert!(durations[1].abs_diff(400) <= 5, "{durations:?}");
    // The version says how long it plays.
    let ms = duration_ms(versions(&found).0);
    assert_eq!(
        ms,
        u64::from(durations.iter().sum::<u32>()),
        "{durations:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_animated_avif_keeps_its_frames_and_its_transparency() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let input = "testsrc=size=64x48:rate=5,format=rgba,colorchannelmixer=aa=0.5";
    // With its alpha as a second sequence: only libaom-av1 makes one here.
    let with_alpha = try_make(
        &dir,
        "alpha.avif",
        &[
            "-f",
            "lavfi",
            "-i",
            input,
            "-frames:v",
            "4",
            "-filter_complex",
            "[0:v]split[c][a];[c]format=yuv420p[cy];\
             [a]alphaextract,format=gray,setparams=colorspace=bt709[al]",
            "-map",
            "[cy]",
            "-map",
            "[al]",
            "-c:v",
            "libaom-av1",
            "-cpu-used",
            "8",
        ],
    );
    let plain = |encoder: &str| {
        try_make(
            &dir,
            &format!("plain-{encoder}.avif"),
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=64x48:rate=5",
                "-frames:v",
                "4",
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                encoder,
            ],
        )
    };
    let (avif, alpha) = match with_alpha {
        Some(avif) => (avif, true),
        // Without libaom-av1, its transparency is not tested.
        None => (
            plain("libsvtav1").expect("ffmpeg has libaom-av1 or libsvtav1"),
            false,
        ),
    };
    let found = converted(&server, &avif, "a.avif").await;
    let (webp, original) = versions(&found);
    assert_eq!(found["kind"], "animation");
    assert_eq!(webp["media_type"], "image/webp");
    assert_eq!(original["original"], true);
    let bytes = bytes_of(&server, webp);
    assert_eq!(webp_frames(&bytes).len(), 4);
    if alpha {
        let first = image::load_from_memory_with_format(&bytes, image::ImageFormat::WebP)
            .unwrap()
            .to_rgba8();
        let alpha = first.get_pixel(10, 10).0[3];
        assert!((110..=145).contains(&alpha), "{alpha}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linear_exr_becomes_a_png_of_srgb_samples() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    // 0x80 written as a linear sample of about 0.5, which sRGB encodes as about 188.
    let exr = make(
        &dir,
        "grey.exr",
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
    let found = converted(&server, &exr, "grey.exr").await;
    let (png, _) = versions(&found);
    assert_eq!(png["media_type"], "image/png");
    let decoded =
        image::load_from_memory_with_format(&bytes_of(&server, png), image::ImageFormat::Png)
            .unwrap()
            .to_rgb8();
    let red = decoded.get_pixel(4, 4).0[0];
    assert!((184..=192).contains(&red), "{red}");
}

/// What ffprobe says of the stored file of `version`: its streams and format, as JSON.
fn report_of(server: &TestServer, version: &Value) -> Value {
    let path = server
        .state()
        .blobs
        .local_path(&blob(version))
        .expect("stored");
    report_of_file(&path)
}

fn report_of_file(path: &std::path::Path) -> Value {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .expect("ffprobe is installed");
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The streams of `report` of the type `codec_type`.
fn streams<'a>(report: &'a Value, codec_type: &str) -> Vec<&'a Value> {
    report["streams"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|stream| stream["codec_type"] == codec_type)
        .collect()
}

/// The pictures of `report`: its video streams that are not attached pictures.
fn pictures(report: &Value) -> Vec<&Value> {
    streams(report, "video")
        .into_iter()
        .filter(|stream| stream["disposition"]["attached_pic"] != 1)
        .collect()
}

/// The covers of `report`: its attached pictures.
fn covers(report: &Value) -> Vec<&Value> {
    streams(report, "video")
        .into_iter()
        .filter(|stream| stream["disposition"]["attached_pic"] == 1)
        .collect()
}

/// The tag `key` of `report`, from its format's tags or a stream's, its case ignored.
fn tag(report: &Value, key: &str) -> Option<String> {
    let in_tags = |tags: &Value| {
        tags.as_object()?
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .and_then(|(_, value)| value.as_str().map(str::to_owned))
    };
    in_tags(&report["format"]["tags"]).or_else(|| {
        report["streams"]
            .as_array()?
            .iter()
            .find_map(|stream| in_tags(&stream["tags"]))
    })
}

fn duration_ms(version: &Value) -> u64 {
    version["duration_ms"].as_u64().expect("a duration")
}

const PICTURE: &str = "testsrc=size=160x120:rate=10:duration=1";
const TONE: &str = "sine=d=1";

#[tokio::test(flavor = "multi_thread")]
async fn an_mpeg4_video_with_mp2_sound_in_avi_becomes_av1_and_opus_in_mp4() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let avi = make(
        &dir,
        "a.avi",
        &[
            "-f",
            "lavfi",
            "-i",
            PICTURE,
            "-f",
            "lavfi",
            "-i",
            TONE,
            "-shortest",
            "-c:v",
            "mpeg4",
            "-c:a",
            "mp2",
        ],
    );
    let found = converted(&server, &avi, "a.avi").await;
    let (mp4, original) = versions(&found);
    assert_eq!(found["kind"], "video");
    assert_eq!(mp4["kind"], "video");
    assert_eq!(mp4["media_type"], "video/mp4");
    assert_eq!(mp4["file_name"], "a.mp4");
    assert_eq!(
        (mp4["width"].as_u64(), mp4["height"].as_u64()),
        (Some(160), Some(120))
    );
    assert!(
        duration_ms(mp4).abs_diff(duration_ms(original)) <= 100,
        "{mp4} {original}"
    );
    assert_eq!(original["original"], true);
    assert_eq!(original["is_default"], false);
    let report = report_of(&server, mp4);
    assert!(
        report["format"]["format_name"]
            .as_str()
            .unwrap()
            .contains("mp4")
    );
    let video = pictures(&report);
    assert_eq!(video.len(), 1);
    assert_eq!(video[0]["codec_name"], "av1");
    assert_eq!(video[0]["pix_fmt"], "yuv420p");
    let sound = streams(&report, "audio");
    assert_eq!(sound.len(), 1);
    assert_eq!(sound[0]["codec_name"], "opus");
}

/// ffprobe's codec, profile and packet count of the first picture stream of `path`.
fn picture_summary(path: &std::path::Path) -> (String, String, String) {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-count_packets"])
        .args(["-show_entries", "stream=codec_name,profile,nb_read_packets"])
        .args(["-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe is installed");
    let text = String::from_utf8(out.stdout).unwrap();
    let mut fields = text.trim().split(',').map(str::to_owned);
    (
        fields.next().unwrap_or_default(),
        fields.next().unwrap_or_default(),
        fields.next().unwrap_or_default(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn h264_with_aac_in_mov_is_repackaged_into_mp4_its_streams_copied() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mov = make(
        &dir,
        "a.mov",
        &[
            "-f",
            "lavfi",
            "-i",
            PICTURE,
            "-f",
            "lavfi",
            "-i",
            TONE,
            "-shortest",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ],
    );
    let found = converted(&server, &mov, "a.mov").await;
    let (mp4, original) = versions(&found);
    assert_eq!(mp4["media_type"], "video/mp4");
    assert_eq!(mp4["file_name"], "a.mp4");
    let report = report_of(&server, mp4);
    assert_eq!(pictures(&report)[0]["codec_name"], "h264");
    assert_eq!(streams(&report, "audio")[0]["codec_name"], "aac");
    let path = |version: &Value| server.state().blobs.local_path(&blob(version)).unwrap();
    assert_eq!(
        picture_summary(&path(mp4)),
        picture_summary(&path(original))
    );
    assert_eq!(picture_summary(&path(mp4)).0, "h264");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_10_bit_h264_becomes_10_bit_av1() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mp4 = make(
        &dir,
        "deep.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            PICTURE,
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p10le",
        ],
    );
    let found = converted(&server, &mp4, "deep.mp4").await;
    let (converted, original) = versions(&found);
    let report = report_of(&server, converted);
    assert_eq!(pictures(&report)[0]["codec_name"], "av1");
    assert_eq!(pictures(&report)[0]["pix_fmt"], "yuv420p10le");
    assert_eq!(
        pictures(&report_of(&server, original))[0]["profile"],
        "High 10"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interlaced_h264_becomes_progressive_av1() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mp4 = make(
        &dir,
        "interlaced.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            PICTURE,
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-flags",
            "+ildct+ilme",
            "-x264opts",
            "tff=1",
        ],
    );
    let found = converted(&server, &mp4, "interlaced.mp4").await;
    let (converted, original) = versions(&found);
    let source = report_of(&server, original);
    assert_eq!(pictures(&source)[0]["field_order"], "tt");
    let report = report_of(&server, converted);
    let picture = pictures(&report)[0];
    assert_eq!(picture["codec_name"], "av1");
    assert!(
        matches!(picture["field_order"].as_str(), None | Some("progressive")),
        "{picture}"
    );
    // One frame for each frame, not one for each field.
    let path = |version: &Value| server.state().blobs.local_path(&blob(version)).unwrap();
    assert_eq!(
        picture_summary(&path(converted)).2,
        picture_summary(&path(original)).2
    );
    assert_eq!(picture["avg_frame_rate"], "10/1");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_rgb_video_converts_without_its_rgb_matrix() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mkv = make(
        &dir,
        "rgb.mkv",
        &["-f", "lavfi", "-i", PICTURE, "-c:v", "libx264rgb"],
    );
    let source = report_of_file(&dir.path().join("rgb.mkv"));
    assert_eq!(pictures(&source)[0]["color_space"], "gbr");
    let found = converted(&server, &mkv, "rgb.mkv").await;
    let report = report_of(&server, versions(&found).0);
    let picture = pictures(&report)[0];
    assert_eq!(picture["codec_name"], "av1");
    assert_eq!(picture["pix_fmt"], "yuv420p");
    assert_ne!(picture["color_space"], "gbr");
}

/// Two seconds of noise in six channels laid out as AC-3 lays them out, `5.1(side)`,
/// which libopus does not take as it is.
const SIDE_51: &str = "anoisesrc=d=2:a=0.3,aformat=channel_layouts=5.1(side)";

#[tokio::test(flavor = "multi_thread")]
async fn ac3_of_six_channels_becomes_opus_of_six_in_a_video_and_alone() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mkv = make(
        &dir,
        "surround.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            PICTURE,
            "-f",
            "lavfi",
            "-i",
            SIDE_51,
            "-shortest",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "ac3",
        ],
    );
    let found = converted(&server, &mkv, "surround.mkv").await;
    let report = report_of(&server, versions(&found).0);
    let sound = streams(&report, "audio");
    assert_eq!(
        (
            sound[0]["codec_name"].as_str(),
            sound[0]["channels"].as_u64()
        ),
        (Some("opus"), Some(6))
    );
    let ac3 = make(
        &dir,
        "surround.ac3",
        &["-f", "lavfi", "-i", SIDE_51, "-c:a", "ac3"],
    );
    let found = converted(&server, &ac3, "surround.ac3").await;
    let report = report_of(&server, versions(&found).0);
    let sound = streams(&report, "audio");
    assert_eq!(
        (
            sound[0]["codec_name"].as_str(),
            sound[0]["channels"].as_u64()
        ),
        (Some("opus"), Some(6))
    );
}

/// A PGS subtitle file of one display set that clears the screen at 0.5 s: the segments
/// a `.sup` file holds, each `PG`, its times and its type and size.
fn pgs() -> Vec<u8> {
    let segment = |kind: u8, body: &[u8]| {
        let mut out = b"PG".to_vec();
        out.extend(45_000u32.to_be_bytes());
        out.extend(0u32.to_be_bytes());
        out.push(kind);
        out.extend(u16::try_from(body.len()).unwrap().to_be_bytes());
        out.extend(body);
        out
    };
    // A presentation composition of 160 by 120, no objects; then the end.
    let mut composition = Vec::new();
    composition.extend(160u16.to_be_bytes());
    composition.extend(120u16.to_be_bytes());
    composition.extend([0x10, 0, 0, 0x80, 0, 0, 0]);
    let mut out = segment(0x16, &composition);
    out.extend(segment(0x80, &[]));
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn a_video_keeps_its_first_picture_every_sound_and_its_text_subtitles() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    std::fs::write(
        dir.path().join("a.srt"),
        "1\n00:00:00,000 --> 00:00:00,800\nHello\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("a.sup"), pgs()).unwrap();
    let srt = dir.path().join("a.srt");
    let sup = dir.path().join("a.sup");
    let mkv = make(
        &dir,
        "a.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            PICTURE,
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=10:duration=1",
            "-f",
            "lavfi",
            "-i",
            TONE,
            "-f",
            "lavfi",
            "-i",
            "sine=f=880:d=1",
            "-i",
            srt.to_str().unwrap(),
            "-i",
            sup.to_str().unwrap(),
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-map",
            "3",
            "-map",
            "4",
            "-map",
            "5",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a:0",
            "aac",
            "-c:a:1",
            "ac3",
            "-c:s:0",
            "srt",
            "-c:s:1",
            "copy",
        ],
    );
    let source = report_of_file(&dir.path().join("a.mkv"));
    let subtitles: Vec<_> = streams(&source, "subtitle")
        .iter()
        .map(|stream| stream["codec_name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(subtitles, ["subrip", "hdmv_pgs_subtitle"]);
    let found = converted(&server, &mkv, "a.mkv").await;
    let report = report_of(&server, versions(&found).0);
    let video = pictures(&report);
    assert_eq!(video.len(), 1);
    assert_eq!(
        (video[0]["width"].as_u64(), video[0]["codec_name"].as_str()),
        (Some(160), Some("h264"))
    );
    let sound: Vec<_> = streams(&report, "audio")
        .iter()
        .map(|stream| stream["codec_name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(sound, ["aac", "opus"]);
    let subtitles: Vec<_> = streams(&report, "subtitle")
        .iter()
        .map(|stream| stream["codec_name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(subtitles, ["mov_text"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_hdr_hevc_becomes_av1_of_10_bits_tagged_the_same() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let mp4 = make(
        &dir,
        "hdr.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            PICTURE,
            "-c:v",
            "libx265",
            "-pix_fmt",
            "yuv420p10le",
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
            "-x265-params",
            "log-level=error:hdr10=1:colorprim=bt2020:transfer=smpte2084:\
             colormatrix=bt2020nc:max-cll=1000,400:\
             master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1)",
        ],
    );
    let found = converted(&server, &mp4, "hdr.mp4").await;
    let (converted, original) = versions(&found);
    assert_eq!(
        pictures(&report_of(&server, original))[0]["profile"],
        "Main 10"
    );
    let report = report_of(&server, converted);
    let picture = pictures(&report)[0];
    assert_eq!(picture["codec_name"], "av1");
    assert_eq!(picture["pix_fmt"], "yuv420p10le");
    assert_eq!(picture["color_primaries"], "bt2020");
    assert_eq!(picture["color_transfer"], "smpte2084");
    assert_eq!(picture["color_space"], "bt2020nc");
    // The mastering display and content light level ride along on the frames.
    let path = server.state().blobs.local_path(&blob(converted)).unwrap();
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-read_intervals",
            "%+#1",
        ])
        .args([
            "-show_frames",
            "-show_entries",
            "frame=side_data_list",
            "-of",
            "json",
        ])
        .arg(&path)
        .output()
        .expect("ffprobe is installed");
    let frames: Value = serde_json::from_slice(&out.stdout).unwrap();
    let side_data = frames["frames"][0]["side_data_list"].as_array().unwrap();
    let of = |kind: &str| {
        side_data
            .iter()
            .find(|data| data["side_data_type"] == kind)
            .unwrap_or_else(|| panic!("{kind} in {side_data:?}"))
    };
    assert_eq!(
        of("Mastering display metadata")["max_luminance"],
        "256000/256"
    );
    assert_eq!(of("Content light level metadata")["max_content"], 1000);
    assert_eq!(of("Content light level metadata")["max_average"], 400);
}

/// Makes a sound `name` from two seconds of stereo noise, with `codec_args` (which may
/// add an input first) and a title and an artist.
fn sound(dir: &Scratch, name: &str, codec_args: &[&str]) -> Vec<u8> {
    let mut args = vec!["-f", "lavfi", "-i", "anoisesrc=d=2:c=pink:a=0.3"];
    args.extend(codec_args);
    args.extend([
        "-ac",
        "2",
        "-metadata",
        "title=Song",
        "-metadata",
        "artist=Band",
    ]);
    make(dir, name, &args)
}

/// Commits the sound `bytes` named `name`, and checks its conversion is of `codec` in
/// `format`, of the media type and extension given, its tags kept; its report.
async fn sound_converted(
    server: &TestServer,
    bytes: &[u8],
    name: &str,
    (codec, format, media_type, file_name): (&str, &str, &str, &str),
) -> (Value, Value) {
    let found = converted(server, bytes, name).await;
    let (converted, original) = versions(&found);
    assert_eq!(found["kind"], "audio");
    assert_eq!(converted["kind"], "audio");
    assert_eq!(converted["media_type"], media_type, "{name}");
    assert_eq!(converted["file_name"], file_name, "{name}");
    assert_eq!(original["original"], true);
    assert!(
        duration_ms(converted).abs_diff(duration_ms(original)) <= 100,
        "{converted} {original}"
    );
    let report = report_of(server, converted);
    let format_name = report["format"]["format_name"].as_str().unwrap();
    assert!(
        format_name.split(',').any(|part| part == format),
        "{format_name}"
    );
    let sounds = streams(&report, "audio");
    assert_eq!(sounds.len(), 1, "{name}");
    assert_eq!(sounds[0]["codec_name"], codec, "{name}");
    assert_eq!(tag(&report, "title").as_deref(), Some("Song"), "{name}");
    assert_eq!(tag(&report, "artist").as_deref(), Some("Band"), "{name}");
    (report, found)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sound_of_the_set_in_another_container_is_repackaged_with_its_tags_flac_encoded() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let adts = sound(
        &dir,
        "a.aac",
        &["-c:a", "aac", "-write_id3v2", "1", "-f", "adts"],
    );
    sound_converted(
        &server,
        &adts,
        "a.aac",
        ("aac", "mp4", "audio/mp4", "a.m4a"),
    )
    .await;
    let webm = sound(&dir, "o.webm", &["-c:a", "libopus"]);
    sound_converted(
        &server,
        &webm,
        "o.webm",
        ("opus", "ogg", "audio/ogg", "o.opus"),
    )
    .await;
    let ogg = sound(&dir, "f.oga", &["-c:a", "flac", "-f", "ogg"]);
    sound_converted(
        &server,
        &ogg,
        "f.oga",
        ("flac", "flac", "audio/flac", "f.flac"),
    )
    .await;
}

/// A PNG cover of 300 by 300 in `dir`, its path.
fn cover(dir: &Scratch, name: &str) -> PathBuf {
    make(
        dir,
        name,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=300x300:rate=1:duration=1",
            "-frames:v",
            "1",
        ],
    );
    dir.path().join(name)
}

#[tokio::test(flavor = "multi_thread")]
async fn alac_and_aiff_become_flac_at_their_bit_depth_alac_keeping_its_cover() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let png = cover(&dir, "cover.png");
    let alac = sound(
        &dir,
        "a.m4a",
        &[
            "-i",
            png.to_str().unwrap(),
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c:a",
            "alac",
            "-sample_fmt",
            "s32p",
            "-c:v",
            "png",
            "-disposition:v",
            "attached_pic",
        ],
    );
    let (report, _) = sound_converted(
        &server,
        &alac,
        "a.m4a",
        ("flac", "flac", "audio/flac", "a.flac"),
    )
    .await;
    assert_eq!(streams(&report, "audio")[0]["bits_per_raw_sample"], "24");
    assert_eq!(covers(&report).len(), 1, "{report}");
    // The MP4's own fields are not carried as the sound's tags.
    for field in ["handler_name", "vendor_id", "language", "major_brand"] {
        assert_eq!(tag(&report, field), None, "{field} in {report}");
    }
    assert!(
        tag(&report, "encoder").is_none_or(|encoder| encoder.starts_with("Lavf")),
        "{report}"
    );
    // AIFF carries an artist only in ID3.
    let aiff = sound(&dir, "b.aiff", &["-c:a", "pcm_s16be", "-write_id3v2", "1"]);
    let (report, _) = sound_converted(
        &server,
        &aiff,
        "b.aiff",
        ("flac", "flac", "audio/flac", "b.flac"),
    )
    .await;
    assert_eq!(streams(&report, "audio")[0]["sample_fmt"], "s16");
}

#[tokio::test(flavor = "multi_thread")]
async fn wma_becomes_opus_in_ogg_at_80_kbits_a_channel() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    // Two channels of their own noise, which Opus cannot share bits between.
    let wma = make(
        &dir,
        "a.wma",
        &[
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=d=2:c=pink:a=0.3:seed=1[a];anoisesrc=d=2:c=pink:a=0.3:seed=2[b];\
             [a][b]amerge[out0]",
            "-c:a",
            "wmav2",
            "-b:a",
            "192k",
            "-metadata",
            "title=Song",
            "-metadata",
            "artist=Band",
        ],
    );
    let (report, _) = sound_converted(
        &server,
        &wma,
        "a.wma",
        ("opus", "ogg", "audio/ogg", "a.opus"),
    )
    .await;
    let rate: u64 = report["format"]["bit_rate"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((130_000..=190_000).contains(&rate), "{rate}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_opus_from_a_sound_with_cover_art_has_none_and_its_thumbnail_is_the_originals_cover() {
    let server = TestServer::start().await;
    let dir = Scratch::new();
    let png = cover(&dir, "cover.png");
    let m4a = sound(
        &dir,
        "a.m4a",
        &[
            "-i",
            png.to_str().unwrap(),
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
    let (report, found) = sound_converted(
        &server,
        &m4a,
        "a.m4a",
        ("opus", "ogg", "audio/ogg", "a.opus"),
    )
    .await;
    assert!(covers(&report).is_empty(), "{report}");
    let (opus, original) = versions(&found);
    assert_eq!(covers(&report_of(&server, original)).len(), 1);
    for size in Size::ALL {
        assert!(
            server.state().thumbnails.path(&blob(opus), size).is_some(),
            "{size:?}"
        );
    }
}
