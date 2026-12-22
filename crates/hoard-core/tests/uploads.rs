//! The tus calls and the `Uploader` against a real `hoard-server`, as the owner over the
//! local socket, with faults injected by a wrapper around the real client.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{CommitOutcome, CommitRequest, ErrorCode, Kind};
use hoard_core::api::{ApiClient, ClientError};
use hoard_core::http::testing::RequestGate;
use hoard_core::http::{
    HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead, OpenResponse,
    ReqwestHttpClient, StreamTimeouts,
};
use hoard_core::uploads::{
    FileSource, UploadError, UploadId, UploadMetadata, UploadSettings, UploadSource, Uploader,
};

mod support;
use support::Harness;

const CHUNK: usize = 64 * 1024;

fn settings() -> UploadSettings {
    UploadSettings {
        chunk: CHUNK,
        first_wait: Duration::from_millis(1),
        longest_wait: Duration::from_millis(4),
        tries: 5,
    }
}

/// Bytes that differ from place to place, so a misplaced chunk shows.
fn bytes_of(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i * 7 + i / 251) as u8).collect()
}

/// A source in memory that says it is `claimed` bytes long.
struct MemorySource {
    bytes: Vec<u8>,
    claimed: u64,
}

impl MemorySource {
    fn new(bytes: Vec<u8>) -> MemorySource {
        let claimed = bytes.len() as u64;
        MemorySource { bytes, claimed }
    }
}

#[async_trait::async_trait]
impl UploadSource for MemorySource {
    fn length(&self) -> u64 {
        self.claimed
    }

    async fn read(&self, offset: u64, max: usize) -> std::io::Result<Vec<u8>> {
        let start = (offset as usize).min(self.bytes.len());
        let end = (start + max).min(self.bytes.len());
        Ok(self.bytes[start..end].to_vec())
    }
}

#[derive(Clone, Copy)]
enum Fault {
    /// Lost before anything is sent.
    Lost,
    /// Half the body delivered, then lost.
    HalfThenLost,
    /// All delivered, then a time limit.
    AllThenTimeout,
    /// Answered 503 without asking the server.
    Unavailable,
    /// Answered with this status without asking the server.
    Status(u16),
    /// The request reaches the server only when the test lets `late` go; the caller is
    /// told at once that its time limit passed.
    Late,
    /// Held at `held` until the test lets it go, then sent as it is.
    Held,
}

/// An answer for the next request of a method, without asking the server.
struct Canned {
    method: HttpMethod,
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Logged {
    method: HttpMethod,
    offset: Option<u64>,
    body: usize,
}

/// The real client, logging each request and applying a script to the n-th PATCH
/// (counting from 1).
struct Faulty {
    inner: Arc<ReqwestHttpClient>,
    log: Mutex<Vec<Logged>>,
    patches: AtomicUsize,
    /// The next this many HEADs are lost before sending.
    fail_heads: AtomicUsize,
    /// HEADs answer an offset past the length.
    lie_head: std::sync::atomic::AtomicBool,
    script: Box<dyn Fn(usize) -> Option<Fault> + Send + Sync>,
    /// Answers given to the next requests of their methods, each once.
    canned: Mutex<Vec<Canned>>,
    /// Holds the requests of [`Fault::Late`] before they go to the server.
    late: Arc<RequestGate>,
    /// Holds the requests of [`Fault::Held`].
    held: Arc<RequestGate>,
    /// One permit for each late request the server has answered.
    delivered: Arc<tokio::sync::Semaphore>,
}

impl Faulty {
    fn new(
        harness: &Harness,
        script: impl Fn(usize) -> Option<Fault> + Send + Sync + 'static,
    ) -> Arc<Faulty> {
        Arc::new(Faulty {
            inner: Arc::new(ReqwestHttpClient::unix_socket(&harness.socket)),
            log: Mutex::default(),
            patches: AtomicUsize::new(0),
            fail_heads: AtomicUsize::new(0),
            lie_head: Default::default(),
            script: Box::new(script),
            canned: Mutex::default(),
            late: RequestGate::new(),
            held: RequestGate::new(),
            delivered: Arc::new(tokio::sync::Semaphore::new(0)),
        })
    }

