//! The tus upload endpoints over the real socket and over TCP (docs/design/server.md).

mod support;

use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use hoard_api::Role;
use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Bytes, Frame};
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use support::{HANG, Reply, TestServer};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const OFFSET_TYPE: &str = "application/offset+octet-stream";

/// Where a request goes and as whom.
#[derive(Clone)]
enum Target {
    Socket(PathBuf),
    Tcp(u16, Option<String>),
}

impl Target {
    fn authorization(&self) -> Option<String> {
        match self {
            Target::Tcp(_, Some(token)) => Some(format!("Bearer {token}")),
            _ => None,
        }
    }

    async fn send<B>(&self, request: Request<B>) -> (Pending, JoinHandle<()>)
    where
        B: Body<Data = Bytes> + Send + Unpin + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        match self {
            Target::Socket(path) => {
                connect(
                    hoard_server::local_endpoint::connect(path).await.unwrap(),
                    request,
                )
                .await
            }
            Target::Tcp(port, _) => {
                connect(
                    TcpStream::connect(("127.0.0.1", *port)).await.unwrap(),
                    request,
                )
                .await
            }
        }
    }
}

type Pending = JoinHandle<Reply>;

async fn connect<S, B>(stream: S, request: Request<B>) -> (Pending, JoinHandle<()>)
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    B: Body<Data = Bytes> + Send + Unpin + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    let connection = tokio::spawn(async move {
        let _ = connection.await;
    });
    let response = tokio::spawn(async move {
        let response = sender.send_request(request).await.unwrap();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            headers,
            body,
        }
    });
    (response, connection)
}

/// A body whose chunks the test sends one at a time; it ends when the sender drops.
struct Chunks(mpsc::Receiver<Bytes>);

impl Body for Chunks {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        self.0
            .poll_recv(cx)
            .map(|chunk| chunk.map(|chunk| Ok(Frame::data(chunk))))
    }
}

/// A client of the upload endpoints.
struct Client {
    target: Target,
    /// Sent as `Tus-Resumable` unless left out.
    tus: bool,
}

impl Client {
    fn new(target: Target) -> Client {
        Client { target, tus: true }
    }

