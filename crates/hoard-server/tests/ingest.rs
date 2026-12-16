//! Committing uploads into items: `POST /api/items` over the real socket and TCP
//! (docs/design/server.md#ingest).

mod support;

use std::path::PathBuf;
use std::time::Duration;

use hoard_api::{Role, ServerEvent};
use hoard_server::blobs::BlobId;
use hoard_server::events::Next;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use support::{ItemSpec, Paired, Reply, TestServer};
use tokio::net::{TcpStream, UnixStream};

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
                let stream = UnixStream::connect(socket).await.unwrap();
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
    let bytes = b"cat picture";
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
    let first = owner.upload(b"page one", &[("filename", "1.png")]).await;
    let second = owner.upload(b"page two", &[("filename", "2.png")]).await;
    let third = owner.upload(b"page three", &[("filename", "3.png")]).await;
    // One page's bytes already back another item.
    let old = owner.upload(b"page two", &[]).await;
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
async fn the_kind_comes_from_the_type_then_the_extension_then_other() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    for (metadata, kind) in [
        (
            vec![("filetype", "video/mp4"), ("filename", "x.png")],
            "video",
        ),
        (vec![("filetype", "audio/flac")], "audio"),
        (vec![("filename", "clip.MKV")], "video"),
        (vec![("filename", "notes.txt")], "other"),
        (vec![], "other"),
    ] {
        let upload = owner
            .upload(format!("{metadata:?}").as_bytes(), &metadata)
            .await;
        let reply = owner.commit(json!({"uploads": [upload]})).await;
        assert_eq!(reply.status, 201, "{reply:?}");
        assert_eq!(
            owner.item(&id_of(&reply)).await["kind"],
            kind,
            "{metadata:?}"
        );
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
    let upload = owner.upload(b"tagged", &[]).await;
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
    let upload = owner.upload(b"untagged", &[]).await;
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
        let upload = owner.upload(bytes, &[]).await;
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
        let upload = owner.upload(b"refused", &[]).await;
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
    let item = added(&owner, b"same").await;

    let upload = owner.upload(b"same", &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["Cats"], "collections": [shelf]}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(outcome(&reply), "existing");
    assert_eq!(id_of(&reply), item);
    assert_eq!(count(&server, "items").await, 1);
    let found = owner.item(&item).await;
    assert_eq!(found["tags"][0]["name"], "Cats");
    assert_eq!(found["collections"][0]["id"], shelf);
    assert_eq!(owner.head(&upload).await.status, 404);
    assert!(!server.upload_file(&upload).exists());
}

