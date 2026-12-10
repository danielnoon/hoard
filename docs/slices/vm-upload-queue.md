# Slice: vm-upload-queue

- Track: core-uploads, milestone M1
- Design areas: [interaction.md](../design/interaction.md#the-upload-list-gnome-m2)
  (what the upload list holds), [gnome-screens.md](../design/gnome-screens.md#adding)
  (adding, progress, its "What this adds" row for `vm-upload-queue`),
  [core.md](../design/core.md) (view-models, listeners, the uploader)
- Model: medium. The hardest decision left to the implementer is ordering the worker's
  state changes against Cancel and Try Again arriving while a file is in flight; the
  rules are settled below, and there is one worker, so it follows the plan.

## Gate

This is a view-model slice under the roadmap's gate. It holds only what
[interaction.md](../design/interaction.md#the-upload-list-gnome-m2) gives the upload
list, and what [gnome-screens.md](../design/gnome-screens.md#what-this-adds-to-what-the-core-and-the-server-are-asked-for)
adds for `vm-upload-queue` (how many files a batch has before they are read, an
estimate of the time left). It keeps nothing on disk. It draws no screen and holds no
user-facing text.

## Goal

The core has the upload list: it takes files, folders and a pasted picture with their
collections, tags and time zone, uploads them one at a time with the core's uploader
and commits each, and gives the app each file's state, the batch's progress and time
left, cancel, try again and forget, an event when a batch finishes, and the regular
collections as a tree for Add With Options.

## Acceptance checks

All in `crates/hoard-core/tests/upload_queue.rs` against a real server (`Harness`), the
core made as `tests/shell.rs` makes the desktop's, unless named otherwise.

- [x] Adding two files and a folder (holding a hidden file, a hidden folder and a
  nested folder) gives rows in the order given, a folder's files by name, hidden ones
  left out; each ends `Added` with an item id that `GET /api/items/{id}` finds in the
  Inbox; `busy` is false at the end.
- [x] A file whose bytes the library already holds ends `AlreadyHeld` with the first
  item's id.
- [x] With `AddOptions` naming an existing tag by id, a new tag by name and a regular
  collection, the item carries both tags (the new one made) and is in the collection.
- [x] `add_image` of PNG bytes under the name the app gives ends `Added`, an item of
  kind image with that file name.
- [x] Cancelling a waiting row removes it and nothing of it is uploaded; cancelling a
  row while it uploads (its PATCHes held by a test `HttpClient` wrapper) removes it and
  the server no longer has its upload (`upload_state` answers 404); `cancel_all` does
  both to every unfinished row and leaves the finished ones.
- [x] PATCHes that always fail (a wrapper, short `UploadSettings`) end the row
  `Failed { NoAnswer, can_retry: true }`; after the wrapper lets them through,
  `retry` ends it `Added`, its first PATCH carrying an offset above 0.
- [x] A commit whose answer is lost (the wrapper forwards it, then answers
  `ConnectionLost`) fails the row; `retry` uploads again and ends `Added` with the item
  the lost commit made.
- [x] Two adds, the second while the first is still uploading, give one
  `on_batch_finished` counting both; an add after that gives a second one.
- [x] `forget_finished` removes the added, already-held and failed rows and keeps a
  waiting one.
- [x] `collection_tree` gives the regular collections of a nested tree depth-first in
  their manual order, each with its parent and path, and leaves the smart ones out. (A
  regular collection under a smart one was dropped from this check on 2026-12-09: the
  server refuses to make one.)
- [x] Adding with no active library is `AddError::NoLibrary`.
- [x] Unit tests: the time-left estimate from instants given to it (`None` before two
  seconds of sending or at no rate; the remaining bytes over the rate of the last ten
  seconds otherwise); the mapping of every `UploadError` and commit refusal to an
  `UploadFailure` and `can_retry`; every commit outcome to a row state.
- [x] The Kotlin bindings generate and the Android build compiles (the check).
- [x] core.md describes the upload list as built.
- [x] `cargo xtask check` passes.

## Out of scope

- Several files as the pages of one item: M3, with the viewer that pages.
- Files from Android (content URIs, a Kotlin `UploadSource`): Android adds nothing in
  M2.
- Resuming after the app quits: never. Warning before such a quit, the toast, the
  notification, "Adding 5 files" in Background Apps, the drop overlay's count, a row's
  thumbnail, and Show: the GNOME slices (`gnome-add`, `gnome-add-progress`), from the
  state and the event this slice gives.
- The pasted picture's name ("Pasted Image" and the time) is user-facing text: the app
  gives it from the strings catalog.
- What a switch of library does to the list: each row keeps the library it was added
  to and goes on. GNOME M2 shows only the bundled library.
- Cancelling a file being processed (its commit is in flight): the design gives it no
  Cancel.
- Following a new item's jobs (thumbnail made) from the event stream: the grid's
  business (`vm-library`), not the list's.

## Plan

Follow `shell` for the model's shape (a `uniffi::Object` the core makes once, a `Data`
behind a mutex counting its versions, a notifier task, `Listeners` with `notify` and
`notify_all`, records of its own in `records.rs`, errors as `uniffi::Error`), and
`tests/shell.rs` for the tests.

1. **The model** (`crates/hoard-core/src/upload_queue/`: `mod.rs`, `records.rs`,
   `walk.rs`, `estimate.rs`). `HoardCore::uploads() -> Arc<UploadQueue>`, the same each
   time, made with the core. Exported:

   ```rust
   #[uniffi::export(foreign)]
   pub trait UploadListener: Send + Sync {
       fn on_change(&self, state: UploadListState) -> Result<(), ListenerError>;
       /// Once per batch, when nothing is left waiting, uploading or being processed.
       fn on_batch_finished(&self, batch: BatchSummary) -> Result<(), ListenerError>;
   }

   impl UploadQueue {                      // #[uniffi::export]
       pub fn state(&self) -> UploadListState;
       pub fn watch(&self, listener: Arc<dyn UploadListener>) -> u64;
       pub fn unwatch(&self, id: u64);
       /// Paths of files and folders, in any mix; returns at once. Folders are read
       /// through on a blocking thread before their rows appear.
       pub fn add(&self, paths: Vec<String>, options: AddOptions) -> Result<(), AddError>;
       /// A pasted picture: its bytes, as PNG, under the name the app gives it.
       pub fn add_image(&self, name: String, png: Vec<u8>, options: AddOptions) -> Result<(), AddError>;
       pub fn cancel(&self, row: u64);
       pub fn cancel_all(&self);
       pub fn retry(&self, row: u64);
       pub fn forget_finished(&self);
       /// The active library's regular collections, read whole.
       pub async fn collection_tree(&self) -> Result<Vec<CollectionNode>, CollectionTreeError>;
   }
   // Rust only, for tests: pub fn set_upload_settings(&self, settings: UploadSettings);
   ```

   Records (`records.rs`, all `uniffi::Record`/`Enum`/`Error`):

   ```rust
   pub struct AddOptions {
       /// The regular collection shown, and those chosen in Add With Options.
       pub collections: Vec<i64>,
       pub tags: Vec<TagToAdd>,
       /// The client's IANA zone (GLib's identifier on GNOME), sent with each commit.
       pub time_zone: Option<String>,
   }
   pub enum TagToAdd { Existing { id: i64 }, New { name: String } }
   pub enum AddError { NoLibrary }

   pub struct UploadListState {
       pub rows: Vec<UploadRow>,
       pub batch: BatchProgress,
       /// Anything waiting, uploading or being processed; the app asks before a quit.
       pub busy: bool,
   }
   pub struct UploadRow { pub id: u64, pub name: String, pub size: u64, pub state: UploadRowState }
   pub enum UploadRowState {
       Waiting,
       Uploading { sent: u64 },
       Processing,
       Added { item: String },
       AlreadyHeld { item: Option<String> },   // None: an item the user cannot see
       Failed { reason: UploadFailure, can_retry: bool },
   }
   pub enum UploadFailure {
       Unreadable,        // UploadError::Source, or a path that cannot be read
       NoAnswer,          // GaveUp; a commit whose answer was lost
       Interrupted,       // Gone: the library no longer has the upload
       TooLarge,          // 413 upload_too_large
       NotAllowed,        // 403 (a new tag included)
       DeviceRevoked,     // 401
       Refused { status: u16, detail: String },
       Failed { detail: String },
   }
   pub struct BatchProgress {
       pub files: u32,      // rows of the batch, cancelled ones not counted
       pub finished: u32,   // added, already held or failed
       pub failed: u32,
       pub bytes: u64,      // their sizes
       pub sent: u64,       // a finished or failed row counts its size
       pub seconds_left: Option<u64>,
   }
   pub struct BatchSummary { pub added: u32, pub already_held: u32, pub failed: u32, pub cancelled: u32 }
   pub struct CollectionNode { pub id: i64, pub name: String, pub parent: Option<i64>, pub path: Vec<String> }
   pub enum CollectionTreeError { NoLibrary, NoAnswer, Failed { detail: String } }
   ```

2. **Rules.**
   - `add` takes the active library's client (`Shared::active()`), or `NoLibrary`
     (also when it has no token). Each row keeps its client, source and options.
   - **Folders** (`walk.rs`): read with `std::fs` on `spawn_blocking`; entries whose
     name starts with `.` are passed over; symlinked folders are not followed,
     symlinked files are; each folder's entries in byte order of their names, folders
     read through where they stand. A path that cannot be read (or one inside a folder)
     becomes a row `Failed { Unreadable, can_retry: false }` with its name and size 0.
     The paths of one `add` are walked in order, and their rows appended together.
   - **The worker**: one task, started when a row is first waiting, takes the first
     `Waiting` row, and ends when none is left. Per row: `Uploader::create` (metadata
     `filename` the row's name; `filetype` `image/png` for `add_image`, none for
     files) unless it has an upload already, `send` with `Uploading { sent }` from its
     progress, then `Processing` and `ApiClient::commit` with the row's upload, tags
     (`TagChoice::Id` or `Name`), collections and time zone.
   - **Outcomes**: `added` is `Added`; `existing` and `restored` are `AlreadyHeld`
     with the item; `hidden` is `AlreadyHeld { None }`; `unknown` is `Added` with its
     item, or `AlreadyHeld { None }` without one.
   - **Failures** (`UploadFailure`, `can_retry`): `Source` → `Unreadable`, true;
     `GaveUp` → `NoAnswer`, true; `Gone` → `Interrupted`, true (the upload id is
     dropped, so a retry makes a new one); a commit's `Http` error of a kind
     `classify` calls passing → `NoAnswer`, true, the row noting that its commit may
     have arrived; `Refused` 413 → `TooLarge`, false; 403 → `NotAllowed`, false; 401 →
     `DeviceRevoked`, false; another `Refused` → `Refused`, false (a commit's 5xx:
     true); anything else → `Failed`, true. Make `uploads::classify` `pub(crate)` for
     this.
   - **Retry** of a `Failed` row that can retry: `Waiting` again, at the end of the
     queue. It resumes its upload if it has one; a commit that answers `not_found`
     for its upload after a lost commit makes it upload again; a commit after a lost
     one that answers `existing` is `Added`.
   - **Cancel** of a `Waiting` row removes it; of an `Uploading` row aborts the
     worker's work on it, removes it, starts the next, and sends `terminate_upload`
     for its upload on a detached task, its failure ignored. Any other state: nothing.
     `cancel_all` cancels every waiting and uploading row. A cancelled row counts in
     `BatchSummary::cancelled` and leaves `BatchProgress`.
   - **`forget_finished`** removes `Added`, `AlreadyHeld` and `Failed` rows.
   - **Batch**: a row added or retried while nothing is busy starts a new batch
     (`BatchProgress` starts over); rows added while busy join it. When nothing is
     waiting, uploading or processing, `on_batch_finished` goes to every listener once
     (`notify_all`, on the notifier task, after the state that shows it), and the
     batch's figures stay until the next batch starts.
   - **Time left** (`estimate.rs`): the bytes sent, with the instant of each progress,
     over the last ten seconds give a rate; `seconds_left` is the batch's unsent
     bytes over it, rounded up; `None` until two seconds of sending were seen, and at
     a rate of zero. A pure type fed `Instant`s, unit-tested.
   - **`collection_tree`**: every page of the top level and of each collection's
     children (`ApiClient::collections`, `PAGE` 500, as `shell` reads them),
     depth-first in manual order; a smart collection is read through but left out;
     `path` is the names of the regular and smart ancestors from the top. Errors:
     `NoLibrary`; an `Http` error → `NoAnswer`; anything else → `Failed`.

3. **Tests**: the acceptance checks, in `tests/upload_queue.rs`, with a `HttpClient`
   wrapper like `tests/uploads.rs`'s (hold PATCHes on a gate, fail them, lose a
   commit's answer) under the desktop core, and `set_upload_settings` with 64 KiB
   chunks and 1 ms waits; unit tests beside `estimate.rs` and `records.rs`'s
   mappings. A listener records states and batch events through a channel.

4. **Documents**: core.md: the upload list under "Bindings" (as the shell is), the
   `uploads()` accessor, and the bullet "the upload list" under the view-models.
   interaction.md already holds the owner's answers.

## Decisions made here

- A batch is everything added while anything was waiting, uploading or being
  processed (owner, 2026-12-09). Written into
  [interaction.md](../design/interaction.md#the-upload-list-gnome-m2).
- Files go up one at a time, in the order added (owner, 2026-12-09). Written into
  interaction.md.
- Cancelling a file that has started uploading deletes the partial upload at once,
  best effort (owner, 2026-12-09). Written into interaction.md.
- The collections tree for Add With Options is built in this slice (owner,
  2026-12-09).

## State

Approved by the owner, 2026-12-09. Built, 2026-12-09: `crates/hoard-core/src/upload_queue/`,
`tests/upload_queue.rs` (12 tests), core.md brought to the code.

finish-slice (orchestrator, 2026-12-09):
- Step 1, acceptance checks: ticked, shown by the orchestrator's own check run: the 12
  tests of `tests/upload_queue.rs`, the unit tests of `estimate.rs` and `records.rs`,
  and the Android build with the bindings. Not shown: a regular collection under a
  smart one, which the server refuses to make ("a smart collection holds no
  collections"), so that case cannot arise.
- Step 2, check: the first run failed on `events::tests::the_stream_resumes_after_the_
  body_ends_and_after_it_is_lost`, a flake from `main` (1 in 10 alone; the events code
  is unchanged on this branch): a detour, not blocking, filed as #125. The rerun passed.
- Step 3, scope: every changed file is named by the plan. The implementer's departures
  are accepted (a long-lived worker and adding task, cancel through a per-row
  `Notify`, a retried row keeping its place with a new order, a lost commit's retry
  arriving as `Gone`), except leaving out the batch event when every row was
  cancelled, which changed the approved plan: review defect 7 below.
- Step 4, documents: core.md compared with the code and matches; interaction.md holds
  the owner's answers.
- For "Not verified": Kotlin's use of `UploadListener` (no Kotlin test); the time-left
  estimate end to end (unit-tested with given instants only); the GNOME app's use.
- Step 5, review (Opus): seven defects, sent to the implementer (below); one
  acceptance check changed (the regular collection under a smart one, impossible);
  suggestions filed as issues at close-out. The fixes are not reviewed again: "Not
  verified".

## Next step

The implementer fixes these review defects, each with a test where one can show it, in
`crates/hoard-core/src/upload_queue/`, `crates/hoard-core/tests/upload_queue.rs` and
`docs/design/core.md`, then runs `cargo xtask check`:

1. **A commit refused with a 5xx may have arrived** (the server deletes the uploads'
   rows when its write fails after the claim, and a proxy's 502/504 may follow a
   commit that was made). Treat it as a commit whose answer was lost: `NoAnswer`,
   `can_retry: true`, the row noting that its commit may have arrived.
2. **`existing` is `Added` only when the lost commit consumed the upload.** After a
   commit that may have arrived, the retry's `existing` is `Added` only if the row had
   to upload again (its upload was gone: `Gone` from `send`, or the commit answered
   `not_found`). If the upload was still there, the lost commit made nothing, and
   `existing` stays `AlreadyHeld`. Test both. Reword core.md's "after a commit whose
   answer was lost, the upload is gone from the server" to match.
3. **An add still being read is busy and joins the batch.** From the call of `add` or
   `add_image` until its rows are appended, the queue counts it as pending: `busy` is
   true, the batch does not finish, and its rows join the batch that is running (or
   start one if none is). Test: `add([a])` then `add([folder])` whose walk is still
   running when `a` finishes (a test hook may slow the walk, or use a folder large
   enough), giving one `on_batch_finished` counting both, and `busy` true throughout.
4. **The estimate is fed only bytes sent.** The estimator takes the bytes each accepted
   PATCH carried (the increase of `Progress::sent` within one `send`, the first report,
   which is the server's offset on resuming, not counted). A row failing, cancelled,
   retried or restarted changes the batch's unsent bytes, not the rate. Unit tests for
   a failure's jump, a resume and a cancel.
5. **The estimate falls to `None` when sending stalls.** The rate is the bytes of the
   ten seconds before now; while a row uploads, the queue recomputes `seconds_left`
   once a second and announces it when it changes, so with no bytes for ten seconds it
   is `None`. Unit test with given instants.
6. **A cancel during `create` deletes the upload it makes.** Let `create` finish rather
   than dropping it, then, the row having been cancelled meanwhile, send
   `terminate_upload` for the new upload on a detached task. Test with the wrapper
   holding the POST.
7. **`on_batch_finished` once per batch, even when every row was cancelled**, as the
   approved plan says (`BatchSummary::cancelled` carries it; the app shows no toast for
   it). Put core.md back to that.
8. **`collection_tree` does not read a smart collection's children**: the server makes
   none there.

Then return with a report. The orchestrator closes the slice.