    fn builder(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
    ) -> hyper::http::request::Builder {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "localhost");
        if self.tus {
            request = request.header("tus-resumable", "1.0.0");
        }
        if let Some(authorization) = self.target.authorization() {
            request = request.header("authorization", authorization);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Reply {
        let request = self
            .builder(method, path, headers)
            .body(Full::new(Bytes::copy_from_slice(body)))
            .unwrap();
        let (response, _connection) = self.target.send(request).await;
        response.await.unwrap()
    }

    /// Starts a request whose body the test sends in pieces.
    async fn stream(&self, method: Method, path: &str, headers: &[(&str, &str)]) -> Streaming {
        let (chunks, receiver) = mpsc::channel(8);
        let request = self
            .builder(method, path, headers)
            .body(Chunks(receiver))
            .unwrap();
        let (response, connection) = self.target.send(request).await;
        Streaming {
            chunks: Some(chunks),
            response,
            connection,
        }
    }

    async fn create(&self, length: u64, metadata: Option<&str>) -> Reply {
        let length = length.to_string();
        let mut headers = vec![("upload-length", length.as_str())];
        if let Some(metadata) = metadata {
            headers.push(("upload-metadata", metadata));
        }
        self.request(Method::POST, "/api/uploads", &headers, b"")
            .await
    }

    /// Makes an upload and returns its path.
    async fn make(&self, length: u64) -> String {
        let reply = self.create(length, None).await;
        assert_eq!(reply.status, 201, "{reply:?}");
        reply.header("location").unwrap().to_owned()
    }

    async fn head(&self, path: &str) -> Reply {
        self.request(Method::HEAD, path, &[], b"").await
    }

    async fn offset(&self, path: &str) -> u64 {
        let reply = self.head(path).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        reply.header("upload-offset").unwrap().parse().unwrap()
    }

    async fn patch(&self, path: &str, offset: u64, body: &[u8]) -> Reply {
        let offset = offset.to_string();
        self.request(
            Method::PATCH,
            path,
            &[("upload-offset", &offset), ("content-type", OFFSET_TYPE)],
            body,
        )
        .await
    }

    async fn patch_streaming(&self, path: &str, offset: u64) -> Streaming {
        let offset = offset.to_string();
        self.stream(
            Method::PATCH,
            path,
            &[("upload-offset", &offset), ("content-type", OFFSET_TYPE)],
        )
        .await
    }

    /// Waits, up to [`HANG`], until the upload's offset is `offset`.
    async fn reaches(&self, path: &str, offset: u64) {
        let deadline = std::time::Instant::now() + HANG;
        while std::time::Instant::now() < deadline {
            if self.offset(path).await == offset {
                return;
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces the upload's offset; HANG bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the upload is at {}, not {offset}", self.offset(path).await);
    }
}

struct Streaming {
    chunks: Option<mpsc::Sender<Bytes>>,
    response: Pending,
    connection: JoinHandle<()>,
}

impl Streaming {
    async fn send(&self, bytes: &[u8]) {
        self.chunks
            .as_ref()
            .unwrap()
            .send(Bytes::copy_from_slice(bytes))
            .await
            .unwrap();
    }

    /// Ends the body and reads the answer.
    async fn finish(mut self) -> Reply {
        self.chunks.take();
        self.response.await.unwrap()
    }

    /// Cuts the connection, as a dropped network does.
    fn cut(self) {
        self.connection.abort();
    }
}

fn id_of(location: &str) -> &str {
    location.strip_prefix("/api/uploads/").unwrap()
}

fn bytes(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 31 % 251) as u8).collect()
}

fn owner(server: &TestServer) -> Client {
    Client::new(Target::Socket(server.socket().to_owned()))
}

#[tokio::test]
async fn options_needs_no_credential_and_names_the_protocol() {
    let server = TestServer::sharing().await;
    let client = Client::new(Target::Tcp(server.port(), None));
    let reply = client
        .request(Method::OPTIONS, "/api/uploads", &[], b"")
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(reply.header("tus-resumable"), Some("1.0.0"));
    assert_eq!(reply.header("tus-version"), Some("1.0.0"));
    assert_eq!(
        reply.header("tus-extension"),
        Some("creation,termination,expiration")
    );
}

#[tokio::test]
async fn creation_answers_the_location_and_the_expiry() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let reply = client.create(10, Some("filename aGVsbG8=,flag")).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let location = reply.header("location").unwrap();
    let id = id_of(location);
    assert_eq!(id.len(), 32);
    assert!(
        id.bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    );
    let expires = reply.header("upload-expires").unwrap();
    assert!(expires.ends_with(" GMT"), "{expires}");
    assert_eq!(std::fs::metadata(server.upload_file(id)).unwrap().len(), 0);
}

#[tokio::test]
async fn creation_refuses_what_it_cannot_make() {
    let server = TestServer::start().await;
    let client = owner(&server);
    type Case<'a> = (&'a [(&'a str, &'a str)], u16, &'a str);
    let cases: [Case; 6] = [
        (&[], 400, "invalid_request"),
        (
            &[("upload-length", "10"), ("upload-defer-length", "1")],
            400,
            "invalid_request",
        ),
        (&[("upload-defer-length", "1")], 400, "invalid_request"),
        (&[("upload-length", "-1")], 400, "invalid_request"),
        (
            &[("upload-length", "10"), ("upload-metadata", "a !!!")],
            400,
            "invalid_request",
        ),
        // More than any disk has.
        (
            &[("upload-length", "4611686018427387904")],
            413,
            "upload_too_large",
        ),
    ];
    for (headers, status, code) in cases {
        let reply = client
            .request(Method::POST, "/api/uploads", headers, b"")
            .await;
        assert_eq!(reply.status, status, "{headers:?}: {reply:?}");
        assert_eq!(reply.json()["code"], code, "{headers:?}");
    }
    let duplicate = client.create(10, Some("a aA==,a aA==")).await;
    assert_eq!(duplicate.status, 400);
}

