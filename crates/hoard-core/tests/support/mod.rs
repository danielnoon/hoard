//! What the tests against a real `hoard-server` share: a scratch library served on
//! the test's runtime, over the local socket and a free TCP port.

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use hoard_api::{ItemId, Kind};
use hoard_core::api::ApiClient;
use hoard_core::http::testing::{GatedClient, HANG, RequestGate};
use hoard_core::http::{HttpClient, ReqwestHttpClient};
use hoard_server::items::{self, NewItem, NewVersion};
use hoard_server::{ServeOptions, Server};
use tokio::io::AsyncWriteExt;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub use hoard_server::scratch;
use scratch::Scratch;

/// A PNG of one row whose grey pixels are `seed`'s bytes: media the server takes, which
/// differs with `seed`, so that no two seeds are one file.
pub fn png(seed: &[u8]) -> Vec<u8> {
    let width = u32::try_from(seed.len()).unwrap();
    let picture = image::GrayImage::from_raw(width, 1, seed.to_vec()).expect("a seed of bytes");
    let mut png = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("a PNG is written");
    png.into_inner()
}

/// [`png`] of `seed`, made exactly `length` bytes long by a `tEXt` chunk of dots before
/// its `IEND`, which readers skip.
pub fn png_of_length(seed: &[u8], length: usize) -> Vec<u8> {
    let mut png = png(seed);
    if png.len() == length {
        return png;
    }
    const KEYWORD: &[u8] = b"Comment\0";
    // Length, type and CRC, around the keyword and the text.
    let shortest = png.len() + 12 + KEYWORD.len();
    assert!(
        length >= shortest,
        "a PNG of this seed is at least {shortest} bytes"
    );
    let mut data = KEYWORD.to_vec();
    data.resize(length - png.len() - 12, b'.');
    let mut chunk = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    let typed = [&b"tEXt"[..], &data].concat();
    chunk.extend(&typed);
    chunk.extend(crc32(&typed).to_be_bytes());
    // `IEND` is the last 12 bytes.
    let end = png.len() - 12;
    png.splice(end..end, chunk);
    png
}

/// The CRC-32 a PNG chunk ends with, over its type and data.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The client of the server's local endpoint, as the desktop makes it: over its socket, or on
/// Windows its pipe.
pub fn local(endpoint: &std::path::Path) -> Arc<dyn HttpClient> {
    #[cfg(unix)]
    return Arc::new(ReqwestHttpClient::unix_socket(endpoint));
    #[cfg(windows)]
    {
        use hoard_core::http::{LocalHttpClient, PipeServer};
        Arc::new(LocalHttpClient::named_pipe(endpoint, PipeServer::SameUser))
    }
}

/// A server on the test's runtime. [`Harness::start`] opens its network listener on a free
/// port; [`Harness::local_only`] leaves it closed.
pub struct Harness {
    pub socket: PathBuf,
    pub port: u16,
    pub state: hoard_server::api::AppState,
    library: PathBuf,
    local_only: bool,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
    // Last, so the directory outlives the server.
    _scratch: Scratch,
}

impl Harness {
    pub async fn start() -> Harness {
        Harness::start_with(false, 0).await
    }

    /// A server with its network listener closed, to open on `port`, where a link's
    /// address will then reach it.
    pub async fn local_only(port: u16) -> Harness {
        Harness::start_with(true, port).await
    }

    async fn start_with(local_only: bool, port: u16) -> Harness {
        let scratch = Scratch::new();
        let library = scratch.path().join("library");
        let running = launch(&library, local_only, port).await;
        Harness {
            socket: running.socket,
            port: running.port,
            state: running.state,
            library,
            local_only,
            stop: Some(running.stop),
            task: Some(running.task),
            _scratch: scratch,
        }
    }

    /// Stops the server and leaves it stopped, to start again with [`Harness::resume`].
    pub async fn pause(&mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.task.take().unwrap().await.unwrap().unwrap();
    }

    /// Starts the server again after [`Harness::pause`].
    pub async fn resume(&mut self) {
        let running = launch(&self.library, self.local_only, self.port).await;
        self.socket = running.socket;
        self.state = running.state;
        self.stop = Some(running.stop);
        self.task = Some(running.task);
    }

