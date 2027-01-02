//! Committing uploads into items: `POST /api/items` over the real socket and TCP
//! (docs/design/server.md#ingest).

mod support;

use std::path::PathBuf;
use std::time::Duration;

use hoard_api::{ITEM_PAGES, Role, ServerEvent};
use hoard_server::blobs::BlobId;
use hoard_server::events::Next;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use support::{HANG, ItemSpec, Paired, Reply, TestServer};
use tokio::net::TcpStream;

const OFFSET_TYPE: &str = "application/offset+octet-stream";

/// Where a request goes and as whom.
#[derive(Clone)]
enum Client {
    Owner(PathBuf),
    Tcp(u16, Option<String>),
}

impl Client {
    fn owner(server: &TestServer) -> Client {
        Client::Owner(server.socket().to_owned())
    }

    fn device(server: &TestServer, paired: &Paired) -> Client {
        Client::Tcp(server.port(), Some(paired.token.clone()))
    }

    async fn http(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Reply {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "localhost");
        if let Client::Tcp(_, Some(token)) = self {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Full::new(Bytes::from(body))).unwrap();
        let response = match self {
            Client::Owner(socket) => {
                let stream = hoard_server::local_endpoint::connect(socket).await.unwrap();
                send(TokioIo::new(stream), request).await
            }
            Client::Tcp(port, _) => {
                let stream = TcpStream::connect(("127.0.0.1", *port)).await.unwrap();
                send(TokioIo::new(stream), request).await
            }
        };
        let (status, headers, body) = response;
        Reply {
            status,
            headers,
            body,
        }
    }

    async fn json(&self, method: Method, path: &str, body: Value) -> Reply {
        self.http(
            method,
            path,
            &[("content-type", "application/json")],
            body.to_string().into_bytes(),
        )
        .await
    }

    async fn get(&self, path: &str) -> Reply {
        self.http(Method::GET, path, &[], Vec::new()).await
    }

    /// Makes an upload of `bytes` with `metadata` as its `Upload-Metadata` pairs (values
    /// in plain text), sends the bytes, and returns its ID.
    async fn upload(&self, bytes: &[u8], metadata: &[(&str, &str)]) -> String {
        let id = self.begin(bytes.len() as u64, metadata).await;
        let reply = self.patch(&id, 0, bytes).await;
        assert_eq!(reply.status, 204, "{reply:?}");
        id
    }

    /// Makes an upload of `length` bytes, none sent yet.
    async fn begin(&self, length: u64, metadata: &[(&str, &str)]) -> String {
        let length = length.to_string();
        let metadata = metadata
            .iter()
            .map(|(key, value)| format!("{key} {}", base64(value.as_bytes())))
            .collect::<Vec<_>>()
            .join(",");
        let mut headers = vec![("tus-resumable", "1.0.0"), ("upload-length", &length)];
        if !metadata.is_empty() {
            headers.push(("upload-metadata", &metadata));
        }
        let reply = self
            .http(Method::POST, "/api/uploads", &headers, Vec::new())
            .await;
        assert_eq!(reply.status, 201, "{reply:?}");
        reply
            .header("location")
            .unwrap()
            .strip_prefix("/api/uploads/")
            .unwrap()
            .to_owned()
    }

    async fn patch(&self, id: &str, offset: u64, bytes: &[u8]) -> Reply {
        let offset = offset.to_string();
        self.http(
            Method::PATCH,
            &format!("/api/uploads/{id}"),
            &[
                ("tus-resumable", "1.0.0"),
                ("upload-offset", &offset),
                ("content-type", OFFSET_TYPE),
            ],
            bytes.to_vec(),
        )
        .await
    }

    async fn head(&self, id: &str) -> Reply {
        self.http(
            Method::HEAD,
            &format!("/api/uploads/{id}"),
            &[("tus-resumable", "1.0.0")],
            Vec::new(),
        )
        .await
    }

    async fn commit(&self, body: Value) -> Reply {
        self.json(Method::POST, "/api/items", body).await
    }

    async fn item(&self, id: &str) -> Value {
        let reply = self.get(&format!("/api/items/{id}")).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        reply.json()
    }
}

async fn send<I>(io: I, request: Request<Full<Bytes>>) -> (u16, hyper::HeaderMap, Bytes)
where
    I: hyper::rt::Read + hyper::rt::Write + Send + Unpin + 'static,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(connection);
    let response = sender.send_request(request).await.unwrap();
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, body)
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

/// A PNG of one row whose grey pixels are `seed`'s bytes: media in the set that differs
/// with `seed`, so that the probe takes it and no two seeds are one file.
fn media(seed: &[u8]) -> Vec<u8> {
    let width = u32::try_from(seed.len()).unwrap();
    let picture = image::GrayImage::from_raw(width, 1, seed.to_vec()).expect("a seed of bytes");
    let mut png = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("a PNG is written");
    png.into_inner()
}

fn id_of(reply: &Reply) -> String {
    reply.json()["item"].as_str().unwrap().to_owned()
}

fn outcome(reply: &Reply) -> String {
    reply.json()["outcome"].as_str().unwrap().to_owned()
}

fn error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

async fn count(server: &TestServer, table: &str) -> i64 {
    server
        .sql_integer(&format!("SELECT count(*) FROM {table}"))
        .await
}