#[tokio::test]
async fn head_reports_the_state() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let reply = client.create(10, Some("filename aGVsbG8=")).await;
    let path = reply.header("location").unwrap().to_owned();
    client.patch(&path, 0, b"abc").await;
    let head = client.head(&path).await;
    assert_eq!(head.status, 200);
    assert_eq!(head.header("upload-offset"), Some("3"));
    assert_eq!(head.header("upload-length"), Some("10"));
    assert_eq!(head.header("upload-metadata"), Some("filename aGVsbG8="));
    assert!(head.header("upload-expires").is_some());
    assert_eq!(head.header("cache-control"), Some("no-store"));
    // No metadata given, none reported.
    let bare = client.make(1).await;
    assert_eq!(client.head(&bare).await.header("upload-metadata"), None);
}

#[tokio::test]
async fn patch_appends_and_answers_the_new_offset() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(10).await;
    let first = client.patch(&path, 0, b"hello").await;
    assert_eq!(first.status, 204, "{first:?}");
    assert_eq!(first.header("upload-offset"), Some("5"));
    assert!(first.header("upload-expires").is_some());
    let second = client.patch(&path, 5, b"world").await;
    assert_eq!(second.header("upload-offset"), Some("10"));
    assert_eq!(
        std::fs::read(server.upload_file(id_of(&path))).unwrap(),
        b"helloworld"
    );
    // A finished upload takes an empty PATCH, and nothing more.
    assert_eq!(client.patch(&path, 10, b"").await.status, 204);
}

#[tokio::test]
async fn patch_refuses_a_wrong_offset_another_type_and_a_body_too_long() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(10).await;
    client.patch(&path, 0, b"abc").await;

    let wrong = client.patch(&path, 1, b"x").await;
    assert_eq!(wrong.status, 409);
    assert_eq!(wrong.json()["code"], "offset_mismatch");

    let typed = client
        .request(
            Method::PATCH,
            &path,
            &[("upload-offset", "3"), ("content-type", "text/plain")],
            b"x",
        )
        .await;
    assert_eq!(typed.status, 415);
    assert_eq!(typed.json()["code"], "unsupported_media_type");
    let untyped = client
        .request(Method::PATCH, &path, &[("upload-offset", "3")], b"x")
        .await;
    assert_eq!(untyped.status, 415);

    let unnumbered = client
        .request(Method::PATCH, &path, &[("content-type", OFFSET_TYPE)], b"x")
        .await;
    assert_eq!(unnumbered.status, 400);

    let long = client.patch(&path, 3, b"0123456789").await;
    assert_eq!(long.status, 400);
    assert_eq!(long.json()["code"], "invalid_request");
    assert_eq!(client.offset(&path).await, 10);
    assert_eq!(
        std::fs::read(server.upload_file(id_of(&path))).unwrap(),
        b"abc0123456"
    );
}

#[tokio::test]
async fn a_dropped_connection_keeps_what_arrived_and_the_upload_resumes() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let source = bytes(300_000);
    let path = client.make(source.len() as u64).await;

    let patch = client.patch_streaming(&path, 0).await;
    patch.send(&source[..100_000]).await;
    client.reaches(&path, 100_000).await;
    patch.cut();
    // What arrived is kept: the next PATCH goes on from it, once the dropped one has let
    // go of the upload, and the hash of the whole proves every byte.
    let rest = client.patch(&path, 100_000, &source[100_000..]).await;
    assert_eq!(rest.status, 204, "{rest:?}");
    assert_eq!(rest.header("upload-offset"), Some("300000"));
    let stored = std::fs::read(server.upload_file(id_of(&path))).unwrap();
    assert_eq!(blake3::hash(&stored), blake3::hash(&source));
}

#[tokio::test]
async fn a_second_patch_stops_the_first_and_goes_on_from_its_offset() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let source = bytes(50_000);
    let path = client.make(source.len() as u64).await;

    let first = client.patch_streaming(&path, 0).await;
    first.send(&source[..20_000]).await;
    client.reaches(&path, 20_000).await;
    // The second names where the first has got to, and takes over.
    let second = client.patch(&path, 20_000, &source[20_000..]).await;
    assert_eq!(second.status, 204, "{second:?}");
    assert_eq!(second.header("upload-offset"), Some("50000"));
    // The first was stopped, not left waiting, and was told what it had written.
    let first = first.finish().await;
    assert_eq!(first.status, 204, "{first:?}");
    assert_eq!(first.header("upload-offset"), Some("20000"));
    let stored = std::fs::read(server.upload_file(id_of(&path))).unwrap();
    assert_eq!(blake3::hash(&stored), blake3::hash(&source));
}

