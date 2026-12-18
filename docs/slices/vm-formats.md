# Slice: vm-formats

- Track: vm-formats, milestone M2
- Design areas: [core.md](../design/core.md) (`uploads()`, the viewer),
  [server.md](../design/server.md#from-a-file-to-a-ready-item) (read only: the refusal,
  `item_refused`, `converting`, the 410), [gnome-screens.md](../design/gnome-screens.md#adding)
  (the list's head; the failed row)
- Issues taken: #179 (an unreachable retry branch in the upload list, and a stale comment
  on `core_version`)
- Model: large. The hardest decision left to the implementer is what the upload list's
  waiter does with each event of the stream, and in what order it reads, without
  leaving a row waiting or settling one twice, as in `upload-waits-ready`.

## Goal

The core's upload list ends every committed row (ready, purged or refused, with which of
the two reasons, learned from the event stream) and shows a conversion's progress, and
the core's viewer carries an item's original, so no app's upload row waits at Processing
for good.

## Acceptance checks

- [ ] A file the library refuses as not media (a text file) ends its row as
  `Failed { reason: NotMedia, can_retry: false }` once `item_refused` names its item,
  with no reconnect: a test in `crates/hoard-core/tests/upload_queue.rs`.
- [ ] A row whose item was refused while its stream was down learns the reason from the
  410 of the read it makes when the stream connects again: a test.
