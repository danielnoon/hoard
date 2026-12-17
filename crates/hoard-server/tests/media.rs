//! An item's files and their thumbnails over HTTP: what is served, the ranges, and who
//! may have them.

mod support;

use hoard_api::{ItemId, Role};
use hoard_server::blobs::BlobId;
use hoard_server::thumbnails::Size;
use hyper::Method;
use serde_json::json;
use support::{ItemSpec, Reply, TestServer};

/// Bytes that do not repeat, 1000 of them.
fn bytes() -> Vec<u8> {
    (0..1000u32).map(|i| (i * 7 % 251) as u8).collect()
}

fn file_path(item: ItemId, blob: &BlobId) -> String {
    format!("/api/items/{item}/files/{blob}")
}

fn thumbnail_path(item: ItemId, blob: &BlobId, size: u32) -> String {
    format!("/api/items/{item}/files/{blob}/thumbnails/{size}")
}

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

/// The headers every file and thumbnail answer carries.
fn assert_served_headers(reply: &Reply, content_type: &str, etag: &str) {
    assert_eq!(
        reply.header("content-type"),
        Some(content_type),
        "{reply:?}"
    );
    assert_eq!(reply.header("accept-ranges"), Some("bytes"));
    assert_eq!(reply.header("etag"), Some(format!("\"{etag}\"").as_str()));
    assert_eq!(
        reply.header("cache-control"),
        Some("private, max-age=31536000, immutable")
    );
    assert_eq!(reply.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(reply.header("content-security-policy"), Some("sandbox"));
}

#[tokio::test]
async fn a_file_is_served_whole_with_its_headers() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, Some("image/png")))
        .await;
    let blob = BlobId::of(&data);
    let reply = server.get(&file_path(item, &blob)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.body.as_ref(), data.as_slice());
    assert_served_headers(&reply, "image/png", &blob.to_string());
    assert_eq!(reply.header("content-length"), Some("1000"));
    assert!(reply.header("content-range").is_none());
}

#[tokio::test]
async fn a_file_without_a_media_type_is_an_octet_stream_and_an_attachment_is_served_too() {
    let server = TestServer::start().await;
    let item = server
        .add_item(
            ItemSpec::default()
                .bytes(b"page", None)
                .attachment(b"subtitles", Some("text/vtt")),
        )
        .await;
    let page = server.get(&file_path(item, &BlobId::of(b"page"))).await;
    assert_eq!(page.status, 200, "{page:?}");
    assert_eq!(
        page.header("content-type"),
        Some("application/octet-stream")
    );
    let attachment = server
        .get(&file_path(item, &BlobId::of(b"subtitles")))
        .await;
    assert_eq!(attachment.status, 200, "{attachment:?}");
    assert_eq!(attachment.body.as_ref(), b"subtitles");
    assert_eq!(attachment.header("content-type"), Some("text/vtt"));
}

async fn range(server: &TestServer, path: &str, header: &str) -> Reply {
    server
        .request_with(Method::GET, path, &[("range", header)])
        .await
}

#[tokio::test]
async fn a_single_range_is_a_206_of_exactly_those_bytes() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, None))
        .await;
    let path = file_path(item, &BlobId::of(&data));
    for (header, from, to) in [
        ("bytes=0-0", 0, 0),
        ("bytes=10-19", 10, 19),
        ("bytes=990-", 990, 999),
        ("bytes=-10", 990, 999),
        // An end past the last byte is clamped.
        ("bytes=990-5000", 990, 999),
        // A suffix longer than the file is all of it.
        ("bytes=-5000", 0, 999),
    ] {
        let reply = range(&server, &path, header).await;
        assert_eq!(reply.status, 206, "{header}: {reply:?}");
        assert_eq!(reply.body.as_ref(), &data[from..=to], "{header}");
        assert_eq!(
            reply.header("content-range"),
            Some(format!("bytes {from}-{to}/1000").as_str()),
            "{header}"
        );
        assert_eq!(
            reply.header("content-length"),
            Some((to - from + 1).to_string().as_str())
        );
        assert_served_headers(
            &reply,
            "application/octet-stream",
            &BlobId::of(&data).to_string(),
        );
    }
}