    fn client(self: &Arc<Self>) -> ApiClient {
        ApiClient::local(self.clone())
    }

    /// The next request of `method` is answered so, once.
    fn answer_next(&self, method: HttpMethod, status: u16, headers: &[(&'static str, &str)]) {
        self.answer_next_with(method, status, headers, Vec::new());
    }

    fn answer_next_with(
        &self,
        method: HttpMethod,
        status: u16,
        headers: &[(&'static str, &str)],
        body: Vec<u8>,
    ) {
        self.canned.lock().unwrap().push(Canned {
            method,
            status,
            headers: headers.iter().map(|(k, v)| (*k, (*v).to_owned())).collect(),
            body,
        });
    }

    fn log(&self) -> Vec<Logged> {
        self.log.lock().unwrap().clone()
    }

    fn patches(&self) -> Vec<Logged> {
        self.log()
            .into_iter()
            .filter(|entry| entry.method == HttpMethod::Patch)
            .collect()
    }
}

#[async_trait::async_trait]
impl HttpClient for Faulty {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let offset = request
            .headers
            .iter()
            .find(|h| h.name == "upload-offset")
            .and_then(|h| h.value.parse().ok());
        self.log.lock().unwrap().push(Logged {
            method: request.method,
            offset,
            body: request.body.len(),
        });
        let canned = {
            let mut canned = self.canned.lock().unwrap();
            let at = canned.iter().position(|c| c.method == request.method);
            at.map(|at| canned.remove(at))
        };
        if let Some(canned) = canned {
            return Ok(HttpResponse {
                head: HttpResponseHead {
                    status: canned.status,
                    headers: canned
                        .headers
                        .iter()
                        .map(|(name, value)| hoard_core::http::HttpHeader::new(*name, value))
                        .collect(),
                },
                body: canned.body,
            });
        }
        if request.method == HttpMethod::Head {
            if self
                .fail_heads
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
            {
                return Err(HttpError::ConnectionLost {
                    detail: "lost before sending".into(),
                });
            }
            if self.lie_head.load(Ordering::SeqCst) {
                return Ok(HttpResponse {
                    head: HttpResponseHead {
                        status: 200,
                        headers: vec![
                            hoard_core::http::HttpHeader::new("upload-offset", "200"),
                            hoard_core::http::HttpHeader::new("upload-length", "100"),
                        ],
                    },
                    body: Vec::new(),
                });
            }
        }
        if request.method != HttpMethod::Patch {
            return self.inner.send(request, timeout).await;
        }
        let n = self.patches.fetch_add(1, Ordering::SeqCst) + 1;
        match (self.script)(n) {
            None => self.inner.send(request, timeout).await,
            Some(Fault::Lost) => Err(HttpError::ConnectionLost {
                detail: "lost before sending".into(),
            }),
            Some(Fault::HalfThenLost) => {
                let mut half = request;
                half.body.truncate(half.body.len() / 2);
                let _ = self.inner.send(half, timeout).await;
                Err(HttpError::ConnectionLost {
                    detail: "lost half way".into(),
                })
            }
            Some(Fault::AllThenTimeout) => {
                let _ = self.inner.send(request, timeout).await;
                Err(HttpError::Timeout {
                    detail: "no answer".into(),
                })
            }
            Some(Fault::Unavailable) => Ok(status_only(503)),
            Some(Fault::Status(status)) => Ok(status_only(status)),
            Some(Fault::Late) => {
                let (inner, late, delivered) = (
                    self.inner.clone(),
                    self.late.clone(),
                    self.delivered.clone(),
                );
                tokio::spawn(async move {
                    late.pass().await;
                    let _ = inner.send(request, timeout).await;
                    delivered.add_permits(1);
                });
                Err(HttpError::Timeout {
                    detail: "no answer in time".into(),
                })
            }
            Some(Fault::Held) => {
                self.held.pass().await;
                self.inner.send(request, timeout).await
            }
        }
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.inner.open(request, timeouts).await
    }
}

fn status_only(status: u16) -> HttpResponse {
    HttpResponse {
        head: HttpResponseHead {
            status,
            headers: Vec::new(),
        },
        body: Vec::new(),
    }
}

fn no_progress(_: hoard_core::uploads::Progress) {}

fn held(harness: &Harness, id: &UploadId) -> Vec<u8> {
    let id = hoard_server::uploads::UploadId::parse(id.as_str()).unwrap();
    std::fs::read(harness.state.uploads.path(&id)).unwrap()
}

async fn start(
    script: impl Fn(usize) -> Option<Fault> + Send + Sync + 'static,
) -> (Harness, Arc<Faulty>, Uploader) {
    let harness = Harness::start().await;
    let faulty = Faulty::new(&harness, script);
    let uploader = Uploader::with_settings(faulty.client(), settings());
    (harness, faulty, uploader)
}

#[tokio::test]
async fn each_call_gives_what_the_server_says() {
    let harness = Harness::start().await;
    let client = harness.owner();
    let options = client.upload_options().await.unwrap();
    assert_eq!(options.resumable, "1.0.0");
    assert_eq!(options.versions, ["1.0.0"]);
    assert_eq!(
        options.extensions,
        ["creation", "termination", "expiration"]
    );

    let id = client
        .create_upload(11, &UploadMetadata::default())
        .await
        .unwrap();
    let state = client.upload_state(&id).await.unwrap();
    assert_eq!((state.offset, state.length), (0, 11));
    assert_eq!(
        client
            .upload_bytes(&id, 0, b"hello".to_vec())
            .await
            .unwrap(),
        5
    );
    assert_eq!(client.upload_state(&id).await.unwrap().offset, 5);

    client.terminate_upload(&id).await.unwrap();
    match client.upload_state(&id).await {
        Err(ClientError::Refused { status: 404, .. }) => {}
        other => panic!("expected not_found, got {other:?}"),
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_file_several_chunks_long_arrives_in_bounded_chunks() {
    let (harness, faulty, uploader) = start(|_| None).await;
    let bytes = bytes_of(300 * 1024 + 123);
    let source = MemorySource::new(bytes.clone());
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    let seen = Mutex::new(Vec::new());
    uploader
        .send(&id, &source, &|p| seen.lock().unwrap().push(p.sent))
        .await
        .unwrap();
    let patches = faulty.patches();
    assert_eq!(patches.len(), 5);
    assert!(patches.iter().all(|p| p.body <= CHUNK));
    assert_eq!(held(&harness, &id), bytes);
    let seen = seen.into_inner().unwrap();
    assert_eq!(seen.first(), Some(&0));
    assert_eq!(seen.last(), Some(&(bytes.len() as u64)));
    harness.stop().await;
}

#[tokio::test]
async fn a_fault_on_a_patch_is_followed_by_a_head_and_the_upload_completes() {
    for fault in [
        Fault::Lost,
        Fault::HalfThenLost,
        Fault::AllThenTimeout,
        Fault::Unavailable,
    ] {
        for faulted_patch in [1, 2] {
            let (harness, faulty, uploader) =
                start(move |n| (n == faulted_patch).then_some(fault)).await;
            let bytes = bytes_of(300 * 1024);
            let source = MemorySource::new(bytes.clone());
            let id = uploader
                .create(&source, &UploadMetadata::default())
                .await
                .unwrap();
            uploader.send(&id, &source, &no_progress).await.unwrap();
            assert_eq!(held(&harness, &id), bytes);
            let log = faulty.log();
            let faulted = log
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.method == HttpMethod::Patch)
                .nth(faulted_patch - 1)
                .unwrap()
                .0;
            assert_eq!(log[faulted + 1].method, HttpMethod::Head);
            harness.stop().await;
        }
    }
}

#[tokio::test]
async fn five_faults_in_a_row_give_up_and_a_second_send_resumes() {
    let (harness, faulty, uploader) = start(|n| (3..=7).contains(&n).then_some(Fault::Lost)).await;
    let bytes = bytes_of(300 * 1024);
    let source = MemorySource::new(bytes.clone());
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    match uploader.send(&id, &source, &no_progress).await {
        Err(UploadError::GaveUp(ClientError::Http(HttpError::ConnectionLost { .. }))) => {}
        other => panic!("expected GaveUp, got {other:?}"),
    }
    // Two accepted, then five tries.
    assert_eq!(faulty.patches().len(), 7);
    uploader.send(&id, &source, &no_progress).await.unwrap();
    let patches = faulty.patches();
    assert!(patches[7].offset.unwrap() > 0);
    assert_eq!(held(&harness, &id), bytes);
    harness.stop().await;
}

#[tokio::test]
async fn faults_between_accepted_chunks_do_not_give_up() {
    let (harness, faulty, uploader) = start(|n| (n % 2 == 1).then_some(Fault::Lost)).await;
    let bytes = bytes_of(1024 * 1024);
    let source = MemorySource::new(bytes.clone());
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    uploader.send(&id, &source, &no_progress).await.unwrap();
    assert!(faulty.patches().len() > 2 * 5);
    assert_eq!(held(&harness, &id), bytes);
    harness.stop().await;
}

#[tokio::test]
async fn a_terminated_upload_is_gone() {
    let (harness, _faulty, uploader) = start(|_| None).await;
    let source = MemorySource::new(bytes_of(100));
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    harness.owner().terminate_upload(&id).await.unwrap();
    assert_eq!(
        uploader.send(&id, &source, &no_progress).await,
        Err(UploadError::Gone)
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_length_beyond_the_free_space_ends_the_create_after_one_request() {
    let (harness, faulty, uploader) = start(|_| None).await;
    let source = MemorySource {
        bytes: Vec::new(),
        claimed: 1 << 62,
    };
    match uploader.create(&source, &UploadMetadata::default()).await {
        Err(UploadError::Ended(ClientError::Refused {
            status: 413,
            code: ErrorCode::UploadTooLarge,
            ..
        })) => {}
        other => panic!("expected 413, got {other:?}"),
    }
    assert_eq!(faulty.log().len(), 1);
    harness.stop().await;
}

#[tokio::test]
async fn a_source_shorter_than_its_length_is_a_source_error() {
    let (harness, _faulty, uploader) = start(|_| None).await;
    let source = MemorySource {
        bytes: bytes_of(100 * 1024),
        claimed: 200 * 1024,
    };
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    assert!(matches!(
        uploader.send(&id, &source, &no_progress).await,
        Err(UploadError::Source { .. })
    ));
    harness.stop().await;
}

#[tokio::test]
async fn a_named_file_is_uploaded_and_committed_with_its_name() {
    let harness = Harness::start().await;
    let client = harness.owner();
    let uploader = Uploader::with_settings(client.clone(), settings());
    let scratch = std::env::temp_dir().join(format!("hoard-uploads-test-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let path = scratch.join("café 1.jpg");
    let bytes = bytes_of(150 * 1024);
    std::fs::write(&path, &bytes).unwrap();

    let source = FileSource::open(&path).unwrap();
    let metadata = UploadMetadata {
        filename: source.file_name(),
        filetype: None,
    };
    let id = uploader.create(&source, &metadata).await.unwrap();
    uploader.send(&id, &source, &no_progress).await.unwrap();
    assert_eq!(held(&harness, &id), bytes);

    let committed = client
        .commit(CommitRequest {
            uploads: vec![id.to_string()],
            ..CommitRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(committed.outcome, CommitOutcome::Added);
    let item = client.item(committed.item.unwrap()).await.unwrap();
    assert_eq!(item.kind, Kind::Image);
    assert_eq!(
        item.pages[0].versions[0].file_name.as_deref(),
        Some("café 1.jpg")
    );
    std::fs::remove_dir_all(&scratch).unwrap();
    harness.stop().await;
}

#[tokio::test]
async fn head_failures_count_with_the_patch_failures_after_them() {
    let (harness, faulty, uploader) = start(|_| Some(Fault::Lost)).await;
    let source = MemorySource::new(bytes_of(300 * 1024));
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    faulty.fail_heads.store(4, Ordering::SeqCst);
    assert!(matches!(
        uploader.send(&id, &source, &no_progress).await,
        Err(UploadError::GaveUp(_))
    ));
    // Four lost HEADs, the fifth failure is the first PATCH.
    assert_eq!(faulty.patches().len(), 1);
    harness.stop().await;
}

#[tokio::test]
async fn a_send_that_ends_well_has_reported_the_length() {
    let length = 200 * 1024;
    let last_chunk_then_timeout = |n: usize| (n == 4).then_some(Fault::AllThenTimeout);
    let (harness, _faulty, uploader) = start(last_chunk_then_timeout).await;
    let source = MemorySource::new(bytes_of(length));
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    let seen = Mutex::new(Vec::new());
    uploader
        .send(&id, &source, &|p| seen.lock().unwrap().push(p.sent))
        .await
        .unwrap();
    assert_eq!(seen.into_inner().unwrap().last(), Some(&(length as u64)));
    harness.stop().await;
}

#[tokio::test]
async fn an_offset_past_the_length_is_unusable() {
    let (harness, faulty, uploader) = start(|_| None).await;
    let source = MemorySource::new(bytes_of(100));
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    faulty.lie_head.store(true, Ordering::SeqCst);
    assert!(matches!(
        uploader.send(&id, &source, &no_progress).await,
        Err(UploadError::Ended(ClientError::Protocol { .. }))
    ));
    harness.stop().await;
}

#[tokio::test]
async fn a_chunk_of_nothing_is_one_byte_and_the_file_still_arrives() {
    let harness = Harness::start().await;
    let odd = UploadSettings {
        chunk: 0,
        tries: 0,
        ..settings()
    };
    let uploader = Uploader::with_settings(harness.owner(), odd);
    let scratch = std::env::temp_dir().join(format!("hoard-chunk-zero-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let path = scratch.join("small.bin");
    let bytes = bytes_of(20);
    std::fs::write(&path, &bytes).unwrap();
    let source = FileSource::open(&path).unwrap();
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    uploader.send(&id, &source, &no_progress).await.unwrap();
    assert_eq!(held(&harness, &id), bytes);
    std::fs::remove_dir_all(&scratch).unwrap();
    harness.stop().await;
}

#[tokio::test]
async fn a_number_that_is_not_digits_only_is_a_protocol_error() {
    let (harness, faulty, _uploader) = start(|_| None).await;
    let id = UploadId::parse("0123456789abcdef0123456789abcdef").unwrap();
    for (offset, length) in [("+5", "100"), (" 5", "100"), ("5 ", "100"), ("5", "-1")] {
        faulty.answer_next(
            HttpMethod::Head,
            200,
            &[("upload-offset", offset), ("upload-length", length)],
        );
        assert!(
            matches!(
                faulty.client().upload_state(&id).await,
                Err(ClientError::Protocol { .. })
            ),
            "{offset:?} {length:?}"
        );
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_head_a_patch_and_a_create_answered_408_or_429_are_tried_again() {
    for status in [408, 429] {
        let (harness, faulty, uploader) =
            start(move |n| (n == 2).then_some(Fault::Status(status))).await;
        let bytes = bytes_of(200 * 1024);
        let source = MemorySource::new(bytes.clone());
        faulty.answer_next(HttpMethod::Post, status, &[]);
        let id = uploader
            .create(&source, &UploadMetadata::default())
            .await
            .unwrap();
        // The first HEAD is told to wait; the second PATCH too.
        faulty.answer_next(HttpMethod::Head, status, &[]);
        uploader.send(&id, &source, &no_progress).await.unwrap();
        assert_eq!(held(&harness, &id), bytes, "{status}");
        let log = faulty.log();
        let count = |method| log.iter().filter(|e| e.method == method).count();
        assert_eq!(count(HttpMethod::Post), 2, "{status}");
        assert!(count(HttpMethod::Head) >= 3, "{status}");
        harness.stop().await;
    }
}

#[tokio::test]
async fn five_lost_heads_give_up_after_waiting_between_them() {
    let (harness, faulty, uploader) = {
        let harness = Harness::start().await;
        let faulty = Faulty::new(&harness, |_| None);
        let slow = UploadSettings {
            first_wait: Duration::from_millis(10),
            longest_wait: Duration::from_millis(40),
            ..settings()
        };
        let uploader = Uploader::with_settings(faulty.client(), slow);
        (harness, faulty, uploader)
    };
    let source = MemorySource::new(bytes_of(100));
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    faulty.fail_heads.store(5, Ordering::SeqCst);
    let started = std::time::Instant::now();
    assert!(matches!(
        uploader.send(&id, &source, &no_progress).await,
        Err(UploadError::GaveUp(_))
    ));
    // Four waits of 10, 20, 40 and 40 ms, each at least 80 % of itself.
    assert!(started.elapsed() >= Duration::from_millis(88));
    assert!(faulty.patches().is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn a_patch_answered_gone_ends_the_send_as_gone() {
    for status in [404, 410] {
        let (harness, _faulty, uploader) =
            start(move |n| (n == 1).then_some(Fault::Status(status))).await;
        let source = MemorySource::new(bytes_of(100));
        let id = uploader
            .create(&source, &UploadMetadata::default())
            .await
            .unwrap();
        assert_eq!(
            uploader.send(&id, &source, &no_progress).await,
            Err(UploadError::Gone),
            "{status}"
        );
        harness.stop().await;
    }
}

#[tokio::test]
async fn a_head_answered_upload_expired_ends_the_send_as_gone() {
    let (harness, faulty, uploader) = start(|_| None).await;
    let source = MemorySource::new(bytes_of(100));
    let id = uploader
        .create(&source, &UploadMetadata::default())
        .await
        .unwrap();
    let body = br#"{"code":"upload_expired","message":"expired"}"#.to_vec();
    faulty.answer_next_with(HttpMethod::Head, 410, &[], body);
    assert_eq!(
        uploader.send(&id, &source, &no_progress).await,
        Err(UploadError::Gone)
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_patch_that_reaches_the_server_late_is_followed_by_a_head_and_the_upload_completes() {
    // The first PATCH is given up on and reaches the server later; the second, for the
    // same bytes, is held until the first has landed, and meets 409 offset_mismatch.
    let (harness, faulty, uploader) = start(|n| match n {
        1 => Some(Fault::Late),
        2 => Some(Fault::Held),
        _ => None,
    })
    .await;
    let bytes = bytes_of(200 * 1024);
    let source = Arc::new(MemorySource::new(bytes.clone()));
    let id = uploader
        .create(&*source, &UploadMetadata::default())
        .await
        .unwrap();
    let sending = {
        let (source, id) = (source.clone(), id.clone());
        tokio::spawn(async move { uploader.send(&id, &*source, &no_progress).await })
    };
    // The second PATCH is held: the HEAD after the first one's time limit is behind it.
    faulty.held.reached(1).await;
    faulty.late.release();
    faulty.delivered.acquire().await.unwrap().forget();
    faulty.held.release();
    sending.await.unwrap().unwrap();
    assert_eq!(held(&harness, &id), bytes);
    let methods_and_offsets: Vec<_> = faulty
        .log()
        .into_iter()
        .skip(1) // the create
        .map(|e| (e.method, e.offset))
        .collect();
    let chunk = CHUNK as u64;
    assert_eq!(
        &methods_and_offsets[..5],
        [
            (HttpMethod::Head, None),
            (HttpMethod::Patch, Some(0)),
            (HttpMethod::Head, None),
            (HttpMethod::Patch, Some(0)),
            (HttpMethod::Head, None),
        ]
    );
    assert!(
        methods_and_offsets[5..]
            .iter()
            .all(|(_, offset)| offset.is_none_or(|o| o >= chunk))
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_file_rewritten_at_the_same_length_while_it_uploads_ends_the_send_as_source() {
    let (harness, faulty, uploader) = start(|n| (n == 1).then_some(Fault::Held)).await;
    let scratch = std::env::temp_dir().join(format!("hoard-rewrite-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let path = scratch.join("a.bin");
    std::fs::write(&path, bytes_of(200 * 1024)).unwrap();
    let source = Arc::new(FileSource::open(&path).unwrap());
    let id = uploader
        .create(&*source, &UploadMetadata::default())
        .await
        .unwrap();
    let sending = {
        let (source, id) = (source.clone(), id.clone());
        tokio::spawn(async move { uploader.send(&id, &*source, &no_progress).await })
    };
    // The first chunk is read and held at its PATCH: rewrite the file before the second
    // is read.
    faulty.held.reached(1).await;
    std::fs::write(&path, vec![9u8; 200 * 1024]).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .unwrap();
    drop(file);
    faulty.held.release();
    assert!(matches!(
        sending.await.unwrap(),
        Err(UploadError::Source { .. })
    ));
    std::fs::remove_dir_all(&scratch).unwrap();
    harness.stop().await;
}