#[tokio::test]
async fn a_commit_of_one_upload_makes_an_item_in_the_inbox() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let bytes = &media(b"cat picture");
    let upload = owner
        .upload(bytes, &[("filename", "cat.png"), ("filetype", "image/png")])
        .await;

    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    assert_eq!(outcome(&reply), "added");
    let item = owner.item(&id_of(&reply)).await;

    let me = owner.get("/api/me").await.json()["user"]["id"].clone();
    assert_eq!(item["inbox"], true);
    assert_eq!(item["added_by"], me);
    assert_eq!(item["kind"], "image");
    let pages = item["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1);
    let versions = pages[0]["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0]["blob"], BlobId::of(bytes).to_string());
    assert_eq!(versions[0]["size"], bytes.len());
    assert_eq!(versions[0]["file_name"], "cat.png");
    assert_eq!(versions[0]["media_type"], "image/png");
    assert_eq!(owner.head(&upload).await.status, 404);
    assert!(!server.upload_file(&upload).exists());
}

#[tokio::test]
async fn several_uploads_are_the_pages_of_one_item_in_the_order_given() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let first = owner
        .upload(&media(b"page one"), &[("filename", "1.png")])
        .await;
    let second = owner
        .upload(&media(b"page two"), &[("filename", "2.png")])
        .await;
    let third = owner
        .upload(&media(b"page three"), &[("filename", "3.png")])
        .await;
    // One page's bytes already back another item.
    let old = owner.upload(&media(b"page two"), &[]).await;
    let reply = owner.commit(json!({"uploads": [old]})).await;
    assert_eq!(outcome(&reply), "added");
    let old_item = id_of(&reply);

    let reply = owner
        .commit(json!({"uploads": [third, first, second]}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    assert_eq!(outcome(&reply), "added");
    assert_ne!(id_of(&reply), old_item);
    let item = owner.item(&id_of(&reply)).await;
    // The answer names the pages in the order of the uploads.
    let ids: Vec<&Value> = item["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| &page["id"])
        .collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(reply.json()["pages"], json!(ids));
    let names: Vec<&str> = item["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["versions"][0]["file_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["3.png", "1.png", "2.png"]);
    assert_eq!(count(&server, "items").await, 2);
}

#[tokio::test]
async fn the_kind_comes_from_the_type_then_the_extension_then_image() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    for (metadata, kind) in [
        (
            vec![("filetype", "video/mp4"), ("filename", "x.png")],
            "video",
        ),
        (vec![("filetype", "audio/flac")], "audio"),
        (vec![("filename", "clip.MKV")], "video"),
        (vec![("filename", "notes.txt")], "image"),
        (vec![], "image"),
    ] {
        let upload = owner
            .upload(format!("{metadata:?}").as_bytes(), &metadata)
            .await;
        let mut events = server.events(None).await;
        // The probe refuses these bytes, which are no media, once it has the store's
        // removal gate: a pin keeps the item, and its guess, until the test has read it.
        // The commit pins too, and the gate prefers a removal that waits, so no removal
        // may be waiting when the commit asks: the previous item's probe has ended, and
        // this item's probe is enqueued only by the commit's write, after its pin.
        let pin = server.state().blobs.pin().await;
        let reply = owner.commit(json!({"uploads": [upload]})).await;
        assert_eq!(reply.status, 201, "{reply:?}");
        assert_eq!(
            owner.item(&id_of(&reply)).await["kind"],
            kind,
            "{metadata:?}"
        );
        drop(pin);
        probe_ended(&mut events).await;
    }
}

/// Waits until a `probe` job has ended, as the only one running does.
async fn probe_ended(events: &mut support::EventStream) {
    loop {
        let event = events.data().await;
        if event["type"] == "job"
            && event["kind"] == "probe"
            && matches!(
                event["happened"]["state"].as_str(),
                Some("succeeded" | "failed")
            )
        {
            return;
        }
    }
}

#[tokio::test]
async fn tags_are_applied_by_id_and_by_name_and_a_new_name_makes_a_root_tag() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let cats = owner
        .json(Method::POST, "/api/tags", json!({"name": "Cats"}))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    let upload = owner.upload(&media(b"tagged"), &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": [cats, "dogs", "Fresh"]}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let item = owner.item(&id_of(&reply)).await;
    let mut names: Vec<&str> = item["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["Cats", "Fresh", "dogs"]);
    // A name made by the commit is a tag at the root.
    assert_eq!(count(&server, "tags").await, 3);
    assert_eq!(
        server
            .sql_integer("SELECT count(*) FROM tags WHERE parent_id IS NULL")
            .await,
        3
    );

    // A tag that does not exist is refused, and the upload stays.
    let upload = owner.upload(&media(b"untagged"), &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": [9999]}))
        .await;
    error(&reply, 400, "invalid_request");
    assert_eq!(owner.head(&upload).await.status, 200);
    assert_eq!(count(&server, "items").await, 1);
}

#[tokio::test]
async fn collections_get_the_item_at_the_end_and_an_unknown_or_smart_one_is_refused() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let make = |body: Value| {
        let owner = owner.clone();
        async move {
            let reply = owner.json(Method::POST, "/api/collections", body).await;
            assert_eq!(reply.status, 201, "{reply:?}");
            reply.json()["id"].as_i64().unwrap()
        }
    };
    let shelf = make(json!({"name": "Shelf"})).await;
    let smart = make(json!({"name": "Smart", "smart": {"query": "title:cats"}})).await;
    let mut stream = server.events(None).await;
    let mut ids = Vec::new();
    for bytes in [&b"one"[..], b"two"] {
        let upload = owner.upload(&media(bytes), &[]).await;
        let reply = owner
            .commit(json!({"uploads": [upload], "collections": [shelf]}))
            .await;
        assert_eq!(reply.status, 201, "{reply:?}");
        ids.push(id_of(&reply));
        // Listed once it is ready, which its first notice says.
        assert_eq!(change(&mut stream).await["items"], json!([id_of(&reply)]));
    }
    let reply = owner
        .get(&format!("/api/collections/{shelf}/items?sort=collection"))
        .await;
    let listed: Vec<String> = reply.json()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(listed, ids);

    for collection in [json!(9999), json!(smart)] {
        let upload = owner.upload(&media(b"refused"), &[]).await;
        let reply = owner
            .commit(json!({"uploads": [upload], "collections": [collection]}))
            .await;
        error(&reply, 400, "invalid_request");
        assert_eq!(owner.head(&upload).await.status, 200);
    }
    assert_eq!(count(&server, "items").await, 2);
}

/// Commits `bytes` as a new item and answers its ID.
async fn added(owner: &Client, bytes: &[u8]) -> String {
    let upload = owner.upload(bytes, &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    id_of(&reply)
}

#[tokio::test]
async fn bytes_that_back_a_page_apply_the_commit_to_that_item() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let shelf = owner
        .json(Method::POST, "/api/collections", json!({"name": "Shelf"}))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    let item = added(&owner, &media(b"same")).await;

    let upload = owner.upload(&media(b"same"), &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["Cats"], "collections": [shelf]}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(outcome(&reply), "existing");
    assert_eq!(id_of(&reply), item);
    assert_eq!(count(&server, "items").await, 1);
    let found = owner.item(&item).await;
    assert_eq!(found["tags"][0]["name"], "Cats");
    assert_eq!(reply.json()["pages"], json!([found["pages"][0]["id"]]));
    assert_eq!(found["collections"][0]["id"], shelf);
    assert_eq!(owner.head(&upload).await.status, 404);
    assert!(!server.upload_file(&upload).exists());
}

#[tokio::test]
async fn a_match_in_the_trash_is_restored() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let item = added(&owner, &media(b"trashed")).await;
    let reply = owner
        .json(
            Method::PATCH,
            &format!("/api/items/{item}"),
            json!({"trashed": true}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");

    let upload = owner.upload(&media(b"trashed"), &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["Back"]}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(outcome(&reply), "restored");
    assert_eq!(id_of(&reply), item);
    let found = owner.item(&item).await;
    assert_eq!(found["trashed_at"], Value::Null);
    assert_eq!(found["tags"][0]["name"], "Back");
    assert_eq!(reply.json()["pages"], json!([found["pages"][0]["id"]]));
    assert_eq!(count(&server, "items").await, 1);
}

#[tokio::test]
async fn bytes_that_back_only_an_attachment_are_no_match() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let holder = server.add_item(support::ItemSpec::default()).await;
    let blob = BlobId::of(&media(b"attached")).to_string();
    server
        .sql(
            "INSERT INTO blobs (id, size) VALUES (?1, 8)",
            vec![blob.clone().into()],
        )
        .await;
    server
        .sql(
            "INSERT INTO attachments (item_id, role, blob_id, added_at) VALUES (?1, 'notes', ?2, 0)",
            vec![holder.as_bytes().to_vec().into(), blob.into()],
        )
        .await;
    let upload = owner.upload(&media(b"attached"), &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    assert_eq!(outcome(&reply), "added");
    assert_ne!(id_of(&reply), holder.to_string());
}

#[tokio::test]
async fn bytes_held_only_by_an_item_the_caller_does_not_see_are_reported_hidden() {
    let server = TestServer::sharing().await;
    let owner = Client::owner(&server);
    let editor = server.pair("Ed", Role::Editor).await;
    let editor = Client::device(&server, &editor);
    let item = added(&owner, &media(b"secret")).await;
    let reply = owner
        .json(
            Method::PATCH,
            &format!("/api/items/{item}"),
            json!({"sensitive": true}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let changed = "SELECT changed_at FROM items";
    let before = server.sql_integer(changed).await;
    // The probe of the new item has finished, so its notices are not mistaken for the
    // commit's.
    let deadline = std::time::Instant::now() + HANG;
    while server.sql_integer("SELECT count(*) FROM jobs").await > 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the probe's jobs did not finish"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the probe's jobs finished; the 20 s deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let upload = editor.upload(&media(b"secret"), &[]).await;
    let mut published = server.hub().subscribe(None);
    let reply = editor
        .commit(json!({"uploads": [upload], "tags": ["Cats"]}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(
        reply.json(),
        json!({"outcome": "hidden", "item": null, "pages": []})
    );
    assert_eq!(count(&server, "items").await, 1);
    assert_eq!(count(&server, "item_tags").await, 0);
    assert_eq!(count(&server, "collection_items").await, 0);
    assert_eq!(server.sql_integer(changed).await, before);
    assert_eq!(editor.head(&upload).await.status, 404);
    assert!(!server.upload_file(&upload).exists());
    // A hidden outcome changed nothing, so nothing is told. The probe's own notices were
    // published before its job's row went; its job events may still be on their way, and
    // are not the commit's. The sentinel is published after the commit replied, so
    // anything the commit told would come before it.
    let sentinel = server.publish_sentinel();
    tokio::time::timeout(HANG, async {
        loop {
            let Next::Event(published) = published.next().await.expect("the hub is open") else {
                continue;
            };
            match published.event {
                ServerEvent::Job { .. } => {}
                ServerEvent::ItemsChanged { items, .. } if items[0].to_string() == sentinel => {
                    break;
                }
                other => panic!("something was published: {other:?}"),
            }
        }
    })
    .await
    .expect("the sentinel came");
}

#[tokio::test]
async fn of_several_holders_an_untrashed_one_comes_first_then_the_oldest() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let older = added(&owner, &media(b"shared")).await;
    // Another item holding the same bytes as one of its pages.
    let first = owner.upload(&media(b"shared"), &[]).await;
    let other = owner.upload(&media(b"other"), &[]).await;
    let reply = owner.commit(json!({"uploads": [other, first]})).await;
    assert_eq!(outcome(&reply), "added");
    let newer = id_of(&reply);
    let holding = reply.json()["pages"][1].clone();
    assert!(older < newer);

    let trash = |id: &str, trashed: bool| {
        let (owner, path) = (owner.clone(), format!("/api/items/{id}"));
        async move {
            let reply = owner
                .json(Method::PATCH, &path, json!({"trashed": trashed}))
                .await;
            assert_eq!(reply.status, 204, "{reply:?}");
        }
    };
    trash(&older, true).await;
    let upload = owner.upload(&media(b"shared"), &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(outcome(&reply), "existing");
    assert_eq!(id_of(&reply), newer);
    assert_eq!(reply.json()["pages"], json!([holding]));

    trash(&older, false).await;
    let upload = owner.upload(&media(b"shared"), &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(outcome(&reply), "existing");
    assert_eq!(id_of(&reply), older);
}

#[tokio::test]
async fn two_commits_of_the_same_bytes_at_once_make_one_item() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let (a, b) = (
        owner.upload(&media(b"twin"), &[]).await,
        owner.upload(&media(b"twin"), &[]).await,
    );
    let (first, second) = tokio::join!(
        owner.commit(json!({"uploads": [a]})),
        owner.commit(json!({"uploads": [b]})),
    );
    let mut outcomes = [outcome(&first), outcome(&second)];
    outcomes.sort();
    assert_eq!(outcomes, ["added", "existing"]);
    assert_eq!(id_of(&first), id_of(&second));
    let mut statuses = [first.status, second.status];
    statuses.sort();
    assert_eq!(statuses, [200, 201]);
    assert_eq!(count(&server, "items").await, 1);
}

#[tokio::test]
async fn a_commit_is_refused_without_consuming_anything() {
    let server = TestServer::sharing().await;
    let owner = Client::owner(&server);
    let viewer = server.pair("Vi", Role::Viewer).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let (viewer, editor) = (
        Client::device(&server, &viewer),
        Client::device(&server, &editor),
    );
    let nobody = Client::Tcp(server.port(), None);
    let upload = owner.upload(&media(b"mine"), &[]).await;
    let other = owner.upload(&media(b"also mine"), &[]).await;

    error(
        &nobody.commit(json!({"uploads": [upload]})).await,
        401,
        "unauthenticated",
    );
    error(
        &viewer.commit(json!({"uploads": [upload]})).await,
        403,
        "forbidden",
    );
    // Not the caller's, not an ID, not there.
    error(
        &editor.commit(json!({"uploads": [upload]})).await,
        404,
        "not_found",
    );
    error(
        &owner.commit(json!({"uploads": ["nope"]})).await,
        404,
        "not_found",
    );
    error(
        &owner.commit(json!({"uploads": ["0".repeat(32)]})).await,
        404,
        "not_found",
    );
    // One bad upload among good ones takes none.
    error(
        &owner
            .commit(json!({"uploads": [upload, "0".repeat(32)]}))
            .await,
        404,
        "not_found",
    );
    // An empty list, a repeat, a field it does not know.
    error(
        &owner.commit(json!({"uploads": []})).await,
        400,
        "invalid_request",
    );
    error(
        &owner.commit(json!({"uploads": [upload, upload]})).await,
        400,
        "invalid_request",
    );
    error(
        &owner.commit(json!({"uploads": [upload], "extra": 1})).await,
        400,
        "invalid_request",
    );
    // Short of its length.
    let short = owner.begin(10, &[]).await;
    assert_eq!(owner.patch(&short, 0, b"12345").await.status, 204);
    error(
        &owner.commit(json!({"uploads": [upload, short]})).await,
        409,
        "upload_incomplete",
    );
    // Past its time.
    server.backdate_upload(&other, 1).await;
    error(
        &owner.commit(json!({"uploads": [upload, other]})).await,
        410,
        "upload_expired",
    );

    for id in [&upload, &short] {
        assert_eq!(owner.head(id).await.status, 200, "{id}");
        assert!(server.upload_file(id).exists());
    }
    assert_eq!(count(&server, "items").await, 0);
}

#[tokio::test]
async fn a_commit_of_more_uploads_than_an_item_holds_pages_is_refused() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    // IDs of the right form that name no upload.
    let uploads: Vec<String> = (0..=ITEM_PAGES).map(|n| format!("{n:032x}")).collect();
    error(
        &owner.commit(json!({"uploads": uploads})).await,
        409,
        "too_many_pages",
    );
    // At the limit the uploads are looked for.
    error(
        &owner
            .commit(json!({"uploads": uploads[..ITEM_PAGES]}))
            .await,
        404,
        "not_found",
    );
    assert_eq!(count(&server, "items").await, 0);
}

/// The next event that is not about a job: the probe of a new item runs meanwhile.
async fn change(stream: &mut support::EventStream) -> Value {
    loop {
        let event = stream.data().await;
        if event["type"] != "job" {
            return event;
        }
    }
}

#[tokio::test]
async fn each_change_is_told_to_the_event_streams() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let device = owner.get("/api/me").await.json()["device"]["id"].clone();
    let mut stream = server.events(None).await;
    let changed = |id: &str, places: &[&str]| json!({"type": "items_changed", "items": [id], "places": places, "device": device});

    let item = added(&owner, &media(b"watched")).await;
    assert_eq!(change(&mut stream).await, changed(&item, &["all", "inbox"]));

    // Found again with nothing to apply: nothing changed, nothing told.
    let upload = owner.upload(&media(b"watched"), &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(outcome(&reply), "existing");
    stream.quiet_apart_from_jobs(&server).await;

    // With a tag: told, with the places before and after.
    let upload = owner.upload(&media(b"watched"), &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["Cats"]}))
        .await;
    assert_eq!(outcome(&reply), "existing");
    // The tag it made is told first, then the item.
    assert_eq!(
        change(&mut stream).await,
        json!({"type": "tags_changed", "device": device})
    );
    assert_eq!(change(&mut stream).await, changed(&item, &["all", "inbox"]));

    // Restored from the Trash.
    let trashed = owner
        .json(
            Method::PATCH,
            &format!("/api/items/{item}"),
            json!({"trashed": true}),
        )
        .await;
    assert_eq!(trashed.status, 204);
    assert_eq!(
        change(&mut stream).await,
        changed(&item, &["all", "inbox", "trash"])
    );
    let upload = owner.upload(&media(b"watched"), &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(outcome(&reply), "restored");
    assert_eq!(
        change(&mut stream).await,
        changed(&item, &["all", "inbox", "trash"])
    );
}

/// A PATCH whose body the test sends in pieces, over TCP as `paired`.
struct Writing {
    chunks: tokio::sync::mpsc::Sender<Bytes>,
    reply: tokio::task::JoinHandle<Reply>,
}

struct Pieces(tokio::sync::mpsc::Receiver<Bytes>);

impl hyper::body::Body for Pieces {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, Self::Error>>> {
        self.0
            .poll_recv(cx)
            .map(|chunk| chunk.map(|chunk| Ok(hyper::body::Frame::data(chunk))))
    }
}

async fn start_patch(server: &TestServer, paired: &Paired, id: &str, first: &[u8]) -> Writing {
    let (chunks, receiver) = tokio::sync::mpsc::channel(8);
    let request = Request::builder()
        .method(Method::PATCH)
        .uri(format!("/api/uploads/{id}"))
        .header("host", "localhost")
        .header("authorization", format!("Bearer {}", paired.token))
        .header("tus-resumable", "1.0.0")
        .header("upload-offset", "0")
        .header("content-type", OFFSET_TYPE)
        .body(Pieces(receiver))
        .unwrap();
    let stream = TcpStream::connect(("127.0.0.1", server.port()))
        .await
        .unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let reply = tokio::spawn(async move {
        let response = sender.send_request(request).await.unwrap();
        let (status, headers) = (response.status().as_u16(), response.headers().clone());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            headers,
            body,
        }
    });
    chunks.send(Bytes::copy_from_slice(first)).await.unwrap();
    // Until the server has written them: the PATCH is running.
    let file = server.upload_file(id);
    let deadline = std::time::Instant::now() + HANG;
    loop {
        if std::fs::metadata(&file).unwrap().len() == first.len() as u64 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the server did not write the first {} bytes of the upload",
            first.len()
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the server wrote the first bytes; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Writing { chunks, reply }
}

impl Writing {
    /// Sends the rest and answers the PATCH's reply.
    async fn finish(self, rest: &[u8]) -> Reply {
        self.chunks
            .send(Bytes::copy_from_slice(rest))
            .await
            .unwrap();
        drop(self.chunks);
        self.reply.await.unwrap()
    }
}

#[tokio::test]
async fn a_refused_commit_does_not_stop_an_upload_being_written() {
    let server = TestServer::sharing().await;
    let owner = Client::owner(&server);
    let ed = server.pair("Ed", Role::Editor).await;
    let editor = Client::device(&server, &ed);

    // Another user's upload, mid-PATCH.
    let theirs = editor.begin(10, &[]).await;
    let writing = start_patch(&server, &ed, &theirs, b"12345").await;
    error(
        &owner.commit(json!({"uploads": [theirs]})).await,
        404,
        "not_found",
    );
    let reply = writing.finish(b"67890").await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(reply.header("upload-offset"), Some("10"));

    // The caller's own, unfinished, mid-PATCH.
    let mine = editor.begin(10, &[]).await;
    let writing = start_patch(&server, &ed, &mine, b"12345").await;
    error(
        &editor.commit(json!({"uploads": [mine]})).await,
        409,
        "upload_incomplete",
    );
    let reply = writing.finish(b"67890").await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(reply.header("upload-offset"), Some("10"));
}

#[tokio::test]
async fn a_commit_whose_request_is_dropped_leaves_no_row_without_its_file() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let mut uploads = Vec::new();
    for round in 0..20u32 {
        let upload = owner
            .upload(&media(format!("dropped {round}").as_bytes()), &[])
            .await;
        let body = json!({"uploads": [upload]}).to_string();
        let mut stream = hoard_server::local_endpoint::connect(server.socket())
            .await
            .unwrap();
        let text = format!(
            "POST /api/items HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        );
        tokio::io::AsyncWriteExt::write_all(&mut stream, text.as_bytes())
            .await
            .unwrap();
        // The client goes away at a different moment each round.
        for _ in 0..round {
            tokio::task::yield_now().await;
        }
        drop(stream);
        uploads.push(upload);
    }
    // A commit runs in a task of its own that holds a claim on each of its uploads until
    // its work has ended, so taking every claim waits for the commits that have begun,
    // and holds back those that have not, until the check is done. (`in_flight` counts
    // only those that have begun, and a sentinel through the serial writer would not
    // show that the later requests had reached it.)
    let mut claims = Vec::new();
    for upload in &uploads {
        let id = hoard_server::uploads::UploadId::parse(upload).expect("an upload's id");
        claims.push(server.state().uploads.claim(&id).await);
    }
    // Each upload was committed whole or not touched: its row and its file agree.
    let mut committed = 0;
    for upload in &uploads {
        let row = owner.head(upload).await.status == 200;
        let file = server.upload_file(upload).exists();
        assert_eq!(row, file, "{upload}: row {row}, file {file}");
        committed += i64::from(!row);
    }
    assert_eq!(count(&server, "items").await, committed);
    drop(claims);
}

#[tokio::test]
async fn a_commit_whose_request_is_dropped_once_its_work_has_begun_still_makes_its_item() {
    let server = TestServer::start().await;
    let upload = Client::owner(&server)
        .upload(&media(b"committed for no one"), &[])
        .await;
    // A removal holds the store's gate, so the commit's work stops at its pin.
    let removal = server.state().blobs.removal().await;
    let mut owner = server.network(None);
    owner.peer = Some(hoard_server::auth::Peer::Local);
    let body = json!({"uploads": [upload]});
    let request =
        tokio::spawn(async move { owner.send(Method::POST, "/api/items", Some(body)).await });
    tokio::time::timeout(
        HANG,
        server
            .state()
            .blobs
            .waiting()
            .wait_for(|waiting| waiting.pins == 1),
    )
    .await
    .expect("the commit is counted waiting at the gate")
    .unwrap();
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    // The request is gone; its work waits on, and a stopping server waits for it.
    assert_eq!(server.state().in_flight.count(), 1);
    assert_eq!(count(&server, "items").await, 0);
    drop(removal);
    tokio::time::timeout(HANG, server.state().in_flight.wait_empty())
        .await
        .expect("the commit finished");

    assert_eq!(count(&server, "items").await, 1);
    assert_eq!(count(&server, "uploads").await, 0);
}

#[tokio::test]
async fn no_notice_but_the_purges_names_a_processing_item() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let shelf = owner
        .json(Method::POST, "/api/collections", json!({"name": "Shelf"}))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    let item = server
        .add_item(
            ItemSpec::default()
                .bytes(&media(b"processing"), None)
                .processing(),
        )
        .await;
    let sentinel = server.add_item(ItemSpec::default()).await;
    let mut stream = server.events(None).await;
    let ok = |reply: Reply, status: u16| assert_eq!(reply.status, status, "{reply:?}");
    let path = format!("/api/items/{item}");

    // Found by a commit, with a tag to apply.
    let upload = owner.upload(&media(b"processing"), &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["Cats"]}))
        .await;
    assert_eq!(outcome(&reply), "existing");
    ok(
        owner
            .json(Method::PATCH, &path, json!({"inbox": false}))
            .await,
        204,
    );
    ok(
        owner
            .json(
                Method::PATCH,
                &format!("{path}/tags"),
                json!({"add": ["Dogs"]}),
            )
            .await,
        200,
    );
    ok(
        owner
            .json(
                Method::PATCH,
                &format!("{path}/fields"),
                json!({"set": [{"key": "title", "value": "Unseen"}]}),
            )
            .await,
        204,
    );
    ok(
        owner
            .json(
                Method::PATCH,
                &format!("/api/collections/{shelf}/items"),
                json!({"add": [item]}),
            )
            .await,
        200,
    );
    // Restored from the Trash by a commit.
    ok(
        owner
            .json(Method::PATCH, &path, json!({"trashed": true}))
            .await,
        204,
    );
    let upload = owner.upload(&media(b"processing"), &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(outcome(&reply), "restored");
    // Purged from the Trash.
    ok(
        owner
            .json(Method::PATCH, &path, json!({"trashed": true}))
            .await,
        204,
    );
    let reply = owner
        .json(Method::POST, "/api/trash/empty", json!({}))
        .await;
    assert_eq!(reply.status, 202, "{reply:?}");
    let purge = reply.json()["job"].clone();
    // The purge's notices come before its end, after the two tags made on the way. Its
    // notice is the only one that names a processing item (issue #198).
    let mut made = 0;
    let mut purged = Vec::new();
    loop {
        let event = stream.data().await;
        if event["type"] == "tags_changed" {
            made += 1;
            continue;
        }
        if event["type"] == "items_changed" {
            purged.push(event);
            continue;
        }
        assert_eq!(event["type"], "job", "{event}");
        if event["job"] == purge && event["happened"]["state"] == "succeeded" {
            break;
        }
    }
    assert_eq!(made, 2, "a tag made through a processing item is told");
    assert_eq!(purged.len(), 1, "{purged:?}");
    assert_eq!(purged[0]["items"], json!([item]));
    assert_eq!(purged[0]["places"], json!(["trash"]));
    assert_eq!(
        server
            .sql_integer("SELECT count(*) FROM items WHERE processing = 1")
            .await,
        0,
        "the item is purged"
    );

    // The sentinel: a change to a ready item, the first notice the stream carries.
    ok(
        owner
            .json(
                Method::PATCH,
                &format!("/api/items/{sentinel}"),
                json!({"inbox": false}),
            )
            .await,
        204,
    );
    assert_eq!(change(&mut stream).await["items"], json!([sentinel]));
}

#[tokio::test]
async fn a_failed_post_adopt_commit_keeps_the_upload_and_reuses_the_blob_on_retry() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let shelf = owner
        .json(Method::POST, "/api/collections", json!({"name": "Temp"}))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    let bytes = &media(b"recoverable bytes");
    let upload = owner
        .upload(
            bytes,
            &[("filename", "keep.png"), ("filetype", "image/png")],
        )
        .await;

    // Hold the blob store's removal gate so the commit passes step 2 (`check_choices`)
    // and parks right before adopting. Seeing it wait for `pins == 1` under the removal
    // is also what shows that a commit takes its pin before it adopts (#123.1).
    let removal = server.state().blobs.removal().await;
    let mut waiting = server.state().blobs.waiting();
    let failed_commit = tokio::spawn({
        let owner = owner.clone();
        let upload = upload.clone();
        async move {
            owner
                .commit(json!({"uploads": [upload], "collections": [shelf]}))
                .await
        }
    });
    waiting.wait_for(|waiting| waiting.pins == 1).await.unwrap();

    // Delete the collection after `check_choices` passed, so `ingest::commit` fails after
    // adopting the file and recording `blob_id`.
    let deleted = owner
        .http(
            Method::DELETE,
            &format!("/api/collections/{shelf}"),
            &[],
            Vec::new(),
        )
        .await;
    assert_eq!(deleted.status, 204, "{deleted:?}");
    drop(removal);

    let reply = failed_commit.await.unwrap();
    error(&reply, 400, "invalid_request");

    // The file moved into the blob store, `blob_id` is recorded on the upload row, and
    // HEAD/PATCH treat the adopted upload as complete at its length.
    assert!(!server.upload_file(&upload).exists());
    let expected_blob = BlobId::of(bytes);
    assert!(server.state().blobs.local_path(&expected_blob).is_some());
    let head = owner.head(&upload).await;
    assert_eq!(head.status, 200, "{head:?}");
    assert_eq!(
        head.header("upload-offset"),
        Some(bytes.len().to_string().as_str())
    );
    assert_eq!(owner.patch(&upload, 0, b"").await.status, 409);
    assert_eq!(
        owner.patch(&upload, bytes.len() as u64, b"").await.status,
        204
    );
    assert_eq!(
        owner.patch(&upload, bytes.len() as u64, b"x").await.status,
        400
    );

    // Retrying the commit without the deleted collection reuses the stored blob without
    // re-uploading.
    let retry = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(retry.status, 201, "{retry:?}");
    assert_eq!(outcome(&retry), "added");
    let item = owner.item(&id_of(&retry)).await;
    assert_eq!(
        item["pages"][0]["versions"][0]["blob"],
        expected_blob.to_string()
    );
    assert_eq!(owner.head(&upload).await.status, 404);
}

#[tokio::test]
async fn a_commit_hashes_its_uploads_before_it_pins_the_store() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let upload = owner
        .upload(&media(b"two names"), &[("filename", "two.png")])
        .await;
    // A file with a second name is refused by the hashing.
    let file = server.upload_file(&upload);
    let second_name = file.with_file_name("second-name");
    std::fs::hard_link(&file, &second_name).unwrap();

    // While a removal is held no pin is given, so an answer is given without one.
    let removal = server.state().blobs.removal().await;
    let body = json!({"uploads": [upload]});
    let reply = tokio::time::timeout(HANG, owner.commit(body.clone()))
        .await
        .expect("the commit was answered while a removal held the gate");
    error(&reply, 500, "internal");
    drop(removal);

    // The upload is still there, and commits once its file has one name.
    std::fs::remove_file(&second_name).unwrap();
    let retry = owner.commit(body).await;
    assert_eq!(retry.status, 201, "{retry:?}");
}

#[tokio::test]
async fn an_upload_whose_file_vanishes_once_hashed_is_forgotten() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let upload = owner
        .upload(&media(b"vanishing"), &[("filename", "gone.png")])
        .await;
    // The commit has hashed the file once it waits for its pin.
    let removal = server.state().blobs.removal().await;
    let mut waiting = server.state().blobs.waiting();
    let commit = tokio::spawn({
        let (owner, upload) = (owner.clone(), upload.clone());
        async move { owner.commit(json!({"uploads": [upload]})).await }
    });
    tokio::time::timeout(HANG, waiting.wait_for(|waiting| waiting.pins == 1))
        .await
        .expect("the commit asked for its pin")
        .unwrap();
    std::fs::remove_file(server.upload_file(&upload)).unwrap();
    drop(removal);
    error(&commit.await.unwrap(), 500, "internal");
    assert_eq!(count(&server, "uploads").await, 0);
}

#[tokio::test]
async fn a_post_rename_adopt_failure_forgets_only_that_upload_and_keeps_earlier_ones() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let first_bytes = media(b"first page");
    let first = owner.upload(&first_bytes, &[("filename", "1.png")]).await;
    let second = owner
        .upload(&media(b"second page"), &[("filename", "2.png")])
        .await;

    // First upload adopts and saves `blob_id`; second upload fails right after rename.
    server.state().blobs.fail_sync_after_rename_after(1);
    let reply = owner.commit(json!({"uploads": [first, second]})).await;
    error(&reply, 500, "internal");

    // Second upload moved before `blob_id` could be saved, so it was forgotten.
    assert_eq!(owner.head(&second).await.status, 404);
    assert!(!server.upload_file(&second).exists());

    // First upload already recorded `blob_id`, stays recoverable, and commits cleanly.
    let head = owner.head(&first).await;
    assert_eq!(head.status, 200, "{head:?}");
    let length = first_bytes.len().to_string();
    assert_eq!(head.header("upload-offset"), Some(length.as_str()));
    let retry = owner.commit(json!({"uploads": [first]})).await;
    assert_eq!(retry.status, 201, "{retry:?}");
    let item = owner.item(&id_of(&retry)).await;
    assert_eq!(
        item["pages"][0]["versions"][0]["blob"],
        BlobId::of(&first_bytes).to_string()
    );
}