#[tokio::test]
async fn a_range_outside_the_file_is_416_and_one_that_is_not_understood_is_ignored() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, None))
        .await;
    let path = file_path(item, &BlobId::of(&data));
    for header in ["bytes=1000-", "bytes=1000-1100", "bytes=5000-", "bytes=-0"] {
        let reply = range(&server, &path, header).await;
        assert_error(&reply, 416, "range_not_satisfiable");
        assert_eq!(
            reply.header("content-range"),
            Some("bytes */1000"),
            "{header}"
        );
    }
    for header in [
        "bytes=abc",
        "bytes=9-3",
        "items=0-9",
        "bytes=0-9,20-29",
        "bytes=",
        "bytes=99999999999999999999-",
    ] {
        let reply = range(&server, &path, header).await;
        assert_eq!(reply.status, 200, "{header}: {reply:?}");
        assert_eq!(reply.body.as_ref(), data.as_slice(), "{header}");
    }
}

#[tokio::test]
async fn a_range_of_an_empty_file_is_416_unless_it_is_a_suffix() {
    let server = TestServer::start().await;
    let item = server.add_item(ItemSpec::default().bytes(b"", None)).await;
    let path = file_path(item, &BlobId::of(b""));
    let whole = server.get(&path).await;
    assert_eq!(whole.status, 200, "{whole:?}");
    assert!(whole.body.is_empty());
    assert_eq!(whole.header("content-length"), Some("0"));
    for header in ["bytes=0-", "bytes=0-0", "bytes=-0"] {
        let reply = range(&server, &path, header).await;
        assert_error(&reply, 416, "range_not_satisfiable");
        assert_eq!(reply.header("content-range"), Some("bytes */0"));
    }
    // A suffix is satisfiable, which a 206 cannot express: the empty file, as 200.
    let reply = range(&server, &path, "bytes=-1").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert!(reply.body.is_empty());
    assert!(reply.header("content-range").is_none());
}

#[tokio::test]
async fn a_thumbnail_is_the_avif_made_from_the_blob() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, Some("image/png")))
        .await;
    let blob = BlobId::of(&data);
    // Not made yet.
    let reply = server.get(&thumbnail_path(item, &blob, 256)).await;
    assert_error(&reply, 404, "not_found");
    let thumbnail = b"an avif, as far as the server can tell".to_vec();
    server.write_thumbnail(&blob, Size::Small, &thumbnail);
    let reply = server.get(&thumbnail_path(item, &blob, 256)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.body.as_ref(), thumbnail.as_slice());
    assert_served_headers(&reply, "image/avif", &format!("{blob}-256"));
    assert_eq!(
        reply.header("content-length"),
        Some(thumbnail.len().to_string().as_str())
    );
    // The other size has not been made.
    let reply = server.get(&thumbnail_path(item, &blob, 512)).await;
    assert_error(&reply, 404, "not_found");
    // Ranges, as for a file.
    let path = thumbnail_path(item, &blob, 256);
    let reply = range(&server, &path, "bytes=3-7").await;
    assert_eq!(reply.status, 206, "{reply:?}");
    assert_eq!(reply.body.as_ref(), &thumbnail[3..=7]);
    let total = thumbnail.len();
    assert_eq!(
        reply.header("content-range"),
        Some(format!("bytes 3-7/{total}").as_str())
    );
    let reply = range(&server, &path, &format!("bytes={total}-")).await;
    assert_error(&reply, 416, "range_not_satisfiable");
    assert_eq!(
        reply.header("content-range"),
        Some(format!("bytes */{total}").as_str())
    );
    // Another size is a mistake in the request.
    let reply = server.get(&thumbnail_path(item, &blob, 128)).await;
    assert_error(&reply, 400, "invalid_request");
    let reply = server
        .get(&format!("/api/items/{item}/files/{blob}/thumbnails/big"))
        .await;
    assert_error(&reply, 400, "invalid_request");
}