#[tokio::test]
async fn a_match_in_the_trash_is_restored() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let item = added(&owner, b"trashed").await;
    let reply = owner
        .json(
            Method::PATCH,
            &format!("/api/items/{item}"),
            json!({"trashed": true}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");

    let upload = owner.upload(b"trashed", &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["Back"]}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(outcome(&reply), "restored");
    assert_eq!(id_of(&reply), item);
    let found = owner.item(&item).await;
    assert_eq!(found["trashed_at"], Value::Null);
    assert_eq!(found["tags"][0]["name"], "Back");
    assert_eq!(count(&server, "items").await, 1);
}

#[tokio::test]
async fn bytes_that_back_only_an_attachment_are_no_match() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let holder = server.add_item(support::ItemSpec::default()).await;
    let blob = BlobId::of(b"attached").to_string();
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
    let upload = owner.upload(b"attached", &[]).await;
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
    let item = added(&owner, b"secret").await;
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
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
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

    let upload = editor.upload(b"secret", &[]).await;
    let mut published = server.hub().subscribe(None);
    let reply = editor
        .commit(json!({"uploads": [upload], "tags": ["Cats"]}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json(), json!({"outcome": "hidden", "item": null}));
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
    tokio::time::timeout(Duration::from_secs(5), async {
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
    .expect("the sentinel came within five seconds");
}

#[tokio::test]
async fn of_several_holders_an_untrashed_one_comes_first_then_the_oldest() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let older = added(&owner, b"shared").await;
    // Another item holding the same bytes as one of its pages.
    let first = owner.upload(b"shared", &[]).await;
    let other = owner.upload(b"other", &[]).await;
    let reply = owner.commit(json!({"uploads": [first, other]})).await;
    assert_eq!(outcome(&reply), "added");
    let newer = id_of(&reply);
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
    let upload = owner.upload(b"shared", &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(outcome(&reply), "existing");
    assert_eq!(id_of(&reply), newer);

    trash(&older, false).await;
    let upload = owner.upload(b"shared", &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(outcome(&reply), "existing");
    assert_eq!(id_of(&reply), older);
}

#[tokio::test]
async fn two_commits_of_the_same_bytes_at_once_make_one_item() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let (a, b) = (
        owner.upload(b"twin", &[]).await,
        owner.upload(b"twin", &[]).await,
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
    let upload = owner.upload(b"mine", &[]).await;
    let other = owner.upload(b"also mine", &[]).await;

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

    let item = added(&owner, b"watched").await;
    assert_eq!(change(&mut stream).await, changed(&item, &["all", "inbox"]));

    // Found again with nothing to apply: nothing changed, nothing told.
    let upload = owner.upload(b"watched", &[]).await;
    let reply = owner.commit(json!({"uploads": [upload]})).await;
    assert_eq!(outcome(&reply), "existing");
    stream.quiet_apart_from_jobs(&server).await;

    // With a tag: told, with the places before and after.
    let upload = owner.upload(b"watched", &[]).await;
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
    let upload = owner.upload(b"watched", &[]).await;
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
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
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
            reason = "a poll: nothing announces that the server wrote the first bytes; the 5 s deadline above bounds it"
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
            .upload(format!("dropped {round}").as_bytes(), &[])
            .await;
        let body = json!({"uploads": [upload]}).to_string();
        let mut stream = UnixStream::connect(server.socket()).await.unwrap();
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
    // and holds back those that have not, until the check is done. (The server's drain
    // does not wait for these tasks, and a sentinel through the serial writer would not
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
async fn no_notice_names_a_processing_item() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let shelf = owner
        .json(Method::POST, "/api/collections", json!({"name": "Shelf"}))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    let item = server
        .add_item(ItemSpec::default().bytes(b"processing", None).processing())
        .await;
    let sentinel = server.add_item(ItemSpec::default()).await;
    let mut stream = server.events(None).await;
    let ok = |reply: Reply, status: u16| assert_eq!(reply.status, status, "{reply:?}");
    let path = format!("/api/items/{item}");

    // Found by a commit, with a tag to apply.
    let upload = owner.upload(b"processing", &[]).await;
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
        204,
    );
    // Restored from the Trash by a commit.
    ok(
        owner
            .json(Method::PATCH, &path, json!({"trashed": true}))
            .await,
        204,
    );
    let upload = owner.upload(b"processing", &[]).await;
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
    // The purge's notices come before its end, after the two tags made on the way.
    let mut made = 0;
    loop {
        let event = stream.data().await;
        if event["type"] == "tags_changed" {
            made += 1;
            continue;
        }
        assert_eq!(event["type"], "job", "{event}");
        if event["job"] == purge && event["happened"]["state"] == "succeeded" {
            break;
        }
    }
    assert_eq!(made, 2, "a tag made through a processing item is told");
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
async fn a_commit_that_makes_a_tag_tells_the_tag_tree_changed_and_one_that_does_not_does_not() {
    let server = TestServer::start().await;
    let owner = Client::owner(&server);
    let device = owner.get("/api/me").await.json()["device"]["id"].clone();
    let mut stream = server.events(None).await;
    let told = json!({"type": "tags_changed", "device": device});

    let upload = owner.upload(b"new tag", &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["Fresh"]}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    assert_eq!(change(&mut stream).await, told);

    // The tag exists now: nothing is made.
    let upload = owner.upload(b"no new tag", &[]).await;
    let reply = owner
        .commit(json!({"uploads": [upload], "tags": ["fresh"]}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    assert_eq!(change(&mut stream).await["type"], "items_changed");
    assert_eq!(change(&mut stream).await["type"], "items_changed");
    stream.quiet_apart_from_jobs(&server).await;
}