#[tokio::test]
async fn shutdown_waits_for_an_in_flight_commit_before_closing_the_database() {
    let scratch = support::Scratch::new();
    let library = scratch.path().join("library");
    let server = hoard_server::Server::open(&hoard_server::ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    let socket = server.socket().to_owned();
    let state = server.state();
    let mut hub = state.events.subscribe(None);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server_task = tokio::spawn(server.run_draining_for(
        async {
            let _ = stopped.await;
        },
        // Long past any hang bound: the stop must end with the commit, not at the deadline.
        Duration::from_secs(3600),
    ));
    // Let the initial reconcile finish so it is not waiting on the blob gate.
    tokio::time::timeout(HANG, async {
        loop {
            if let Some(Next::Event(published)) = hub.next().await
                && let ServerEvent::Job { kind, happened, .. } = published.event
                && kind == "reconcile"
                && matches!(
                    happened,
                    hoard_api::JobHappened::Succeeded | hoard_api::JobHappened::Failed { .. }
                )
            {
                return;
            }
        }
    })
    .await
    .expect("initial reconcile finished");

    let owner = Client::Owner(socket.clone());
    let upload = owner
        .upload(&media(b"in flight"), &[("filename", "f.png")])
        .await;

    // Hold the blob gate so the detached commit task stays in flight after its request
    // future is dropped, with zero connections open on `axum::serve`.
    let removal = state.blobs.removal().await;
    let mut waiting = state.blobs.waiting();
    let mut draining = state.in_flight.draining();
    let mut commit_request = Request::builder()
        .method(Method::POST)
        .uri("/api/items")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(
            json!({"uploads": [upload]}).to_string(),
        ))
        .unwrap();
    commit_request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(hoard_server::auth::Peer::Local));
    let mut in_process = Box::pin(tower::ServiceExt::oneshot(
        hoard_server::api::router(state.clone()),
        commit_request,
    ));
    tokio::select! {
        _ = &mut in_process => panic!("the commit finished while the blob gate was held"),
        waited = waiting.wait_for(|waiting| waiting.pins == 1) => {
            waited.unwrap();
        }
    }
    // Cancel the request future itself: only the detached commit task remains in flight.
    drop(in_process);

    stop.send(()).unwrap();
    tokio::time::timeout(HANG, draining.wait_for(|draining| *draining))
        .await
        .expect("shutdown exited serve and entered in-flight drain")
        .unwrap();
    assert!(
        !server_task.is_finished(),
        "shutdown did not wait for the in-flight commit"
    );

    // Release the gate so the commit finishes before the database closes.
    drop(removal);
    drop(state);
    tokio::time::timeout(HANG, server_task)
        .await
        .expect("server stopped once the commit finished")
        .unwrap()
        .unwrap();

    assert!(
        !library.join("hoard.db-wal").exists(),
        "database was not closed cleanly"
    );
    let database = hoard_server::db::Database::open(&library.join(hoard_server::db::FILE)).unwrap();
    let (items, uploads): (i64, i64) = database
        .read(|connection| {
            let items = connection.query_row("SELECT count(*) FROM items", [], |row| row.get(0))?;
            let uploads =
                connection.query_row("SELECT count(*) FROM uploads", [], |row| row.get(0))?;
            Ok::<_, rusqlite::Error>((items, uploads))
        })
        .await
        .unwrap();
    assert_eq!(items, 1, "the in-flight commit finished before DB close");
    assert_eq!(uploads, 0, "no orphaned upload row remains");
    database.close().await;
}

