# Slice: core-uploads

- Track: core-uploads, milestone M1
- Design areas: [core.md](../design/core.md) (the API client, the tus client, the HTTP
  trait), [server.md](../design/server.md#uploads) (the tus endpoints, the commit),
  [decision 0004](../decisions/0004-tus-uploads.md)
- Model: medium. The hardest decision left to the implementer is the shape of the
  retry loop (when a try counts as failed, when the count resets, when to ask the
  server for its offset); the rules are settled below, so it follows the plan.

## Goal

The core's tus client sends a file to the server in bounded chunks, resumes an upload
that was interrupted from the offset the server holds, and the developer client
uploads and commits files with it, every tus operation having its call in the core.

## Acceptance checks

- [x] `api::NOT_HERE` is empty and `tests/operations_cover_the_api.rs` passes: the five
  tus operations (`upload_options`, `create_upload`, `upload_state`, `upload_bytes`,
  `terminate_upload`) are in `api::OPERATIONS`, each an `ApiClient` method.
- [x] `HttpMethod::Options` exists; the contract case `every_method_arrives` sends it and
  passes against `MemoryHttpClient` and `ReqwestHttpClient` (`cargo xtask check`), and
  against the OkHttp client in the Android host-JVM tests the check runs.
- [x] Against a real server (`tests/uploads.rs`), a file several chunks long is uploaded
  with every PATCH body at most the chunk size, and the bytes in the server's upload
  file equal the source's.
- [x] The same, with a fault injected on a PATCH in each of four ways (lost before
  sending, half the body delivered then lost, all delivered then a time limit, a 503
  answered), completes with equal bytes, and the request after the fault is a HEAD.
- [x] Five faults in a row end the send with `UploadError::GaveUp` after exactly five
  tries; a second `send` of the same upload completes, its first PATCH carrying an
  `Upload-Offset` above 0.
- [x] Faults that alternate with accepted chunks, more than five in all, do not give up.
- [x] A terminated upload's `send` ends with `UploadError::Gone`; a length larger than
  the disk's free space ends `create` with `UploadError::Ended` (413
  `upload_too_large`) after one request; a source shorter than its stated length ends
  with `UploadError::Source`.