    /// The port the listener has now: for a harness made with port 0, the one it got
    /// when it opened.
    pub fn live_port(&self) -> u16 {
        self.state.sharing.port()
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.live_port())
    }

    /// The owner's client, over the local socket.
    pub fn owner(&self) -> ApiClient {
        ApiClient::local(local(&self.socket))
    }

    pub fn tcp(&self) -> Arc<dyn HttpClient> {
        Arc::new(ReqwestHttpClient::new())
    }

    /// Adds an item as `TestServer::add_item` does: a blob, then the item, ready.
    pub async fn add_item(&self) -> ItemId {
        self.add_item_of(Kind::Image, "file.png", None).await
    }

    /// As [`Harness::add_item`], of a kind with a file name and a media type.
    pub async fn add_item_of(
        &self,
        kind: Kind,
        file_name: &str,
        media_type: Option<&str>,
    ) -> ItemId {
        let (file_name, media_type) = (file_name.to_owned(), media_type.map(str::to_owned));
        let mut writer = self.state.blobs.writer().await.expect("a blob is written");
        writer.write_all(b"test blob").await.unwrap();
        let pages = vec![NewVersion {
            blob: writer.finish().await.expect("a blob is stored"),
            file_name: Some(file_name),
            media_type,
            kind,
        }];
        self.state
            .database
            .write(move |tx| {
                let owner = hoard_server::accounts::users::owner(tx)?;
                let id = items::create(
                    tx,
                    &NewItem {
                        pages,
                        attachments: vec![],
                    },
                    owner.id,
                )
                .expect("an item is created");
                // Ready, as its jobs would leave it.
                items::make_ready(tx, id)?;
                Ok::<_, hoard_server::accounts::Error>(id)
            })
            .await
            .expect("an item is added")
    }

    /// Adds an item as [`Harness::add_item`] does, and announces it on the event stream
    /// as the server does when a commit makes one, naming no device: the harness writes
    /// the database directly, which announces nothing.
    ///
    /// Kept for the grid's tests of an item another device added. An item committed
    /// through [`Harness::commit_item`] comes over the local socket, as the desktop's own
    /// device, whose notices a grid of the bundled library takes as its own: it reloads
    /// at once rather than show `may_have_changed`. Committing as another device would
    /// take that device paired over TCP, which a local-only harness has no listener for.
    pub async fn add_item_announced(&self) -> ItemId {
        let id = self.add_item().await;
        self.state
            .events
            .items_changed(hoard_server::events::ItemsChange {
                items: vec![id],
                many: false,
                places: vec![hoard_api::Place::All, hoard_api::Place::Inbox],
                device: None,
                hidden: false,
            });
        id
    }

    /// Adds an item as a device does: an upload of a PNG no other item holds, then a commit
    /// through the owner's client. The server announces it on the event stream, naming
    /// the local device, once its jobs leave it ready.
    pub async fn commit_item(&self) -> ItemId {
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let bytes = png(format!("item {n} of process {}", std::process::id()).as_bytes());
        // "a.png".
        let upload = self.add_upload(&bytes, "filename YS5wbmc=").await;
        let committed = self
            .owner()
            .commit(hoard_api::CommitRequest {
                uploads: vec![upload],
                ..hoard_api::CommitRequest::default()
            })
            .await
            .expect("the upload is committed");
        assert_eq!(committed.outcome, hoard_api::CommitOutcome::Added);
        committed.item.expect("an item was made")
    }

    /// The server's notices from now on, to wait for an item committed through the API
    /// to be ready with [`next_change`]: until then it is in no list.
    pub fn notices(&self) -> hoard_server::events::Subscription {
        self.state.events.subscribe(None)
    }

    /// Makes a finished upload of the owner's holding `bytes`, as the tus endpoints leave
    /// one, and returns its ID.
    pub async fn add_upload(&self, bytes: &[u8], metadata: &str) -> String {
        use hoard_server::uploads::{UploadId, rows};
        let id = UploadId::generate().unwrap();
        self.state.uploads.create(&id).unwrap();
        std::fs::write(self.state.uploads.path(&id), bytes).unwrap();
        let (row_id, metadata, length) = (id.clone(), metadata.to_owned(), bytes.len() as i64);
        self.state
            .database
            .write(move |tx| {
                let owner = hoard_server::accounts::users::owner(tx)?;
                rows::insert(
                    tx,
                    &row_id,
                    owner.id,
                    length,
                    &metadata,
                    hoard_server::accounts::now(),
                )
            })
            .await
            .expect("an upload row is made");
        id.to_string()
    }

    pub async fn stop(mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.task.take().unwrap().await.unwrap().unwrap();
    }
}

struct Running {
    socket: PathBuf,
    port: u16,
    state: hoard_server::api::AppState,
    stop: oneshot::Sender<()>,
    task: JoinHandle<std::io::Result<()>>,
}

