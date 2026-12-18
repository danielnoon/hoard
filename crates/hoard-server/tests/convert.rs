//! The `convert` job through the API: a committed picture or animation outside the set
//! becomes ready with its conversion as the page's default version and the file as added
//! as its original (docs/design/server.md, "Converting"). The media is made at test time
//! with `ffmpeg`, which these tests need; `ffprobe` and `image` read the results.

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
use serde_json::{Value, json};
use support::{Reply, Scratch, TestServer};
use tokio::net::UnixStream;

const OFFSET_TYPE: &str = "application/offset+octet-stream";

/// How long a test waits for the jobs.
const JOB_WAIT: Duration = Duration::from_secs(60);

/// Runs `ffmpeg` to make `name` in `dir`; its bytes, or `None` when it fails.
fn try_make(dir: &Scratch, name: &str, args: &[&str]) -> Option<Vec<u8>> {
    let path: PathBuf = dir.path().join(name);
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(&path)
        .status()
        .expect("ffmpeg is installed: these tests need it");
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
