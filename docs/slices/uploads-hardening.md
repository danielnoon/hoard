# Slice: uploads-hardening

- Track: backlog-core, Backlog
- Design areas: [core.md](../design/core.md) ("What lives in the core": the tus client;
  "Bindings": `uploads()`)
- Issues taken: #113, #114, #115, #116, #128, #129. (#179, also on the roadmap line, was
  closed before this slice: its unreachable 5xx branch is gone from
  `upload_queue/records.rs` and the `core_version` comment went with #158's work.)
- Model: medium. The hardest decision left is how a test holds a PATCH so it lands
  after the client's time limit (step 6), which follows the request gate pattern of
  `http/testing/gate.rs`; everything else is settled below.

## Goal

The core's uploader and upload list cope with odd settings, odd answers (a `+5`
header, a 408, a 429, a commit's `upload_expired`) and odd files (one rewritten during
its upload, a FIFO, a folder read that fails), leave no partial upload behind when a
row is forgotten, and have the fault tests #113 lists; `hoard-dev` prints upload
progress at most once a second.

## Acceptance checks

Each is a named test passing in CI unless it says otherwise.

- [ ] #114 settings: `UploadSettings` with `chunk: 0` and `tries: 0` sends a file
  whole (unit test in `uploads/tests.rs`: the clamped settings have `chunk >= 1`,
  `tries >= 1`, waits within 10 ms..1 h and `longest_wait >= first_wait`), and an
  integration test in `tests/uploads.rs` sends a small file with `chunk: 0` to the end.
- [ ] #114 numbers: `Upload-Offset: +5`, ` 5` and `5 ` and `Upload-Length: -1` are
  `ClientError::Protocol` (unit test of `header_number` in `api/`; a server that
  answered with them through the memory `HttpClient` gives `Protocol`).
- [ ] #114 408/429: a PATCH, a HEAD and a create answered 408 or 429 are retried after
  a wait and the upload completes (`tests/uploads.rs`, through the fault tap); a commit
  answered 408 or 429 is `Failed { NoAnswer, can_retry: true }` and is not marked as a
  commit that may have arrived (unit test in `upload_queue/records.rs`).