#[tokio::test]
async fn a_second_patch_with_a_stale_offset_is_refused_after_stopping_the_first() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(100).await;
    let first = client.patch_streaming(&path, 0).await;
    first.send(b"0123456789").await;
    client.reaches(&path, 10).await;
    let second = client.patch(&path, 0, b"xxxxx").await;
    assert_eq!(second.status, 409, "{second:?}");
    assert_eq!(first.finish().await.header("upload-offset"), Some("10"));
    assert_eq!(client.offset(&path).await, 10);
    assert_eq!(
        std::fs::read(server.upload_file(id_of(&path))).unwrap(),
        b"0123456789"
    );
}

#[tokio::test]
async fn termination_deletes_the_file_and_the_row() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(10).await;
    let file = server.upload_file(id_of(&path));
    assert!(file.exists());
    let reply = client.request(Method::DELETE, &path, &[], b"").await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert!(!file.exists());
    assert_eq!(client.head(&path).await.status, 404);
    assert_eq!(client.patch(&path, 0, b"x").await.status, 404);
    assert_eq!(
        client.request(Method::DELETE, &path, &[], b"").await.status,
        404
    );
}

#[tokio::test]
async fn an_expired_upload_is_gone_and_the_sweep_deletes_it() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(10).await;
    let kept = client.make(10).await;
    let id = id_of(&path).to_owned();
    server.backdate_upload(&id, 1).await;
    let head = client.head(&path).await;
    assert_eq!(head.status, 410);
    let patch = client.patch(&path, 0, b"x").await;
    assert_eq!(patch.status, 410);
    assert_eq!(patch.json()["code"], "upload_expired");
    assert!(server.upload_file(&id).exists());
    server.sweep().await;
    assert!(!server.upload_file(&id).exists());
    assert_eq!(client.head(&path).await.status, 404);
    assert_eq!(client.head(&kept).await.status, 200);
}

#[tokio::test]
async fn an_upload_receiving_bytes_does_not_expire_under_its_patch() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let source = bytes(20);
    let path = client.make(20).await;
    let id = id_of(&path).to_owned();
    let patch = client.patch_streaming(&path, 0).await;
    patch.send(&source[..10]).await;
    client.reaches(&path, 10).await;
    // Its time passes while the bytes are still coming.
    server.backdate_upload(&id, 1).await;
    server.sweep().await;
    assert_eq!(client.head(&path).await.status, 200);
    assert!(server.upload_file(&id).exists());
    patch.send(&source[10..]).await;
    let reply = patch.finish().await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(reply.header("upload-offset"), Some("20"));
    assert_eq!(client.offset(&path).await, 20);
    assert_eq!(std::fs::read(server.upload_file(&id)).unwrap(), source);
    // Its expiry is 24 hours after the last bytes again, so the sweep leaves it.
    server.sweep().await;
    assert_eq!(client.head(&path).await.status, 200);
}

#[tokio::test]
async fn deleting_during_a_patch_stops_it_and_it_does_not_answer_for_a_deleted_upload() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(100).await;
    let patch = client.patch_streaming(&path, 0).await;
    patch.send(b"0123456789").await;
    client.reaches(&path, 10).await;
    let deleted = client.request(Method::DELETE, &path, &[], b"").await;
    assert_eq!(deleted.status, 204, "{deleted:?}");
    let reply = patch.finish().await;
    assert_eq!(reply.status, 404, "{reply:?}");
    assert_eq!(client.head(&path).await.status, 404);
    assert!(!server.upload_file(id_of(&path)).exists());
}