#[tokio::test]
async fn what_the_caller_may_not_have_or_that_does_not_exist_is_not_found() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, None))
        .await;
    let blob = BlobId::of(&data);
    let other_data = b"another item's bytes".to_vec();
    let other = server
        .add_item(ItemSpec::default().bytes(&other_data, None))
        .await;
    let other_blob = BlobId::of(&other_data);
    server.write_thumbnail(&other_blob, Size::Small, b"thumb");

    let missing = ItemId::from_bytes([9; 16]);
    for path in [
        file_path(missing, &blob),
        // A blob another item refers to, and one nothing does.
        file_path(item, &other_blob),
        file_path(item, &BlobId::of(b"nothing")),
        thumbnail_path(item, &other_blob, 256),
        thumbnail_path(missing, &other_blob, 256),
    ] {
        let reply = server.get(&path).await;
        assert_error(&reply, 404, "not_found");
    }
    assert_eq!(server.get(&file_path(other, &other_blob)).await.status, 200);
    assert_eq!(
        server
            .get(&thumbnail_path(other, &other_blob, 256))
            .await
            .status,
        200
    );

    // A blob ID that does not parse.
    for bad in ["nothing", "b3:abc", &"0".repeat(64)] {
        let reply = server.get(&format!("/api/items/{item}/files/{bad}")).await;
        assert_error(&reply, 400, "invalid_request");
        let reply = server
            .get(&format!("/api/items/{item}/files/{bad}/thumbnails/256"))
            .await;
        assert_error(&reply, 400, "invalid_request");
    }
}

#[tokio::test]
async fn a_sensitive_item_is_for_those_who_see_sensitive_items() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, None).sensitive())
        .await;
    let blob = BlobId::of(&data);
    server.write_thumbnail(&blob, Size::Large, b"thumb");
    let (file, thumbnail) = (file_path(item, &blob), thumbnail_path(item, &blob, 512));
    // The owner has not turned sensitive items on.
    assert_error(&server.get(&file).await, 404, "not_found");
    assert_error(&server.get(&thumbnail).await, 404, "not_found");
    let viewer = server.pair("Vi", Role::Viewer).await;
    assert_error(&server.device(&viewer).get(&file).await, 404, "not_found");

    let reply = server
        .send(
            Method::PATCH,
            "/api/users/1",
            json!({"sensitive_granted": true}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = server
        .send(
            Method::PATCH,
            "/api/me/device",
            json!({"shows_sensitive": true}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(server.get(&file).await.status, 200);
    assert_eq!(server.get(&thumbnail).await.status, 200);
}

#[tokio::test]
async fn a_trashed_item_is_for_those_who_may_triage() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, None).trashed_at(5))
        .await;
    let blob = BlobId::of(&data);
    server.write_thumbnail(&blob, Size::Small, b"thumb");
    let (file, thumbnail) = (file_path(item, &blob), thumbnail_path(item, &blob, 256));
    let viewer = server.pair("Vi", Role::Viewer).await;
    let editor = server.pair("Ed", Role::Editor).await;
    for path in [&file, &thumbnail] {
        assert_error(&server.device(&viewer).get(path).await, 404, "not_found");
        assert_eq!(server.device(&editor).get(path).await.status, 200);
        assert_eq!(server.get(path).await.status, 200);
    }
}

#[tokio::test]
async fn a_token_is_needed_and_a_viewer_is_enough() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, None))
        .await;
    let blob = BlobId::of(&data);
    server.write_thumbnail(&blob, Size::Small, b"thumb");
    let viewer = server.pair("Vi", Role::Viewer).await;
    for path in [file_path(item, &blob), thumbnail_path(item, &blob, 256)] {
        assert_error(
            &server.network(None).get(&path).await,
            401,
            "unauthenticated",
        );
        let reply = server.device(&viewer).get(&path).await;
        assert_eq!(reply.status, 200, "{reply:?}");
    }
}