/// Opens the server on `library` and runs it on the test's runtime.
async fn launch(library: &std::path::Path, local_only: bool, port: u16) -> Running {
    let server = Server::open(&ServeOptions {
        library: library.to_owned(),
        socket: None,
        local_only,
        port,
        fixed_addresses: None,
    })
    .await
    .expect("the server starts on a fresh library");
    let socket = server.socket().to_owned();
    let state = server.state();
    let port = state.sharing.port();
    // As `TestServer::sharing` does: a link's `at` then reaches the listener, on the
    // port it gets when it opens, whatever routes the machine has.
    state.sharing.fix_loopback();
    let (stop, stopped) = oneshot::channel();
    let task = tokio::spawn(server.run(async {
        let _ = stopped.await;
    }));
    Running {
        socket,
        port,
        state,
        stop,
        task,
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

/// The bundled client, as the desktop makes it, that counts the event streams open and
/// keeps the requests it sent, each as `METHOD path`. It sits on a [`GatedClient`], whose
/// holds a test may use.
pub struct Counting {
    inner: Arc<GatedClient>,
    /// Holds requests, and logs them.
    pub gate: Arc<GatedClient>,
    /// Each stream opened as `open` and each let go as `release`, in order, with the
    /// markers a test pushes between them.
    pub events: Arc<std::sync::Mutex<Vec<String>>>,
    pub open: Arc<std::sync::atomic::AtomicUsize>,
    pub requests: Arc<std::sync::Mutex<Vec<String>>>,
    /// The same requests, each with its query string.
    pub urls: Arc<std::sync::Mutex<Vec<String>>>,
    /// Each request that has a body, as `METHOD path body`.
    pub bodies: Arc<std::sync::Mutex<Vec<String>>>,
    /// How many of the next streams opened are answered 401 in place of the server's
    /// answer, as for a revoked device; each is logged in `events` as `refused`.
    pub refuse: Arc<std::sync::atomic::AtomicUsize>,
    /// The request, as `METHOD path`, that gets no answer and is not sent, once.
    pub fail_once: Arc<std::sync::Mutex<Option<String>>>,
    /// The request, as `METHOD path`, that the server answers and the client is told was
    /// lost, once.
    pub lose_once: Arc<std::sync::Mutex<Option<String>>>,
    /// The request, as `METHOD path`, that is answered 400 in place of being sent, once.
    pub reject_once: Arc<std::sync::Mutex<Option<String>>>,
    /// While there is one, what comes on an event stream waits at it.
    pub hold_events: Arc<std::sync::Mutex<Option<Arc<RequestGate>>>>,
}

impl Counting {
    pub fn new(socket: &std::path::Path) -> Counting {
        let gate = GatedClient::new(local(socket));
        Counting {
            inner: gate.clone(),
            gate,
            events: Arc::default(),
            open: Arc::default(),
            requests: Arc::default(),
            urls: Arc::default(),
            bodies: Arc::default(),
            refuse: Arc::default(),
            fail_once: Arc::default(),
            lose_once: Arc::default(),
            reject_once: Arc::default(),
            hold_events: Arc::default(),
        }
    }
}

/// How many of `requests` are `what`.
pub fn count(requests: &std::sync::Mutex<Vec<String>>, what: &str) -> usize {
    requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| *r == what)
        .count()
}

#[async_trait::async_trait]
impl HttpClient for Counting {
    async fn send(
        &self,
        request: hoard_core::http::HttpRequest,
        timeout: std::time::Duration,
    ) -> Result<hoard_core::http::HttpResponse, hoard_core::http::HttpError> {
        let path = request.url.split('?').next().unwrap_or("");
        let path = path.find("/api").map_or(path, |at| &path[at..]);
        let named = format!("{} {path}", request.method.as_str());
        let with_query = request.url.find("/api").map_or("", |at| &request.url[at..]);
        self.urls.lock().unwrap().push(format!(
            "{} {with_query}",
            format!("{:?}", request.method).to_uppercase()
        ));
        self.requests
            .lock()
            .unwrap()
            .push(format!("{:?} {path}", request.method).to_uppercase());
        if !request.body.is_empty() {
            self.bodies.lock().unwrap().push(format!(
                "{} {path} {}",
                format!("{:?}", request.method).to_uppercase(),
                String::from_utf8_lossy(&request.body)
            ));
        }
        if self
            .fail_once
            .lock()
            .unwrap()
            .take_if(|fails| *fails == named)
            .is_some()
        {
            return Err(hoard_core::http::HttpError::Connect {
                detail: "refused".into(),
            });
        }
        if self
            .reject_once
            .lock()
            .unwrap()
            .take_if(|rejected| *rejected == named)
            .is_some()
        {
            return Ok(hoard_core::http::HttpResponse {
                head: hoard_core::http::HttpResponseHead {
                    status: 400,
                    headers: vec![hoard_core::http::HttpHeader::new(
                        "content-type",
                        "application/json",
                    )],
                },
                body: br#"{"code":"invalid_request","message":"unknown field `text`"}"#.to_vec(),
            });
        }
        let lost = self
            .lose_once
            .lock()
            .unwrap()
            .take_if(|loses| *loses == named)
            .is_some();
        let answer = self.inner.send(request, timeout).await;
        if lost {
            return Err(hoard_core::http::HttpError::ConnectionLost {
                detail: "lost".into(),
            });
        }
        answer
    }

    async fn open(
        &self,
        request: hoard_core::http::HttpRequest,
        timeouts: hoard_core::http::StreamTimeouts,
    ) -> Result<hoard_core::http::OpenResponse, hoard_core::http::HttpError> {
        let opened = self.inner.open(request, timeouts).await?;
        use std::sync::atomic::Ordering::SeqCst;
        // The tests that refuse open one stream at a time.
        let refused = self.refuse.load(SeqCst) > 0;
        if refused {
            self.refuse.fetch_sub(1, SeqCst);
        }
        if refused {
            opened.body.release();
            self.events.lock().unwrap().push("refused".into());
            return Ok(hoard_core::http::OpenResponse {
                head: hoard_core::http::HttpResponseHead {
                    status: 401,
                    headers: vec![hoard_core::http::HttpHeader::new(
                        "content-type",
                        "application/json",
                    )],
                },
                body: Arc::new(Emptied),
            });
        }
        self.events.lock().unwrap().push("open".into());
        Ok(counted_into(
            opened,
            &self.open,
            &self.events,
            &self.hold_events,
        ))
    }
}

/// A body with nothing in it.
struct Emptied;

#[async_trait::async_trait]
impl hoard_core::http::ResponseBody for Emptied {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, hoard_core::http::HttpError> {
        Ok(None)
    }

    fn release(&self) {}
}

/// `opened`, counted in `open` until its body is released.
pub fn counted(
    opened: hoard_core::http::OpenResponse,
    open: &Arc<std::sync::atomic::AtomicUsize>,
) -> hoard_core::http::OpenResponse {
    counted_into(opened, open, &Arc::default(), &Arc::default())
}

/// `opened`, counted in `open` until its body is released, which is logged in `events`.
fn counted_into(
    opened: hoard_core::http::OpenResponse,
    open: &Arc<std::sync::atomic::AtomicUsize>,
    events: &Arc<std::sync::Mutex<Vec<String>>>,
    held: &Arc<std::sync::Mutex<Option<Arc<RequestGate>>>>,
) -> hoard_core::http::OpenResponse {
    open.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    hoard_core::http::OpenResponse {
        head: opened.head,
        body: Arc::new(CountedBody {
            body: opened.body,
            open: open.clone(),
            events: events.clone(),
            held: held.clone(),
            released: std::sync::atomic::AtomicBool::new(false),
        }),
    }
}

struct CountedBody {
    body: Arc<dyn hoard_core::http::ResponseBody>,
    open: Arc<std::sync::atomic::AtomicUsize>,
    events: Arc<std::sync::Mutex<Vec<String>>>,
    held: Arc<std::sync::Mutex<Option<Arc<RequestGate>>>>,
    released: std::sync::atomic::AtomicBool,
}

#[async_trait::async_trait]
impl hoard_core::http::ResponseBody for CountedBody {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, hoard_core::http::HttpError> {
        let chunk = self.body.next_chunk().await;
        let held = self.held.lock().unwrap().clone();
        if let Some(gate) = held {
            gate.pass().await;
        }
        chunk
    }

    fn release(&self) {
        use std::sync::atomic::Ordering;
        if !self.released.swap(true, Ordering::SeqCst) {
            self.events.lock().unwrap().push("release".into());
            self.open.fetch_sub(1, Ordering::SeqCst);
        }
        self.body.release();
    }
}

/// The items the next `items_changed` on `notices` names.
pub async fn next_change(notices: &mut hoard_server::events::Subscription) -> Vec<ItemId> {
    loop {
        let next = tokio::time::timeout(HANG, notices.next())
            .await
            .expect("a notice arrived")
            .expect("the server is running");
        if let hoard_server::events::Next::Event(published) = next
            && let hoard_api::ServerEvent::ItemsChanged { items, .. } = published.event
        {
            return items;
        }
    }
}