#[tokio::test]
async fn retrying_an_adopted_upload_whose_blob_file_is_missing_returns_500() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let bytes = &media(b"missing adopted file");
    let upload = owner.upload(bytes, &[("filename", "gone.png")]).await;
    let id = hoard_server::uploads::UploadId::parse(&upload).unwrap();
    let blob = BlobId::of(bytes);

    // Record `blob_id` on the upload row without storing the blob file in `BlobStore`.
    server
        .state()
        .database
        .write(move |tx| hoard_server::uploads::rows::set_blob(tx, &id, &blob))
        .await
        .unwrap();
    assert!(server.state().blobs.local_path(&blob).is_none());

    let reply = owner.commit(json!({"uploads": [upload]})).await;
    error(&reply, 500, "internal");
}

#[tokio::test]
async fn a_commit_that_makes_a_tag_tells_the_tag_tree_changed_and_one_that_does_not_does_not() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let device = owner.get("/api/me").await.json()["device"]["id"].clone();
    let mut stream = server.events(None).await;
    let told = json!({"type": "tags_changed", "device": device});

    let upload = owner.upload(&media(b"new tag"), &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["Fresh"]}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    assert_eq!(change(&mut stream).await, told);

    // The tag exists now: nothing is made.
    let upload = owner.upload(&media(b"no new tag"), &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["fresh"]}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    assert_eq!(change(&mut stream).await["type"], "items_changed");
    assert_eq!(change(&mut stream).await["type"], "items_changed");
    stream.quiet_apart_from_jobs(&server).await;
}