- [ ] #115: a file rewritten at the same length while it uploads ends the send as
  `UploadError::Source` (integration test: write the file between two chunks, the tap's
  gate holding the second PATCH; the modification time is set to a different value with
  `File::set_modified`, so the test does not depend on the clock's resolution). In the
  upload list, that row is `Failed { Unreadable, can_retry: true }`, its upload is
  deleted (the server's HEAD for it is 404), and Try Again uploads the file afresh,
  so the item holds only the new bytes (`tests/upload_queue.rs`).
- [ ] #116: `hoard-dev upload` and `add` print at most one progress line a second for a
  file, plus the last at 100 % (unit test of the throttle, with time passed in, not
  read from a clock; no sleep).
- [ ] #128 `forget_finished`: a failed row that holds an upload (the send gave up)
  has it deleted when forgotten: the server's HEAD for it is 404 after
  `forget_finished` (`tests/upload_queue.rs`).
- [ ] #128 commit `upload_expired`: a commit answered `410 upload_expired` is handled as
  `404 not_found` is now: after a lost commit the row uploads again; otherwise it is
  `Failed { Interrupted, can_retry: true }` with its upload dropped, and Try Again
  makes a new upload (unit test of `upload_not_found`, and a `tests/upload_queue.rs`
  case through the tap).
- [ ] #129 odd files: a path given on its own that is neither a file nor a folder is a
  row `Failed { Unreadable, can_retry: false }` and is never opened. Unit test in
  `walk.rs`, `#[cfg(unix)]`, on a Unix socket made with
  `std::os::unix::net::UnixListener::bind` in a temporary folder (the same branch a
  FIFO takes; `hoard-core` has no `libc` and gains no dependency for this).
- [ ] #129 failed read: when the blocking folder read cannot run, each path of the add
  is a row `Failed { Unreadable, can_retry: false }` named by its file name (unit test
  of the function that builds those rows).
- [ ] #129 `FileSource::open` runs on a blocking thread in the upload list (code read;
  the review checks it).
- [ ] #113 fault tests in `tests/uploads.rs`: a fault on the first PATCH; HEAD failures
  count as tries and are waited for (five in a row give up); a PATCH answered 404 and
  one answered 410 end as `Gone`; a HEAD answered `410 upload_expired` ends as `Gone`;
  a PATCH that the client gave up on (time limit) but that reaches the server late, so
  the next PATCH meets `409 offset_mismatch`, is followed by a HEAD and the upload
  completes with the server holding exactly the source's bytes.
- [ ] `docs/design/core.md` says all of the above (written with this plan; the
  implementer corrects it if the code ends up differing).
- [ ] `cargo test -p hoard-core --test uploads --test upload_queue`, the unit tests of
  `uploads`, `upload_queue` and `api`, and `cargo test -p hoard-dev` pass locally; the
  track's CI run on the slice's last commit is green.

## Out of scope

- A test of a refusal that arrives with a missed-events `reset` (#281): needs the test
  tap to inject a chunk into the stream body; stays its own issue.
- The core-wide `ApiClient` treating 408 and 429 as anything other than refusals: only
  the uploader and the upload list's commit handling change here.
- Resuming the upload list after the app quits; a progress bar in `hoard-dev`.

## Plan

1. **Settings** (`crates/hoard-core/src/uploads/mod.rs`). Add
   `pub(crate) fn clamped(self) -> UploadSettings`, following `EventSettings::clamped`
   in `events/mod.rs` (same constants: shortest first wait 10 ms, longest wait 1 h;
   move them to `crate::backoff` and use them from both): `chunk.max(1)`,
   `tries.max(1)`, `first_wait` clamped, `longest_wait` clamped to `first_wait..=1 h`.
   `Uploader::with_settings` stores `settings.clamped()`. The existing tests' 1 ms first
   wait becomes 10 ms; that is fine.
2. **Header numbers** (`crates/hoard-core/src/api/calls.rs`, `header_number`): digits
   only, no trimming, as the server's `api::tus::number` (`hoard-server/src/api/tus.rs`):
   empty or any non-digit byte is `Protocol`. Unit test beside it.
3. **408 and 429** (`uploads::classify`): `ClientError::Refused { status: 408 | 429, .. }`
   is `Failure::Passing`. In `upload_queue/records.rs`, `failure_of_client` maps a
   `Refused` 408 or 429 to `(NoAnswer, true)`; `commit_may_have_arrived` stays as it is
   (a 408 or 429 did not make the item). Update the `classify` unit tests.
4. **A file that changes** (`uploads::FileSource`). `open` notes the length and
   `metadata.modified().ok()`; `read` opens the file, takes `file.metadata()` of the
   opened handle and, when its length or modification time differs from the noted
   ones, answers `io::Error::other("the file changed while it was uploaded")`, which
   `send` turns into `UploadError::Source`. In `upload_queue/mod.rs`, `process`: a send
   that ends with `UploadError::Source` deletes the row's upload, best effort, and drops
   it (`inner.keep_upload(id, None)`), so Try Again makes a new one; do the same when
   `FileSource::open` fails for a row that holds an upload. Run the delete as the cancel
   path does (a spawned task that outlives the row), not inline.
5. **`hoard-dev` progress** (`crates/hoard-dev/src/main.rs`, `send_file`): a small
   throttle type, `fn should_print(&mut self, now: Instant, sent: u64, length: u64) ->
   bool`, true for the first report, then when at least one second has passed since the
   last line, and always when `sent == length`; the closure calls it with
   `Instant::now()`. Unit-test the type with built `Instant`s. Fix the doc comments of
   `upload`, `add` and `fill` that describe the printing.
6. **#113 fault tests** (`crates/hoard-core/tests/uploads.rs`). Use and extend its
   fault-injecting `HttpClient` wrapper. For the late PATCH: the wrapper forwards the
   PATCH to the real server in a spawned task held at a gate
   (`hoard_core::http::testing::gate`'s pattern, or a `tokio::sync::Notify`/oneshot the
   test owns) and answers the uploader `HttpError::Timeout` at once; the uploader then
   HEADs (old offset) and sends the same chunk again, which the wrapper also holds; the
   test releases the first PATCH, waits for its answer, then releases the second, which
   meets `409 offset_mismatch`; the uploader HEADs and finishes. Assert the server holds
   exactly the source's bytes and the order of calls in the wrapper's log. No fixed
   waits (`docs/design/tooling.md`, "Tests and time"). Check whether
   `head_failures_count_with_the_patch_failures_after_them` already covers "HEAD
   failures count as tries"; add only what it lacks.
7. **Upload list** (`crates/hoard-core/src/upload_queue/`):
   - `forget_finished`: before removing the rows, collect each removed failed row's
     upload id and client and delete each upload, best effort, in a spawned task (the
     cancel path's pattern).
   - `records::upload_not_found` also matches `Refused { status: 410, code:
     ErrorCode::UploadExpired, .. }`; rename it to `upload_is_gone` and fix its callers.
   - `walk::walk`, a path given on its own: `is_dir` → folder, `is_file` → file, any
     other type → `unreadable(path)`. Check that the folder branch already skips such
     entries.
   - `adding`: when `spawn_blocking` fails, build `Walked` with one unreadable entry per
     path (a `walk::unreadable_all(&paths)` that the unit test calls), not
     `unwrap_or_default`.
   - `process`: call `FileSource::open` inside `tokio::task::spawn_blocking`; a join
     error is an unreadable failure as an open error is.
8. **Design**: `docs/design/core.md` was updated with this plan; correct it where the
   code ends up differing, and add nothing it does not build.

## Decisions made here

- A 408 or 429 is a failure that may pass in the uploader's send and create; a commit
  answered 408 or 429 is `NoAnswer` and can be retried (owner, 2026-12-18; core.md).
- A file whose length or modification time changes during its upload ends the send as
  `Source`, and the upload list deletes that row's upload so Try Again starts afresh
  (owner, 2026-12-18, over holding one open handle; core.md).
- `hoard-dev upload` and `add` print progress at most once a second, plus the last line
  (owner, 2026-12-18, over overwriting one line; core.md).
- A FIFO, socket or device given on its own is an `Unreadable` row that cannot be
  retried (owner, 2026-12-18, over passing it over; core.md).
- Not asked, following existing patterns: settings are clamped as `EventSettings` are;
  header numbers are digits only as the server reads them; a commit's `upload_expired`
  is handled as its `not_found` (#128's own suggestion).

## State

Approved by the owner, 2026-12-18.

- Built in 9bbdf1d4..186b2ad6; the implementer reported every check passing locally.
- Detour (in the way and small; the owner's choice, 2026-12-18, relayed by the
  dispatcher): fix issue #283, the flaky `a_read_that_fails_after_a_refusal_is_owed_until_the_next_update_of_any_kind`
  in `tests/upload_queue.rs`, which has turned `main` red. It failed here too, once,
  at the `fail_reads == 0` assertion (filed as #288, closed as its duplicate). The
  test's two checks after the refusal (`fail_reads == 0`, and the row still
  `Processing`) assume no other update reaches the waiter between the refusal's failed
  read and the next `announce`; any stream update (a `job` event, a connection change)
  makes the owed read early. Acceptance: the test waits for the state it checks, as
  `docs/design/tooling.md` "Tests and time" says, still shows that a read failing
  after a refusal is owed and made at a later update, and passes 30 runs in a row
  under `cargo test -j 2 -p hoard-core --test upload_queue` (the whole file, so it runs
  beside the others). Closes #283. Built by the implementer: all plan steps 1-7 and their
tests (unit tests in `uploads/tests.rs`, `api/calls.rs`, `upload_queue/{records,walk}.rs`,
`hoard-dev` throttle; integration tests in `tests/uploads.rs` and `tests/upload_queue.rs`);
`core.md` already matched the code. Local tests and clippy of `hoard-core` and `hoard-dev`
pass; CI not yet run.

- Review (large model, one pass) done. Findings to fix, below; nothing outside the plan,
  no defect in 2e3b2d49's upload-list fixes. `hoard-dev upload --resume` resuming over a
  changed file is dropped: the developer client keeps no record of the file an upload
  was made from, and `--resume` is the developer's explicit choice.
- Not verified: the review fixes and the #283 fix are not reviewed again.

## Next step

The implementer makes these fixes, test-first, then reports:

1. **Try Again over a changed file** (`upload_queue/mod.rs`, `process`): a row that
   gave up holds its upload, the user edits the file at the same length, Try Again
   resumes and mixes old and new bytes. Note the source's `(length, modified)` on the
   `Row` when its upload is made; in `process`, when the row already holds an upload
   and the freshly opened `FileSource`'s noted pair differs, `drop_upload` it and make
   a new one. `FileSource` gains a way to give its noted pair (e.g. `pub fn
   fingerprint(&self) -> (u64, Option<SystemTime>)`). Test in `tests/upload_queue.rs`:
   give up mid-send, rewrite at the same length with `set_modified`, Try Again: the old
   upload is gone (HEAD 404) and the item holds only the new bytes.
2. **A write during the last chunk's read** (`uploads/mod.rs`, `FileSource::read`):
   check `file.metadata()` again after `read_to_end` as well as before, so a torn last
   chunk is caught. Unit test if it can be made deterministic; otherwise say so.
3. **`forget_finished`** deletes the upload only of rows that are `Failed`, as its doc
   and core.md say, not of any finished row that holds one.
4. **Missing test**: Try Again of a row holding an upload whose file was deleted: the row
   is `Failed { Unreadable, can_retry: false }` and its upload is gone (HEAD 404).
5. **Test name**: `a_request_told_to_wait_is_tried_again_after_a_wait` shows the retry,
   not the wait (the unit test of `classify` shows that); rename it to say what it
   shows.
6. **#283 detour** (see State): make the flaky test wait for the state it checks.