- [x] A file named `café 1.jpg`, uploaded and committed, gives an item whose file name
  is `café 1.jpg` and whose kind is image (the metadata's base64 round-trips).
- [x] `hoard-dev upload-options`, `upload`, `upload-state`, `upload-cancel` and `add`
  parse as specified (unit tests in `main.rs`, as `commit_takes_uploads_tags_and_collections`).
- [x] `docs/design/core.md` describes the tus calls and the uploader as built.
- [x] `cargo xtask check` passes.

## Out of scope

- The upload list: several files at once, folders, cancel all, per-file states, a
  commit after each upload, the finished-batch event, anything exported through UniFFI
  (an `UploadSource` Kotlin implements included): `vm-upload-queue`.
- Deleting the server's partial upload when an upload is cancelled: the core offers
  `terminate_upload`; whether to call it is `vm-upload-queue`'s. A dropped `send`
  leaves the upload, which the server deletes 24 hours after its last bytes.
- A commit that may have reached the server before the connection failed:
  `vm-upload-queue` (retrying it blindly would answer `not_found`).
- Resuming after the process ends: never ([interaction.md](../design/interaction.md#the-upload-list-gnome-m2)).
- An adaptive chunk size, checksums, concatenation: not offered by the server; an
  adaptive size becomes an issue if 4 MiB proves wrong on a slow link.
- Asking `OPTIONS` before each upload: the uploader does not; a server that does not
  speak tus 1.0.0 answers 412 `unsupported_version`, which ends the upload.
- Guessing a media type for `filetype`: the server's kind falls back on the file name's
  extension and the probe corrects it; the developer client sends no `filetype`.
- Sharing the tus header helpers with the server's `api::tus`: the core writes its own
  small base64 encoder, so this track does not touch server code that
  `serving-and-purge` is working beside.

## Plan

Follow the existing patterns: calls in `crates/hoard-core/src/api/calls.rs` beside the
others, a new module laid out as `events` is (`mod.rs` and `tests.rs`), integration
tests against a real server through `tests/support/mod.rs`'s `Harness`, and a
developer client command per call in `crates/hoard-dev/src/main.rs`.

1. **The HTTP trait gains OPTIONS.** Add `HttpMethod::Options` (`"OPTIONS"`) in
   `crates/hoard-core/src/http/mod.rs`, map it in `reqwest_client.rs`
   (`reqwest::Method::OPTIONS`), add `(HttpMethod::Options, false)` to
   `every_method_arrives` in `http/testing/cases.rs`. Kotlin's `OkHttpHttpClient` uses
   `method.name`, so it needs no change; confirm the Android host-JVM tests in the check
   still pass. Update the method list in core.md's HTTP trait listing.

2. **The tus calls** (`api/calls.rs`, types in a new `crates/hoard-core/src/uploads/`):
   every request carries `Tus-Resumable: 1.0.0`; a 2xx missing a header it needs, or one
   that does not parse, is `ClientError::Protocol`; any other status is read as today
   (`ApiClient::refusal`). `ApiClient::request` today adds `content-type:
   application/json` for any body: give the PATCH its own content type,
   `application/offset+octet-stream`, without changing the other calls.

   ```rust
   // hoard_core::uploads
   /// An upload's id on the server: 32 lowercase hex characters.
   #[derive(Debug, Clone, PartialEq, Eq, Hash)]
   pub struct UploadId(String);
   impl UploadId {
       /// `None` unless 32 lowercase hex characters.
       pub fn parse(text: &str) -> Option<UploadId>;
       pub fn as_str(&self) -> &str;
   }
   impl fmt::Display for UploadId;

   /// What the server's `OPTIONS` says it speaks.
   pub struct TusOptions { pub resumable: String, pub versions: Vec<String>, pub extensions: Vec<String> }
   /// The `Upload-Metadata` the core sends: `filename` and `filetype`, each base64 of
   /// its UTF-8, left out when `None`; no header when both are.
   #[derive(Debug, Clone, Default, PartialEq, Eq)]
   pub struct UploadMetadata { pub filename: Option<String>, pub filetype: Option<String> }
   /// What the server holds of an upload.
   #[derive(Debug, Clone, Copy, PartialEq, Eq)]
   pub struct UploadState { pub offset: u64, pub length: u64 }

   // impl ApiClient, in calls.rs
   pub async fn upload_options(&self) -> Result<TusOptions, ClientError>;              // OPTIONS /api/uploads, 204
   pub async fn create_upload(&self, length: u64, metadata: &UploadMetadata)
       -> Result<UploadId, ClientError>;                                               // POST, 201, id from `Location`'s last segment
   pub async fn upload_state(&self, id: &UploadId) -> Result<UploadState, ClientError>; // HEAD, 200
   pub async fn upload_bytes(&self, id: &UploadId, offset: u64, bytes: Vec<u8>)
       -> Result<u64, ClientError>;                                                    // PATCH, 204, the new `Upload-Offset`
   pub async fn terminate_upload(&self, id: &UploadId) -> Result<(), ClientError>;     // DELETE, 204
   ```

   Move the five names from `NOT_HERE` to `OPERATIONS`; keep `NOT_HERE` as an empty
   slice with its doc comment. The base64 encoder (standard alphabet, padded) is a
   private function in `uploads`, unit-tested on RFC 4648's vectors.

3. **The uploader** (`hoard_core::uploads`):

   ```rust
   /// Where an upload's bytes come from.
   #[async_trait::async_trait]
   pub trait UploadSource: Send + Sync {
       /// The length the upload is made for.
       fn length(&self) -> u64;
       /// Up to `max` bytes from `offset`; fewer only at the end of the source.
       async fn read(&self, offset: u64, max: usize) -> std::io::Result<Vec<u8>>;
   }
   /// A file on disk; its length is read when it is opened. Reads run on
   /// `tokio::task::spawn_blocking` with `std::fs` (open, seek, read until `max` or the end).
   pub struct FileSource { /* path, length */ }
   impl FileSource {
       pub fn open(path: impl Into<PathBuf>) -> std::io::Result<FileSource>;
       /// The file's name, for `UploadMetadata::filename`.
       pub fn file_name(&self) -> Option<String>;
   }

   pub struct UploadSettings { pub chunk: usize, pub first_wait: Duration, pub longest_wait: Duration, pub tries: u32 }
   impl Default for UploadSettings // 4 MiB, 1 s, 30 s, 5

   #[derive(Debug, Clone, Copy, PartialEq, Eq)]
   pub struct Progress { pub sent: u64, pub length: u64 }

   #[derive(Debug, Clone, PartialEq, Eq)]
   pub enum UploadError {
       /// The source could not be read, or is not the length the upload was made for.
       Source { detail: String },
       /// The server no longer has the upload (`not_found` or `upload_expired`): a new
       /// one is needed.
       Gone,
       /// `tries` failures in a row of a kind that may pass; the last one. Sending the
       /// same upload again may succeed.
       GaveUp(ClientError),
       /// A failure trying again does not change, or an unusable answer.
       Ended(ClientError),
   }

   pub struct Uploader { /* ApiClient, UploadSettings */ }
   impl Uploader {
       pub fn new(client: ApiClient) -> Uploader;
       pub fn with_settings(client: ApiClient, settings: UploadSettings) -> Uploader;
       /// Makes the upload for `source.length()` bytes.
       pub async fn create(&self, source: &dyn UploadSource, metadata: &UploadMetadata)
           -> Result<UploadId, UploadError>;
       /// Sends what the server does not have yet, until its offset is the length.
       /// Starts by asking the server's offset, so it both starts and resumes.
       pub async fn send(&self, id: &UploadId, source: &dyn UploadSource,
           progress: &(dyn Fn(Progress) + Send + Sync)) -> Result<(), UploadError>;
   }
   ```

   The rules of `send`, which core.md records:
   - Start with `upload_state`. A server length other than `source.length()` is
     `Source`. Report `Progress` with the server's offset, then after each accepted
     PATCH with the new offset.
   - Each PATCH carries at most `settings.chunk` bytes, read from the source at the
     server's offset. A read that returns fewer bytes than the chunk before the length
     is reached, or none, is `Source`; so is a read error.
   - **A failure that may pass**: `ClientError::Http` of `Connect`, `Timeout`,
     `ConnectionLost` or `Cancelled`; a `Refused` with a 5xx status; `Refused` 409
     `offset_mismatch`. After one, wait (first `first_wait`, doubling to at most
     `longest_wait`, each within ±20 %), then ask `upload_state` and continue from its
     offset. The `upload_state` is itself a try: its failure that may pass counts and
     waits the same way.
   - **The count**: failures that may pass, in a row. It resets to zero whenever the
     server's offset is found larger than at the last reset (an accepted PATCH, or a
     HEAD after a fault that shows bytes arrived). Reaching `tries` ends with
     `GaveUp(the last error)`.
   - `Refused` 404 (`not_found`) or 410 (`upload_expired`) from HEAD or PATCH is `Gone`.
     Any other `Refused`, `Protocol`, `Internal`, `Http(Unexpected)` or `Http(Protocol)`
     is `Ended` at once.
   - `create` retries with the same rules (an extra upload a lost answer leaves behind
     expires on the server); its `Refused` is `Ended`.
   - Dropping the future stops at once; nothing is cleaned up on the server.
   - The ±20 % wait is the event stream's: move `Jitter` out of `events/mod.rs` into a
     `pub(crate)` module `crate::backoff` that both use, with no change to the events'
     behaviour.

4. **Tests** (`crates/hoard-core/tests/uploads.rs`, a real server via `Harness`, the
   owner's client over the local socket, `UploadSettings { chunk: 64 * 1024,
   first_wait: 1 ms, longest_wait: 4 ms, tries: 5 }`, sources of about 300 KiB made
   in memory by an `UploadSource` the test defines, and `FileSource` on a scratch file
   for one case). Faults come from an `HttpClient` wrapper in the test that forwards to
   the real client and logs each request's method, `Upload-Offset` and body length,
   with a script of what to do to the n-th PATCH: fail with `ConnectionLost` without
   forwarding; forward the first half of the body, then fail with `ConnectionLost`;
   forward it all, then fail with `Timeout`; answer 503 itself. Compare the uploaded
   bytes with `harness.state.uploads.path(&id)` (make it reachable if it is not). The
   cases are the acceptance checks above, plus each call's own success (options say
   `1.0.0` and `creation,termination,expiration`; state after create is `0`/length;
   terminate then state is `not_found`).

5. **The developer client** (`crates/hoard-dev/src/main.rs`):
   - `upload-options`: prints the version and extensions.
   - `upload <file> [--resume <id>]`: makes the upload (unless resuming), sends it with
     `Uploader`, writing progress to stderr, and prints the id on stdout.
   - `upload-state <id>`: prints the offset and length.
   - `upload-cancel <id>`: terminates the upload.
   - `add <file>... [--tag <name or id>]... [--collection <id>]... [--time-zone <name>]`:
     uploads each file and commits it as its own item with the options, printing each
     answer as `commit` does. The first failure stops it with its error.
   Parse tests for each, as `commit_takes_uploads_tags_and_collections`.

6. **Documents**: core.md's API-client bullet (the tus uploads are no longer "a later
   slice"; `commit`'s "the upload itself waits for core-uploads" goes), the tus-client
   bullet (the calls, the uploader and its rules), the HTTP trait's method list.

## Decisions made here

- Each PATCH carries at most 4 MiB, under the core's usual 30-second limit (owner,
  2026-12-09). Written into [core.md](../design/core.md#what-lives-in-the-core).
- A failure that may pass is retried after asking the server's offset, waiting 1 s
  doubling to 30 s (±20 %), giving up after 5 in a row; a try that moved the offset
  resets the count; a later send resumes from the server's offset (owner, 2026-12-09).
  Written into [core.md](../design/core.md#what-lives-in-the-core).
- The HTTP trait gains `OPTIONS`, so the core calls `upload_options` like every other
  operation, though the uploader does not use it (owner, 2026-12-09, over leaving it
  uncalled). Written into [core.md](../design/core.md#the-http-trait).

## State

Approved by the owner, 2026-12-09. Built: all six steps; `cargo xtask check` passes.

finish-slice (orchestrator, 2026-12-09):
- Step 1, acceptance checks: all ticked. Shown by the orchestrator's own `cargo xtask
  check` run: `tests/uploads.rs` 9 passed, `operations_cover_the_api` 2 passed,
  `every_method_arrives` passed for memory and reqwest, the hoard-dev parse tests passed.
  The Kotlin case was UP-TO-DATE in that run; its report
  (`android/app/build/test-results/testHttpTestingUnitTest/`) shows
  `passes[every_method_arrives]` at 19:57, after OPTIONS landed in dc21b15 (19:53).
- Step 2, check: passed (exit 0).
- Step 3, scope: every changed file is named by the plan. The implementer's departures
  are accepted: `Gone` decided by status (a HEAD's error has no body); `create`
  retries a 5xx and ends on 404/410; progress after the first HEAD and each accepted
  PATCH; an accepted PATCH whose offset does not advance, or passes the length, is
  `Ended(Protocol)`.
- Step 4, documents: core.md compared with the code and matches.
- For "Not verified": `hoard-dev` was not run by hand; 4 MiB chunks on a slow link
  were not exercised (the tests use 64 KiB).
- Step 5, review (Opus): six defects, sent to the implementer (below); six
  suggestions filed as issues at close-out. The fixes are not reviewed again: "Not
  verified".

## Next step

The implementer fixes these review defects, each with a test where one can show it, in
`crates/hoard-core/src/uploads/mod.rs`, `crates/hoard-core/tests/uploads.rs`,
`crates/hoard-dev/src/main.rs` and `docs/design/core.md`, then runs `cargo xtask check`:

1. **The first HEAD resets the count.** In `send`, the first successful `upload_state`
   sets `high` without calling `retries.reset()`; only an offset larger than a `high`
   already known resets it. Test: HEAD failing 4 times, then succeeding at offset 0,
   then PATCH failing: `GaveUp` after the 5th failure in a row in all (HEAD failures
   count), i.e. after one failing PATCH.
2. **Progress after a HEAD that shows bytes arrived.** Report `Progress` whenever a
   HEAD's offset is larger than the last offset reported (the first HEAD included), so
   a send that ends `Ok` has always reported `sent == length`. Test: the last PATCH
   delivered then a time limit; the last progress seen is the length.
3. **A HEAD's offset above its length** is `Ended(ClientError::Protocol)`, as the PATCH
   path already is. A unit test, or a fault wrapper answering such a HEAD.
4. **`hoard-dev upload` loses the id when the send fails.** Print the id (to stderr,
   with the file's path) as soon as `create` answers, so `--resume <id>` is usable after
   a failure; the same in `add`. stdout keeps the id alone on success for `upload`.
5. **`hoard-dev add` prints each answer as it is committed**, before the next file, so
   the items already committed are shown when a later file fails.
6. **core.md and the code disagree:** the API-client bullet's "none is retried" says
   the `ApiClient` retries nothing and the `Uploader` retries as below; `Gone` is
   "404 or 410 from `send`", and `create` ends on them (`Ended`); the failures that may
   pass include `HttpError::Cancelled`.

Then return with a report. The orchestrator closes the slice.