#[tokio::test]
async fn opening_the_library_sweeps_the_expired() {
    let scratch = support::Scratch::new();
    let options = hoard_server::ServeOptions {
        library: scratch.path().join("library"),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    };
    let server = hoard_server::Server::open(&options).await.unwrap();
    let state = server.state();
    let id = hoard_server::uploads::UploadId::generate().unwrap();
    state
        .database
        .write({
            let (id, uploads) = (id.clone(), state.uploads.clone());
            move |tx| {
                let user: i64 =
                    tx.query_row("SELECT id FROM users LIMIT 1", [], |row| row.get(0))?;
                hoard_server::uploads::rows::insert(tx, &id, user, 5, "", 1)?;
                uploads.create(&id)?;
                Ok::<_, hoard_server::uploads::Error>(())
            }
        })
        .await
        .unwrap();
    let file = state.uploads.path(&id);
    assert!(file.exists());
    drop(state);
    server.run(async {}).await.unwrap();
    let server = hoard_server::Server::open(&options).await.unwrap();
    assert!(!file.exists());
    drop(server);
}

#[tokio::test]
async fn every_response_names_the_protocol_and_a_request_without_it_is_refused() {
    let server = TestServer::sharing().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let client = Client::new(Target::Tcp(server.port(), Some(editor.token.clone())));
    let path = client.make(10).await;

    let replies = [
        client.create(10, None).await,
        client.head(&path).await,
        client.patch(&path, 0, b"a").await,
        // Errors carry it too.
        client.patch(&path, 7, b"a").await,
        client
            .head("/api/uploads/00000000000000000000000000000000")
            .await,
        client.head("/api/uploads/nonsense").await,
        client.request(Method::PUT, &path, &[], b"").await,
        client.request(Method::DELETE, &path, &[], b"").await,
        // The boundary's refusals too.
        Client::new(Target::Tcp(server.port(), None))
            .head(&path)
            .await,
        Client::new(Target::Tcp(server.port(), Some("00".repeat(32))))
            .head(&path)
            .await,
    ];
    for reply in &replies {
        assert_eq!(reply.header("tus-resumable"), Some("1.0.0"), "{reply:?}");
    }
    assert_eq!(replies[4].status, 404);
    assert_eq!(replies[5].status, 404);
    assert_eq!(replies[6].status, 405);
    assert_eq!(replies[8].status, 401);
    assert_eq!(replies[9].status, 401);

    let mut bare = Client::new(Target::Tcp(server.port(), Some(editor.token.clone())));
    bare.tus = false;
    for reply in [
        bare.create(10, None).await,
        bare.head(&path).await,
        bare.request(Method::DELETE, &path, &[], b"").await,
    ] {
        assert_eq!(reply.status, 412, "{reply:?}");
        assert_eq!(reply.header("tus-version"), Some("1.0.0"));
        assert_eq!(reply.header("tus-resumable"), Some("1.0.0"));
    }
    assert_eq!(bare.head(&path).await.status, 412);
    let wrong = bare
        .request(Method::HEAD, &path, &[("tus-resumable", "0.2.2")], b"")
        .await;
    assert_eq!(wrong.status, 412);
}

#[tokio::test]
async fn an_upload_belongs_to_the_user_who_made_it() {
    let server = TestServer::sharing().await;
    let ann = server.pair("Ann", Role::Editor).await;
    let bob = server.pair("Bob", Role::Editor).await;
    let viewer = server.pair("Vic", Role::Viewer).await;
    let ann = Client::new(Target::Tcp(server.port(), Some(ann.token)));
    let bob = Client::new(Target::Tcp(server.port(), Some(bob.token)));
    let path = ann.make(10).await;

    assert_eq!(bob.head(&path).await.status, 404);
    assert_eq!(bob.patch(&path, 0, b"x").await.status, 404);
    assert_eq!(
        bob.request(Method::DELETE, &path, &[], b"").await.status,
        404
    );
    assert_eq!(ann.head(&path).await.status, 200);

    let viewer = Client::new(Target::Tcp(server.port(), Some(viewer.token)));
    assert_eq!(viewer.create(10, None).await.status, 403);
    assert_eq!(viewer.head(&path).await.status, 403);

    let nobody = Client::new(Target::Tcp(server.port(), None));
    assert_eq!(nobody.create(10, None).await.status, 401);
    assert_eq!(nobody.patch(&path, 0, b"x").await.status, 401);
}