- [ ] A row waiting on a processing item another upload made (a commit's `existing`)
  fails the same way when that item is refused: a test.
- [ ] `NotConvertible` is shown for a 410 `not_convertible`; a 410 with a code this build
  does not know is `Failed { Refused { status: 410, detail }, can_retry: false }`; a 404
  is still `Added { item: None }`: unit tests of the classification.
- [ ] A row at Processing whose item's video or sound is being converted carries
  `Processing { conversion: Some(Conversion { done_ms, total_ms }) }` from the item's
  `converting` events, each row waiting on that item included; any other processing row
  has `conversion: None`: a test with an event published through the harness's hub.
- [ ] A folder's walk takes only files with a media extension (case ignored) and counts
  the rest in `BatchProgress::passed_over`; a path given on its own is sent whatever its
  name; `measure_paths` leaves the passed-over files out of `files` and `bytes`: unit
  tests in `walk.rs` and a queue test.
- [ ] `ViewerItem::original` is `Some(ViewerOriginal)` with request, file name, media
  type, type name and size for an item whose first page has a version with
  `original: true`, else `None`; `DetailsFiles::original` carries its type name and size;
  `DetailsFiles::versions` does not count the original: tests in
  `crates/hoard-core/tests/viewer.rs` or `src/viewer/tests.rs`.
- [ ] The type-name table names JPEG XL (`image/jxl`) and every media type the server's
  probe gives a convertible file that it lacks: a unit test of `type_name`.
- [ ] GNOME: a refused row shows the failed row it has (`row_failed` with
  `add_reason_failed`, no Try Again); a processing row shows as now whatever its
  `conversion`; the list's head counts the running batch's files while anything is
  unfinished (`progress.rs` tests, `every_failure_has_its_sentence` included).
- [ ] Android builds against the new bindings (it has no upload list yet; any Kotlin test
  that builds a changed record is updated): CI's Android job.
- [ ] `hoard-dev item <id>` shows a version with `original: true` and a refused item's
  `410 (NotMedia)`; `hoard-dev events` prints `item_refused` and `converting`: written
  into core.md's `hoard-dev` paragraph; checked by reading the code paths (the commands
  print `hoard_api` values and `ClientError`'s `Display` as they are).
- [ ] #179: the 5xx branch making `UploadFailure::Refused` retryable is gone and
  `core_version`'s comment is true.
- [ ] core.md describes all of the above in the present tense ("To come with
  `vm-formats`" sentences rewritten); gnome-screens.md's head rule is already in.
- [ ] CI is green on the slice's last commit.

## Out of scope

- GNOME's own copy for a refused row ("Hoard takes pictures, video and sound"), its
  Converting line with a percentage, Open Original, the Original row in details, and the
  sidebar's count of files passed over: `gnome-formats`.
- Android's Open Original and original in details: `android-formats`. Android's upload
  list: M4.
- A Cancel for a processing row: none, by the owner's choice (below).
- New `hoard-dev` commands that drive the core's viewer or upload list: not built (owner).
- The stream ending on any 4xx (#199) and a test of a wait across a library switch
  (#200): stay open.
- Removing the non-media entries (PDF, ZIP, Text) from the type-name table and the
  not-media page and tile icon: `gnome-formats` / `android-formats`.

## Plan

Pattern: the waiter as `upload-waits-ready` built it (`upload_queue/wait.rs`); the
queue's records in `upload_queue/records.rs`; tests in `crates/hoard-core/tests/upload_queue.rs`
against the real in-process server with `Tap`, `Desktop`, `announce`.

1. **Records** (`upload_queue/records.rs`).
   - `UploadFailure` gains `NotMedia` and `NotConvertible` (doc comments as core.md).
   - `UploadRowState::Processing` becomes `Processing { conversion: Option<Conversion> }`;
     new `#[derive(uniffi::Record)] pub struct Conversion { pub done_ms: u64, pub total_ms: u64 }`.
     Every match on `Processing` in the core, GNOME and tests becomes `Processing { .. }`
     or sets `conversion: None`.
   - `BatchProgress` gains `pub passed_over: u32` (files a folder's walk passed over in
     this batch).
   - #179: remove the unreachable 5xx retry branch (about line 206).
2. **The waiter** (`upload_queue/wait.rs`).
   - `Input::Update(Some(Update::Event(ServerEvent::ItemRefused { item, .. })))` reads
     the rows naming `item`, as `ItemsChanged` does (the read, not the event's reason,
     decides, so one path serves a live notice and a missed one).
   - `read` classifies: `Ok(item) if !item.processing` → ready as now; `Err(ClientError::Refused { status: 404, .. })`
     → `Added { item: None }`; `status: 410` with `code` `ErrorCode::NotMedia` →
     `Failed { NotMedia, false }`, `ErrorCode::NotConvertible` → `Failed { NotConvertible, false }`,
     any other code → `Failed { Refused { status: 410, detail: message }, false }`;
     anything else leaves the row waiting. Put the classification in a small pure
     function (`fn settled(result) -> Option<Settled>`) with unit tests.
   - Replace `Inner::ready(id, purged)` with one that takes what the row settles as
     (its commit's state, `Added { None }`, or a failure); a failure settles through
     `Data::settle`, so the batch counts it as failed.
   - `ServerEvent::Converting { item, done, total }`: for each row of `rows` naming
     `item` whose state is still `Processing`, set `conversion: Some(Conversion { done_ms: done, total_ms: total })`
     through `inner.change` (a state change listeners hear); no read.
   - Keep: no timer, reads at one moment one after another, `leave` as now.
3. **The walk** (`upload_queue/walk.rs`).
   - `pub(super) const MEDIA_EXTENSIONS: &[&str]`: pictures `jpg jpeg jpe jfif png webp
     avif gif apng heic heif hif jxl tif tiff bmp`; video `mp4 m4v mov qt mkv webm avi
     wmv flv mpg mpeg mpe m2ts mts ts 3gp 3g2 ogv vob`; sound `mp3 m4a aac ogg oga opus
     flac wav wave wma aif aiff mka`. Compared case-insensitively.
   - Inside a folder, a file (or symlinked file) whose extension is not in the list,
     or that has none, is passed over and counted. A path given at the top level is
     taken whatever its name. `walk` answers the found files and the count
     (e.g. `struct Walked { found: Vec<Found>, passed_over: u32 }`).
   - `add` adds the count to `data.batch.passed_over` when it appends the rows (the
     batch they join); `measure_paths` counts only the files taken.
4. **The viewer** (`viewer/records.rs`, `viewer/mod.rs`).
   - `pub struct ViewerOriginal { pub request: HttpRequest, pub file_name: Option<String>, pub media_type: Option<String>, pub type_name: Option<String>, pub size: u64 }`;
     `ViewerItem::original: Option<ViewerOriginal>`, from the first page's version
     with `original: true` (`None` from a grid's tile and until read).
   - `DetailsFiles::original: Option<DetailsOriginal>` with `type_name: Option<String>`
     and `size: u64`; `versions` counts every page's versions that are not originals.
   - `TYPE_NAMES` gains `image/jxl` "JPEG XL" and any media type the server's probe
     (`crates/hoard-server`, the probe and `formats`) gives a convertible file that the
     table lacks.
   - `ItemKind` stays `Image, Animation, Video, Audio, Other`, with `Other` documented
     as only what a kind this build does not know becomes.
5. **GNOME** (`crates/hoard-gnome/src/progress.rs`).
   - `reason`: `NotMedia | NotConvertible` → `strings::add_reason_failed()` (refusals
     cannot be retried, so the row has no Try Again).
   - `list_head`: while anything is unfinished, `adding_list_head(batch.files)`;
     otherwise `added_list_head(rows.len())`. Update its tests.
   - Any other match on the changed records (`Processing`, viewer records) compiles.
6. **Android**: no code reads the upload list; grep `android/` for constructors of
   `ViewerItem`, `ViewerFile`, `DetailsFiles`, `BatchProgress`, `UploadRowState.Processing`
   (tests and previews included) and add the new fields. Do not build Android locally;
   CI builds it.
7. **Tests** in `crates/hoard-core/tests/upload_queue.rs`: refused live (a text file the
   server's probe refuses; if the harness's server runs no jobs or has no `ffprobe`,
   refuse through the server's own refusing function and publish
   `events.item_refused`, as `announce` publishes `items_changed`), refused while the
   stream is down (connects again, reads 410), a copy waiting on a refused item,
   converting progress (publish `events.converting` through the harness), a folder with
   a `.txt` and a `.png` (one row, `passed_over: 1`). Each waits for the state it
   checks (`Desktop::until`/`settled`), never for a time
   ([tooling.md](../design/tooling.md#tests-and-time)).
8. **Docs**: core.md's `uploads()` and viewer paragraphs in the present tense, with the
   records' new fields; its `hoard-dev` paragraph says `item` shows an original's
   `original: true` and a refused item's 410 with its code, and `events` prints
   `item_refused` and `converting`. Fix `core_version`'s comment (#179).
9. **Local runs**, one at a time, each with a time limit, nothing workspace-wide:
   `cargo test -p hoard-core --test upload_queue <name>`, `cargo test -p hoard-core --lib
   upload_queue`, `cargo test -p hoard-core --lib viewer`, `cargo test -p hoard-gnome
   --lib progress` only if hoard-gnome builds in the dev container cheaply (else leave
   it to CI), `cargo fmt`. Commit, push, and read CI.

## Decisions made here

- A folder's walk takes only files with a picture, video or sound extension; the rest,
  one with no extension included, are passed over and counted in `passed_over`; a path
  given on its own is always sent (owner, 2026-12-18; written into core.md). GNOME shows
  the count with `gnome-formats` (written into its roadmap line).
- The GNOME list's head counts the running batch's files while anything is unfinished
  (owner, 2026-12-18; written into gnome-screens.md). The "Adding 0 of 1" over two rows
  was a finished row of an earlier batch beside the stuck `.txt`.
- A processing row keeps no Cancel (owner, 2026-12-18; core.md unchanged).
- `hoard-dev`'s existing `item` and `events` commands show an original and a refusal; no
  new commands (owner, 2026-12-18).
- The waiter reads the item on `item_refused` and lets the 410's code decide, rather than
  trusting the event's reason (orchestrator, from server.md's missed-notice rule).

## State

Approved by the owner, 2026-12-18, with #179 taken.

Steps 1 to 8 built and committed (records, waiter, walk, viewer, GNOME, Android tests,
core tests, core.md); `cargo test -p hoard-core --test upload_queue`, `--lib`
(`upload_queue`, `viewer`), `cargo test -p hoard-gnome --bins progress` and `viewer`
pass, clippy clean on both crates. Not run here: the Android build and its Kotlin tests,
and the full check (CI).

finish-slice (orchestrator, 2026-12-18): step 1 checks shown by the orchestrator's own
runs of the same targeted tests (30/30 upload_queue, lib upload_queue+viewer 30/30,
hoard-gnome progress 12/12); Android build left to CI. Step 3 scope: every changed file is
in the plan. Step 4 docs: core.md matches the code. CI run 50378111182 on acffd823 and
the review (extra large) are running.

Review (extra large, 2026-12-18) sorted by the orchestrator. CI run 50378111182: `deny`
and `flatpak` failed at checkout (runner could not reach github.com), not this code.

## Next step

The implementer makes these review fixes, test-first, inside this slice's files, and
brings core.md along; they are not reviewed again:

1. **A failed read after `item_refused` is owed** (`wait.rs`). The server never repeats
   `item_refused` and no `items_changed` follows a refused item, so a row whose read
   after it failed (timeout, 5xx) would wait until the next reconnect. Keep a
   "read owed" mark on a row whose read failed, and read every owed row again at the
   next update of any kind the subscription gives (any event, `job` events included,
   and connection changes). Test: the read answering an error once after
   `item_refused`, then a later unrelated event, ends the row `NotMedia`. core.md: say
   a failed read is tried again at the next update of any kind.
2. **"JPEG XL" from the extension too** (`viewer/records.rs`). The server's probe gives
   a JPEG XL file no media type, so `type_name` falls back to the extension and says
   "JXL". Add an extension-to-name fallback for the convertible formats whose capitals
   are not their name (at least `jxl` → "JPEG XL"; also `heic`/`heif`/`tif`/`tiff` stay
   as their table names if they differ) used before the plain capitals. Test with
   `media_type: None` and `photo.jxl`.
3. **An add that yields no rows** (`upload_queue/mod.rs`, `records.rs`). A folder of only
   non-media files starts and ends an empty batch, and its `on_batch_finished` cannot say
   why nothing was added. `BatchSummary` gains `passed_over: u32` (last field), filled
   from the batch's count. Test: adding a folder holding only `.txt` files ends a batch
   whose summary has `passed_over` equal to their number and nothing else; and two adds
   joining one batch sum `passed_over`, which starts at 0 in the next batch. Update the
   GNOME and Kotlin constructors of `BatchSummary` if any.
4. **The conversion test checks "no read"**: assert the tap's read count is unchanged
   across the two `converting` events.
5. **A dangling symlink with a non-media name** inside a folder is passed over (counted),
   not an `Unreadable` row: check the name before the target (`walk.rs`). Unit test.
6. **A row joining an item already converting** (a copy handed to the waiter) takes the
   conversion already shown on another row waiting on that item, rather than `None`
   until the next event. Test if cheap.
7. Add a test that a `Reset` while a row's item is refused ends the row by the 410 read,
   if the harness can force one cheaply; otherwise say so in the report.

Dropped: `.ts` in `MEDIA_EXTENSIONS` (MPEG transport streams from recorders are video;
the list is the owner-approved plan's).