#[tokio::test]
async fn head_answers_a_get_without_range_s_status_and_headers_and_no_body() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, Some("image/png")))
        .await;
    let blob = BlobId::of(&data);
    server.write_thumbnail(&blob, Size::Small, b"thumb");
    let viewer = server.pair("Vi", Role::Viewer).await;
    let gone = file_path(item, &BlobId::of(b"nothing"));
    for path in [
        file_path(item, &blob),
        thumbnail_path(item, &blob, 256),
        thumbnail_path(item, &blob, 512),
        gone,
    ] {
        for ranged in [None, Some("bytes=1-3"), Some("bytes=5000-")] {
            let headers: Vec<(&str, &str)> = ranged.map(|r| ("range", r)).into_iter().collect();
            let get = server
                .device(&viewer)
                .request_with(Method::GET, &path, &[])
                .await;
            // HEAD ignores `Range`: it is a GET's answer without one, never 206 or 416.
            let head = server
                .device(&viewer)
                .request_with(Method::HEAD, &path, &headers)
                .await;
            assert_eq!(head.status, get.status, "{path} {ranged:?}");
            assert_ne!(head.status, 206);
            assert_ne!(head.status, 416);
            assert!(head.body.is_empty(), "{path}");
            for name in [
                "content-type",
                "content-length",
                "content-range",
                "accept-ranges",
                "etag",
                "cache-control",
            ] {
                assert_eq!(
                    head.header(name),
                    get.header(name),
                    "{path} {ranged:?} {name}"
                );
            }
        }
    }
    let head = server
        .device(&viewer)
        .request_with(Method::HEAD, &file_path(item, &blob), &[])
        .await;
    assert_eq!(head.header("content-length"), Some("1000"));
    // Over the socket too.
    let head = server
        .request_with(Method::HEAD, &file_path(item, &blob), &[])
        .await;
    assert_eq!(
        (head.status, head.header("content-length")),
        (200, Some("1000"))
    );
}

#[tokio::test]
async fn every_grid_item_names_the_blob_its_thumbnail_is_made_from() {
    let server = TestServer::start().await;
    server
        .add_item(ItemSpec::titled("a").bytes(b"live", None))
        .await;
    server
        .add_item(ItemSpec::titled("b").bytes(b"trashed", None).trashed_at(5))
        .await;
    for (path, bytes) in [
        ("/api/places/all/items", &b"live"[..]),
        ("/api/places/inbox/items", b"live"),
        ("/api/places/trash/items", b"trashed"),
        ("/api/search", b"live"),
    ] {
        let reply = server.get(path).await;
        assert_eq!(reply.status, 200, "{path}: {reply:?}");
        assert_eq!(
            reply.json()["items"][0]["file"],
            BlobId::of(bytes).to_string(),
            "{path}"
        );
    }
}

/// Requests `item`'s file `blob` while the blob store's removal is held and the file is
/// already gone, as when a purge has removed it but the request read the rows before the
/// purge deleted them. Once the request has parked for its re-check under a pin, the
/// item's rows are deleted if `purged`, and the removal is dropped.
async fn request_during_a_removal(
    server: &TestServer,
    item: ItemId,
    blob: BlobId,
    purged: bool,
) -> Reply {
    let blobs = &server.state().blobs;
    let removal = blobs.removal().await;
    assert!(blobs.remove(&blob, &removal).await.unwrap());
    let mut waiting = blobs.waiting();
    let release = async {
        // A bound that turns a request that never re-checks into a failure.
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            waiting.wait_for(|waiting| waiting.pins == 1),
        )
        .await
        .expect("the request waited for a pin to check again")
        .unwrap();
        if purged {
            server
                .state()
                .database
                .write(move |tx| {
                    tx.execute(
                        "DELETE FROM items WHERE id = ?1",
                        [item.as_bytes().as_slice()],
                    )
                })
                .await
                .unwrap();
        }
        drop(removal);
    };
    let path = file_path(item, &blob);
    let (reply, ()) = tokio::join!(server.get(&path), release);
    reply
}

#[tokio::test]
async fn a_file_purged_under_the_request_is_not_found() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, None))
        .await;
    let reply = request_during_a_removal(&server, item, BlobId::of(&data), true).await;
    assert_error(&reply, 404, "not_found");
}

#[tokio::test]
async fn a_file_missing_while_its_rows_remain_is_a_failure_of_the_server() {
    let server = TestServer::start().await;
    let data = bytes();
    let item = server
        .add_item(ItemSpec::default().bytes(&data, None))
        .await;
    let reply = request_during_a_removal(&server, item, BlobId::of(&data), false).await;
    assert_error(&reply, 500, "internal");
}