#[cfg(unix)] // Windows has no modes.
#[tokio::test]
async fn the_directory_is_for_this_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let server = TestServer::start().await;
    let mode = std::fs::metadata(server.library().join("uploads"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[tokio::test]
async fn a_paired_editor_uploads_a_file_over_tcp_in_pieces() {
    let server = TestServer::sharing().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let client = Client::new(Target::Tcp(server.port(), Some(editor.token)));
    let source = bytes(1_000_000);
    let created = client
        .create(
            source.len() as u64,
            Some("filename Y2F0LmpwZw==,empty ,flag"),
        )
        .await;
    assert_eq!(created.status, 201);
    let path = created.header("location").unwrap().to_owned();
    let mut offset = 0;
    for piece in source.chunks(300_000) {
        let reply = client.patch(&path, offset, piece).await;
        assert_eq!(reply.status, 204, "{reply:?}");
        offset += piece.len() as u64;
        assert_eq!(
            reply.header("upload-offset"),
            Some(offset.to_string().as_str())
        );
    }
    let stored = std::fs::read(server.upload_file(id_of(&path))).unwrap();
    assert_eq!(blake3::hash(&stored), blake3::hash(&source));
    let head = client.head(&path).await;
    assert_eq!(head.header("upload-offset"), Some("1000000"));
    assert_eq!(
        head.header("upload-metadata"),
        Some("filename Y2F0LmpwZw==,empty ,flag")
    );
}

#[tokio::test]
async fn length_past_i64_max_is_413_naming_the_maximum_not_disk_space() {
    let server = TestServer::start().await;
    let client = owner(&server);

    let over_max = (i64::MAX as u64 + 1).to_string();
    let reply = client
        .request(
            Method::POST,
            "/api/uploads",
            &[("upload-length", &over_max)],
            b"",
        )
        .await;
    assert_eq!(reply.status, 413, "{reply:?}");
    assert_eq!(reply.json()["code"], "upload_too_large");
    let message = reply.json()["message"].as_str().unwrap().to_owned();
    assert!(message.contains("maximum"), "{message}");
    assert!(!message.contains("disk"), "{message}");

    // Within i64::MAX but more than the disk has still blames free space.
    let too_big_for_disk = i64::MAX.to_string();
    let reply = client
        .request(
            Method::POST,
            "/api/uploads",
            &[("upload-length", &too_big_for_disk)],
            b"",
        )
        .await;
    assert_eq!(reply.status, 413, "{reply:?}");
    assert_eq!(reply.json()["code"], "upload_too_large");
    let message = reply.json()["message"].as_str().unwrap().to_owned();
    assert!(message.contains("disk"), "{message}");
}

#[tokio::test]
async fn three_concurrent_patches_finish_in_order_and_the_newest_completes_unstopped() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(10).await;
    let id = hoard_server::uploads::UploadId::parse(id_of(&path)).unwrap();

    // First PATCH writes the prefix and holds the upload while two more PATCHes queue.
    let first = client.patch(&path, 0, b"01234").await;
    assert_eq!(first.status, 204, "{first:?}");
    let hold = server.state().uploads.claim(&id).await;
    let mut waiting = server.state().uploads.claim_waiters();

    let second_client = owner(&server);
    let second_path = path.clone();
    let second = tokio::spawn(async move { second_client.patch(&second_path, 5, b"aaaaa").await });
    waiting.wait_for(|&count| count == 1).await.unwrap();

    let third_client = owner(&server);
    let third_path = path.clone();
    let third = tokio::spawn(async move { third_client.patch(&third_path, 5, b"bbbbb").await });
    waiting.wait_for(|&count| count == 2).await.unwrap();

    // Releasing the first claim lets the already-stopped second finish without touching the
    // third, and the third writes the remaining bytes unstopped.
    drop(hold);
    let second = second.await.unwrap();
    let third = third.await.unwrap();
    assert_eq!(second.status, 204, "{second:?}");
    assert_eq!(second.header("upload-offset"), Some("5"));
    assert_eq!(third.status, 204, "{third:?}");
    assert_eq!(third.header("upload-offset"), Some("10"));
    assert_eq!(
        std::fs::read(server.upload_file(id_of(&path))).unwrap(),
        b"01234bbbbb"
    );
}

#[tokio::test]
async fn concurrent_delete_and_patch_clean_up_in_both_arrival_orders() {
    let server = TestServer::start().await;
    let client = owner(&server);

    // Order 1: PATCH queues first, then DELETE queues behind it.
    let path1 = client.make(10).await;
    let id1 = hoard_server::uploads::UploadId::parse(id_of(&path1)).unwrap();
    let hold = server.state().uploads.claim(&id1).await;
    let mut waiting = server.state().uploads.claim_waiters();

    let patch_task = tokio::spawn({
        let client = owner(&server);
        let path = path1.clone();
        async move { client.patch(&path, 0, b"hello").await }
    });
    waiting.wait_for(|&count| count == 1).await.unwrap();

    let delete_task = tokio::spawn({
        let client = owner(&server);
        let path = path1.clone();
        async move { client.request(Method::DELETE, &path, &[], b"").await }
    });
    waiting.wait_for(|&count| count == 2).await.unwrap();

    drop(hold);
    let patch_reply = patch_task.await.unwrap();
    let delete_reply = delete_task.await.unwrap();
    assert_eq!(delete_reply.status, 204, "{delete_reply:?}");
    assert_eq!(patch_reply.status, 404, "{patch_reply:?}");
    assert_eq!(client.head(&path1).await.status, 404);
    assert!(!server.upload_file(id_of(&path1)).exists());

    // Order 2: DELETE queues first, then PATCH queues behind it after passing `find`.
    let path2 = client.make(10).await;
    let id2 = hoard_server::uploads::UploadId::parse(id_of(&path2)).unwrap();
    let hold = server.state().uploads.claim(&id2).await;

    let delete_task = tokio::spawn({
        let client = owner(&server);
        let path = path2.clone();
        async move { client.request(Method::DELETE, &path, &[], b"").await }
    });
    waiting.wait_for(|&count| count == 1).await.unwrap();

    let patch_task = tokio::spawn({
        let client = owner(&server);
        let path = path2.clone();
        async move { client.patch(&path, 0, b"hello").await }
    });
    waiting.wait_for(|&count| count == 2).await.unwrap();

    drop(hold);
    let delete_reply = delete_task.await.unwrap();
    let patch_reply = patch_task.await.unwrap();
    assert_eq!(delete_reply.status, 204, "{delete_reply:?}");
    assert_eq!(patch_reply.status, 404, "{patch_reply:?}");
    assert_eq!(client.head(&path2).await.status, 404);
    assert!(!server.upload_file(id_of(&path2)).exists());
}

#[tokio::test]
async fn storage_full_during_patch_returns_500_keeps_partial_bytes_and_resumes() {
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(11).await;

    server
        .state()
        .uploads
        .fail_next_write_after(5, std::io::ErrorKind::StorageFull);
    let failed = client.patch(&path, 0, b"hello world").await;
    assert_eq!(failed.status, 500, "{failed:?}");
    assert_eq!(failed.json()["code"], "internal");

    assert_eq!(client.offset(&path).await, 5);
    assert_eq!(
        std::fs::read(server.upload_file(id_of(&path))).unwrap(),
        b"hello"
    );

    let resumed = client.patch(&path, 5, b" world").await;
    assert_eq!(resumed.status, 204, "{resumed:?}");
    assert_eq!(resumed.header("upload-offset"), Some("11"));
    assert_eq!(
        std::fs::read(server.upload_file(id_of(&path))).unwrap(),
        b"hello world"
    );
}

#[tokio::test(start_paused = true)]
async fn the_hourly_sweep_timer_deletes_an_expired_upload() {
    tokio::time::resume();
    let server = TestServer::start().await;
    let client = owner(&server);
    let path = client.make(10).await;
    let id = id_of(&path).to_owned();
    server.backdate_upload(&id, 1).await;
    assert!(server.upload_file(&id).exists());

    tokio::time::pause();
    tokio::time::advance(hoard_server::SWEEP_EVERY).await;
    tokio::task::yield_now().await;
    tokio::time::resume();

    let deadline = std::time::Instant::now() + HANG;
    loop {
        if client.head(&path).await.status == 404 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the hourly sweep did not delete the expired upload"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the hourly sweep; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!server.upload_file(&id).exists());
    server.stop().await;
}
