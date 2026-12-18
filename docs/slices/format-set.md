# Slice: format-set

- Track: formats-server, milestone M2
- Design areas: [server.md](../design/server.md#formats) (Formats, Jobs, Ingest),
  [decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)
- Issues taken: none. #106 moves to the new slice `probe-metadata` (track
  `backlog-probe`); its probing again is dropped (owner, 2026-12-17).
- Model: large. The hardest decision left to the implementer is deleting a refused
  processing item, and the blob rows only it names, while commits and uploads that share
  its bytes run beside it. That follows `purge`'s pattern under the store's `Removal`.

## Goal

The server judges every new file against the set: the probe finds each page's file in
the set, convertible or neither, a file that is neither has its processing item removed
with the blobs nothing else names, kinds are the four media kinds everywhere, and the
probe's ending write enqueues `thumbnails`.

## Acceptance checks

- [ ] `formats::judge` answers `InSet`, `Convertible` or `Neither` by
  [the rule](../design/server.md#the-set), with one unit test per bullet of the rule
  over written ffprobe JSON: each image, animation, audio and video member of the set;
  MOV and 3GP brands; a second picture stream; each interlaced `field_order`; H.264
  `High 10`, HEVC `Main 10`, VP9 `Profile 1`, AV1 10-bit (in the set) and 12-bit (not);
  a cover picture, a subtitle and a data stream that decide nothing; an SVG; a report
  with no stream that counts.
- [ ] Through the API (`tests/probe.rs`, real `ffmpeg`): a committed text file (no
  picture or sound) and a committed noise file `ffprobe` cannot read are gone after
  their probe ends. `GET /api/items/{id}` answers 404, no `blobs` row names their bytes,
  and their blob file is not in the store. A PNG committed in the same test becomes
  ready with its thumbnails.
- [ ] An item of two pages, one PNG and one text file, is refused whole.
- [ ] A refused item's bytes that another item also holds keep their `blobs` row and
  file (unit test of `items::refuse` beside `purge`'s tests of the same rule).
- [ ] A TIFF (convertible) committed through the API becomes ready with its thumbnails,
  as before this slice: convert jobs come in `convert-pictures`.
- [ ] A commit enqueues `probe` alone; the write that ends `probe` enqueues one
  `thumbnails` job for a processing item that still exists and none for a gone or ready
  one; a probe that fails for good still enqueues it (the existing test in
  `ingest.rs`, "a commit that makes an item enqueues …", and `items::ready`'s tests,
  rewritten).
- [ ] `Kind` has four values in `hoard-api` (with `Unknown` kept for deserializing) and
  in the OpenAPI document (`cargo xtask openapi` regenerated and its check passing);
  `kind:other` is `not_a_value` in search (`tests/search.rs`); the commit's guess falls
  back to `image` (`ingest.rs` tests).
- [ ] Migration `0017-four-kinds`: a database migrated to 0016 holding an item with a
  version of kind `other`, an item that shares one blob with it, and an ordinary item,
  migrated to 0017, has lost the `other` item and the blob row only it named, and kept
  the other two items and the shared blob. Inserting a version of kind `other` then
  fails the `CHECK`.
- [ ] `hoard-core` maps `Kind::Unknown` to `ItemKind::Other` and compiles. The GNOME and
  Android apps are unchanged and still build (CI).
- [ ] `docs/design/server.md` describes what was built: the `probe` and `thumbnails`
  bullets and "Ready" under Jobs, the commit's guess under Ingest, and "Not built yet"
  with this slice's part removed. The OpenAPI upload description no longer says
  `other`.
- [ ] CI is green on the head commit (the full check runs there only).

## Out of scope

- Telling anyone of a refusal, refusing on a `probe` that fails for good or that the
  runner fails itself, and the ready sweep refusing: `refused-files`. Until then a probe
  that fails ends as one that succeeded and enqueues `thumbnails`; an item whose probe
  the runner failed itself is made ready by the sweep with no thumbnails job. An
  uploader's row waiting on a refused item waits until its stream next drops (issue
  #198), and the core's upload list shows no reason.
- Converting, the `convert` job, the original marker on a version, and storing each
  version's judgement for the convert jobs to read: `convert-pictures`. Here a
  convertible file goes on to `thumbnails` and becomes ready as before.
- Removing the client pages for a file of no kind (GNOME `Page::OtherKind`, Android
  `ViewerPage.OtherKind`, the `File` kind name and icon) and the core's `ItemKind::Other`
  as a kind of its own: `formats-clients` (`vm-formats` and the app slices).
  `ItemKind::Other` stays as what an unknown kind becomes, which
  [core.md](../design/core.md) already says.
- Probing a ready item again: dropped (owner, 2026-12-17). The probe keeps what it does
  today for a ready item (refreshes facts, never refuses), reachable only by tests.
- Metadata the probe does not read yet, and probe tests against real phone files:
  `probe-metadata` (#106).

## Plan

1. **Migration `0017-four-kinds`** (`crates/hoard-server/migrations/0017-four-kinds.sql`,
   its line in `db::migrations::MIGRATIONS`). In order: collect into a `TEMP` table the
   blob IDs named by the versions and attachments of every item that has a version of
   kind `other`. Delete those items. Foreign keys are not enforced while migrations run, so no
   cascade fires: delete their rows from each table that refers to them first,
   explicitly (`versions` through their `pages`, then `pages`, `attachments`, and the
   item rows of migrations 0008 tags, 0009 collections and 0010 fields), then the
   items, so that `PRAGMA foreign_key_check` passes; the triggers of migrations 0011 and
   0014 on `items` and `item_fields` run as they do on any delete. Delete each collected `blobs` row that no version, attachment or
   `uploads.blob_id` names. Rebuild `versions` with
   `CHECK (kind IN ('image', 'animation', 'video', 'audio'))`, its three indexes
   remade, following [Adding to the schema](../design/server.md#adding-to-the-schema).
   Drop the temp table. Test in `db::migrations`' tests or `items`' tests: the
   acceptance check above.
2. **Four kinds.** `hoard-api`: remove `Kind::Other`, keep `Unknown`. `items/mod.rs`:
   `kind_column` and `kind_from_column` lose `other` (an unknown column text stays an
   error or `Unknown` as it is now); the two placeholders (`Item` before its pages load,
   an item with no version) and `items/grid.rs`'s fallback use `Kind::Image`.
   `ingest::kind_of` falls back to `Kind::Image`, its doc comment and tests to match.
   `search/validate.rs`: `KINDS` loses `other`. Fixtures in `purge.rs`,
   `accounts/users.rs` and `tests/purge.rs` use `Kind::Image`. `tests/ingest.rs`
   expects `image` where it expected `other`. Regenerate `openapi.json` with
   `cargo xtask openapi`, after rewording the upload operation's doc comment ("else it
   is `image`"). `hoard-core/src/grid/records.rs`: `Kind::Unknown => ItemKind::Other`.
3. **The judgement**, a new module `crates/hoard-server/src/formats.rs`:
   `pub enum Judgement { InSet, Convertible, Neither }` and
   `pub fn judge(report: &probe::Report, facts: &probe::Facts) -> Judgement`, `facts`
   being the probe's after its animated-WebP correction. `probe::Stream` gains
   `profile: Option<String>` and `field_order: Option<String>`; give `judge` what it
   needs from `Report` through `pub(crate)` accessors rather than making every field
   public. The rule is [server.md's](../design/server.md#the-set), bullet by bullet; the
   container reading (MP4 family by brand, the brand table, `matroska,webm`) reuses
   `probe::by_brand`. Unit tests in `formats.rs`, in the style of `probe.rs`'s tests
   (`report(json!(...))`), one per acceptance bullet.
4. **The probe judges.** In `Probe::run`, for a processing item only, judge each page's
   default version (attachments are not judged): no local path, `read_file` answering
   `None`, or `judge` answering `Neither` makes the item refused. A refused item: take
   `context.blobs().removal()` before the write (the gate before the writer, as
   `purge::one_batch`), then in one write `items::refuse(tx, item)`, then remove the
   blobs' files and thumbnails, then drop the guard, all in a task of its own as
   `purge` does so a drop at the deadline finishes it. Publish nothing. A file that
   cannot be removed is logged and left to reconcile; the job succeeds. Otherwise
   `apply` runs as now. A ready item is probed as now and never refused.
   - Extract from `purge::batch` a `pub(crate) fn delete_items(tx, &[ItemId]) ->
     Result<Vec<BlobId>, db::Error>` (delete the items, then the `blobs` rows they named
     that no version, attachment or upload names; answers those blob IDs) and from
     `purge::one_batch` a `pub(crate) async fn remove_files(context, &Removal,
     &[BlobId]) -> Option<String>` (the files, then the thumbnails off the async threads;
     the first error). `purge` calls both and behaves as before; its tests pass
     unchanged.
   - `items::refuse(tx, item) -> Result<Option<Vec<BlobId>>, db::Error>`, in a new
     `crates/hoard-server/src/items/refuse.rs`: `None` when the item is gone or not
     processing; otherwise `delete_items(tx, &[item])`. `refused-files` builds on it.
5. **The probe's ending write enqueues `thumbnails`.** `ingest::enqueue_jobs` enqueues
   `probe` alone. `Probe::ended` (on success and on failing for good) enqueues
   `MakeThumbnails { item, device }` when the item exists, is processing and has no
   `thumbnails` job queued or running, then calls `items::ready::end_job`, which then
   finds that job pending. `MakeThumbnails::ended` is unchanged. Update `ready.rs`'s
   module comment and tests (`committed` now leaves only `probe` queued; ending it
   queues `thumbnails`; ending that makes the item ready, with the device). The
   `tests/probe.rs` and `tests/thumbnails.rs` helpers that wait for both jobs still
   work, or are adjusted to wait for `thumbnails` after `probe`.
6. **API tests** in `tests/probe.rs` (real `ffmpeg`, each run under the existing
   test time limits): the refused text and noise files, the two-page item, the TIFF
   that becomes ready, as the acceptance checks say. Wait for the job's end event, never
   a fixed time ([tooling.md, "Tests and time"](../design/tooling.md)). The existing
   `a_file_ffprobe_cannot_read_stays_as_committed` becomes the refusal test.
7. **Documents**: server.md as the acceptance check says, plus `Facts`'s doc comment
   and `probe.rs`'s module comment.

8. **Test fixtures that are media** (replanned 2026-12-17, the implementer's question):
   tests of other crates that commit bytes that are not media to a real server and wait
   for the item to become ready now meet a refusal. Make those fixtures media: in
   `crates/hoard-core/tests` (`support/mod.rs`'s `Harness::commit_item` and the
   `add_upload` callers, `upload_queue.rs`'s `bytes_of`), a small PNG that differs by
   seed, made with `image` as a dev-dependency of `hoard-core` (already in the
   workspace, so `Cargo.lock` gains no crate). Where a test asserts a byte count, pad the
   PNG to that length after `IEND` if `ffprobe` (run on such a file) still reads it as a
   PNG, else in an ancillary `tEXt` chunk. Search `hoard-gnome` and `hoard-dev` tests
   for the same pattern and fix them the same way. No switch turns refusal off.

Locally run only `cargo test -p hoard-server` (named tests or test files while working,
with a time limit), `cargo test -p hoard-api`, `cargo clippy -p hoard-server`, and
`cargo xtask openapi`. One build at a time. The full check runs in CI.

## Decisions made here

Owner's choices, 2026-12-17, written into [server.md](../design/server.md#the-set) and
[the roadmap](../ROADMAP.md):

- The migration deletes items that have a version of kind `other`, with the blob rows
  nothing else names; reconcile holds their files (server.md, "From a file to a ready
  item", "No upgrade path").
- An interlaced video is convertible; its conversion deinterlaces it (server.md, "The
  rule").
- A video with two or more picture streams (not covers) is convertible; its conversion
  keeps the first (server.md, "The rule").
- Probing an item again is dropped: a probe runs once, on a new item. The rest of #106
  (metadata not read yet, real phone files in the tests) is the new slice
  `probe-metadata`, a one-slice track `backlog-probe` after `formats-server`.

The orchestrator's, within the design: the rest of the rule's detail (MOV and 3GP
brands, which streams count, `matroska,webm` as one container, the `pix_fmt` and profile
names); a probe that finds a file that is neither deletes its item in its own write,
before its job ends (server.md, "Refusing"); the commit's guess falls back to `image`.

## State

Approved by the owner, 2026-12-17, with the large model for the implementer. Built
(2024d31..8a2e158). Finish-slice: acceptance checks read against the tests; scope
accounted for (every changed file is in the plan or its step 8); documents compared,
`dependencies.md` gained the core's `image` dev-dependency. Extra-large review run
once; its findings, sorted:

1. Defect: `tests/ingest.rs` `the_kind_comes_from_the_type_then_the_extension_then_image`
   holds a blob-store `Pin` across a commit, which takes its own pin; a probe of the
   previous iteration asking for the `Removal` in between deadlocks the test
   (write-preferring gate). To fix.
2. Hardening: `probe::ffprobe_with` takes any non-zero exit or unparsable output as "not
   media", which now deletes the item: an `ffprobe` killed by a signal, or exiting 127
   from a broken install, refuses valid uploads. To fix.
3. Hardening: `formats.rs` accepts only `webp_pipe` where `probe.rs` accepts `webp` too.
   To fix.
4. Dropped: a `thumbnails` job queued by the previous build beside a probe; "no upgrade
   path" covers it.
5. Doc gap: server.md's "Stopping" under Jobs names `purge` and `reconcile` as jobs whose
   spawned task may land after the requeue; the probe's refusal task does too. To fix.

Fixes 1, 2, 3 and 5 are not reviewed again: for "Not verified".

## Next step

The implementer fixes review findings 1, 2, 3 and 5:

1. In that test, do not hold a pin across the commit: read the guessed kind another way
   that does not depend on timing (for example commit, then wait for that item's `probe`
   job to end before the next iteration, reading the kind from a test-only seam or from
   the `versions` row before the probe can refuse it), and keep no fixed wait.
2. `ffprobe_with`: a file is not media only when `ffprobe` exits normally with code 1
   (its error exit); exiting by a signal or with any other code is a retryable failure
   naming the status. Output that is not JSON after a zero exit stays "not media". Unit
   test with a scripted program as the existing missing-`ffprobe` test does, and update
   server.md's "Probing, as built" sentence on the exit status.
3. `formats::judge` accepts a format named `webp` as it does `webp_pipe` (still and
   animated), with a unit test.
5. server.md, Jobs, "Stopping": name the probe's refusal task beside `purge`'s batch and
   `reconcile`'s folder, safe because the probe run again finds the item gone.