/// Adds the uploads of `body` to `item` as pages.
async fn add_pages(client: &Client, item: &str, body: Value) -> Reply {
    let path = format!("/api/items/{item}/pages");
    client.json(Method::POST, &path, body).await
}

/// Gives the item of one page, the only one neither in the Trash nor sensitive, pages until
/// one more fits, the last of them pending.
async fn fill_but_one(server: &TestServer) {
    server
        .sql(
            "INSERT INTO pages (item_id, position, pending) \
             WITH RECURSIVE n(at) AS (SELECT 1 UNION ALL SELECT at + 1 FROM n WHERE at < ?1) \
             SELECT (SELECT id FROM items WHERE trashed_at IS NULL AND NOT sensitive), \
                    at, at = ?1 FROM n",
            vec![(ITEM_PAGES as i64 - 2).into()],
        )
        .await;
}

#[tokio::test]
async fn adding_pages_is_refused_without_consuming_anything() {
    let server = TestServer::sharing().await;
    let owner = Client::owner(&server);
    let viewer = server.pair("Vi", Role::Viewer).await;
    let viewer = Client::device(&server, &viewer);
    let nobody = Client::Tcp(server.port(), None);
    let add = async |spec: support::ItemSpec| server.add_item(spec).await.to_string();
    let item = add(support::ItemSpec::default()).await;
    let trashed = add(support::ItemSpec::default().trashed_at(5)).await;
    // The owner has not opted in to sensitive items.
    let hidden = add(support::ItemSpec::default().sensitive()).await;
    let never = hoard_api::ItemId::new_v7(1, [3; 10]).to_string();
    let upload = owner.upload(&media(b"mine"), &[]).await;
    let other = owner.upload(&media(b"also mine"), &[]).await;
    let one = json!({"uploads": [upload]});

    let reply = add_pages(&nobody, &item, one.clone()).await;
    error(&reply, 401, "unauthenticated");
    let reply = add_pages(&viewer, &item, one.clone()).await;
    error(&reply, 403, "forbidden");
    for (item, status, code) in [
        (&never, 404, "not_found"),
        (&hidden, 404, "not_found"),
        (&trashed, 400, "invalid_request"),
    ] {
        error(&add_pages(&owner, item, one.clone()).await, status, code);
    }
    let short = owner.begin(10, &[]).await;
    for (body, status, code) in [
        (json!({"uploads": []}), 400, "invalid_request"),
        (json!({"uploads": [upload, upload]}), 400, "invalid_request"),
        (
            json!({"uploads": [upload], "tags": ["x"]}),
            400,
            "invalid_request",
        ),
        (
            json!({"uploads": [upload], "time_zone": "Mars/Olympus"}),
            400,
            "invalid_request",
        ),
        (
            json!({"uploads": [upload, "0".repeat(32)]}),
            404,
            "not_found",
        ),
        (
            json!({"uploads": [upload, short]}),
            409,
            "upload_incomplete",
        ),
    ] {
        error(&add_pages(&owner, &item, body).await, status, code);
    }

    fill_but_one(&server).await;
    let both = json!({"uploads": [upload, other]});
    let reply = add_pages(&owner, &item, both.clone()).await;
    error(&reply, 409, "too_many_pages");
    for id in [&upload, &other, &short] {
        assert_eq!(owner.head(id).await.status, 200, "{id}");
        assert!(server.upload_file(id).exists());
    }
    let reply = add_pages(&owner, &item, one).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let reply = add_pages(&owner, &item, json!({"uploads": [other]})).await;
    error(&reply, 409, "too_many_pages");
    assert_eq!(owner.head(&other).await.status, 200);
    assert_eq!(owner.head(&upload).await.status, 404);
}

