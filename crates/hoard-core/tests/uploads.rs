//! The tus calls and the `Uploader` against a real `hoard-server`, as the owner over the
//! local socket, with faults injected by a wrapper around the real client.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{CommitOutcome, CommitRequest, ErrorCode, Kind};
use hoard_core::api::{ApiClient, ClientError};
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
    inner: ReqwestHttpClient,
    log: Mutex<Vec<Logged>>,
    patches: AtomicUsize,
    /// The next this many HEADs are lost before sending.
    fail_heads: AtomicUsize,
    /// HEADs answer an offset past the length.
    lie_head: std::sync::atomic::AtomicBool,
    script: Box<dyn Fn(usize) -> Option<Fault> + Send + Sync>,
}

impl Faulty {
    fn new(
        harness: &Harness,
        script: impl Fn(usize) -> Option<Fault> + Send + Sync + 'static,
    ) -> Arc<Faulty> {
        Arc::new(Faulty {
            inner: ReqwestHttpClient::unix_socket(&harness.socket),
            log: Mutex::default(),
            patches: AtomicUsize::new(0),
            fail_heads: AtomicUsize::new(0),
            lie_head: Default::default(),
            script: Box::new(script),
        })
    }

    fn client(self: &Arc<Self>) -> ApiClient {
        ApiClient::local(self.clone())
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
            Some(Fault::Unavailable) => Ok(HttpResponse {
                head: HttpResponseHead {
                    status: 503,
                    headers: Vec::new(),
                },
                body: Vec::new(),
            }),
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
        let (harness, faulty, uploader) = start(move |n| (n == 2).then_some(fault)).await;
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
            .nth(1)
            .unwrap()
            .0;
        assert_eq!(log[faulted + 1].method, HttpMethod::Head);
        harness.stop().await;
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