#[tokio::test]
async fn of_two_requests_at_once_that_together_add_too_many_pages_one_is_refused() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let item = server.add_item(support::ItemSpec::default()).await;
    let item = item.to_string();
    fill_but_one(&server).await;
    let uploads = [
        owner.upload(&media(b"one"), &[]).await,
        owner.upload(&media(b"other"), &[]).await,
    ];
    // Both are held at their claims, past the first look at the item, where one more fits.
    let mut holds = Vec::new();
    for upload in &uploads {
        let id = hoard_server::uploads::UploadId::parse(upload).expect("an upload's id");
        holds.push(server.state().uploads.claim(&id).await);
    }
    let mut waiting = server.state().uploads.claim_waiters();
    let add = |upload: &String| {
        let (owner, item, body) = (owner.clone(), item.clone(), json!({"uploads": [upload]}));
        tokio::spawn(async move { add_pages(&owner, &item, body).await })
    };
    let requests = [add(&uploads[0]), add(&uploads[1])];
    tokio::time::timeout(support::HANG, waiting.wait_for(|waiting| *waiting == 2))
        .await
        .expect("both requests wait for their claims")
        .unwrap();
    drop(holds);

    let [one, other] = requests;
    let replies = [one.await.unwrap(), other.await.unwrap()];
    let refused = usize::from(replies[1].status != 201);
    assert_eq!(replies[1 - refused].status, 201, "{replies:?}");
    error(&replies[refused], 409, "too_many_pages");
    assert_eq!(owner.head(&uploads[refused]).await.status, 200);
    assert_eq!(owner.head(&uploads[1 - refused]).await.status, 404);
    let page = &replies[1 - refused].json()["pages"][0];
    let state = owner.get(&format!("/api/items/{item}/pages/{page}")).await;
    assert_eq!(state.status, 200, "{state:?}");
}
