# Slice: ingest-commit

- Track: ingest, milestone M1
- Design areas: [server.md](../design/server.md#ingest) (Ingest, Uploads, Items, Errors,
  Events, Blob store), [data-model.md](../design/data-model.md#duplicates) (Duplicates),
  [auth.md](../design/auth.md#the-api) (the API's rows),
  [interaction.md](../design/interaction.md#what-this-asks-of-other-slices) (its row for
  `ingest-commit`), [core.md](../design/core.md) (the API client, `hoard-dev`)
- Model: medium (Sonnet). The hardest decision left to the implementer is the order of
  the commit's steps around the upload's claim, the adopt and the one write, so that a
  failure or two commits at once leave neither a row without its blob nor two items for
  one file; the plan fixes that order, which leaves following it.

## Goal

`POST /api/items` commits one or more finished uploads of the caller's, with tags and
collections, into an item in the Inbox, or applies them to the item that already holds
the file, as [data-model.md](../design/data-model.md#duplicates) says.

## Acceptance checks

Each shown by a test in `crates/hoard-server/tests/ingest.rs` unless it says otherwise.

- [x] A commit of one finished upload answers 201 `{"outcome": "added", "item": <id>}`;
      `GET /api/items/{id}` shows one page with one version whose blob is the BLAKE3 of
      the bytes, with its size, file name and media type from the upload's metadata, the
      item in the Inbox, added by the caller. The upload is gone afterwards (`HEAD` is
      404) and its file is no longer in `uploads/`.
- [x] Several uploads in one commit make one item whose pages are those uploads in the
      order given, even when a page's bytes already back another item.
- [x] Kind: `filetype` `image/*`, `video/*`, `audio/*` give image, video, audio; with no
      `filetype`, the `filename` extension decides from the table in the plan; neither
      gives `other`. A unit test of the mapping and one commit test per source.
- [x] Tags by ID and by name are applied; a name no tag has makes a root tag with the
      commit; a name that would make a tag, from a caller without
      `create_tags_and_collections`, is 403 and nothing is committed (the upload is still
      there). Shown with a role that has `edit_items` and not the other, made in the test
      the way `tests/tags.rs` already shows that refusal, or by a unit test of the
      commit function if no role can.
- [x] Collections by ID are applied, the item put at the end of each; an unknown
      collection or a smart one is `invalid_request` and nothing is committed.
- [x] A single upload whose bytes already back a page's version of an item the caller
      sees answers 200 `{"outcome": "existing", "item": <that id>}`, makes no item, and
      applies the commit's tags and collections to that item. The upload is consumed.
- [x] The same when that item is in the Trash, answering `"outcome": "restored"`: the
      item is out of the Trash afterwards, with the tags and collections.
- [x] Bytes that back only an attachment are no match: a new item is made.
- [x] Bytes held only by a sensitive item the caller does not see answer 200
      `{"outcome": "hidden", "item": null}`, and the hidden item is unchanged (its tags,
      collections, changed date). The upload is consumed.
- [x] Where several items hold the bytes, a visible item not in the Trash is chosen
      before a trashed one, and the oldest (lowest ID) among equals; a hidden one only
      when no other holds it.
- [x] Two commits of identical bytes at the same time (two uploads, two concurrent
      requests) make one item: one answers `added`, the other `existing` with its ID.
- [x] Refusals: no token 401; a viewer 403; an upload ID that is not the caller's, does
      not parse or does not exist 404 `not_found`; an expired one 410 `upload_expired`;
      one whose offset is short of its length 409 `upload_incomplete` (a new
      `ErrorCode`); an empty `uploads` list, or one upload named twice, `invalid_request`.
      None of them consumes an upload.
- [x] Each change publishes one `items_changed` with the caller's device: `added` with
      the new item and places `all` and `inbox`; `existing` and `restored` only when the
      item changed, with its places before and after; `hidden` publishes nothing. Tests
      on the event stream, as `tests/events.rs` reads it.
- [x] `hoard_server::ingest::enqueue_jobs` is called in the write that makes an item,
      and enqueues nothing yet (shown by reading the code: no job kind exists for it).
- [x] The core has `commit(CommitRequest) -> Committed` beside its other item calls, and
      `hoard-dev commit <upload-id>... [--tag <name>]... [--collection <id>]...` prints
      the outcome; the core's test of the call passes.
- [x] `openapi.json` regenerated; the design files named above describe the endpoint;
      `cargo xtask check` passes.

## Out of scope

- The job kinds: `probe-and-metadata` and `derivatives` each add their kind and its
  line in `ingest::enqueue_jobs` (the roadmap's line for this slice is reworded to say
  so).
- Correcting kind and media type from the file's own bytes: `probe-and-metadata`.
- The interlock with purging, so that a blob an ingest just found stored is not removed
  under it: `trash-purge` owns it ([server.md](../design/server.md#what-the-code-around-the-store-must-hold-to)).
  This slice holds to "the file is stored before the row that names it commits".
- The core's tus client and the upload queue: `core-uploads`, `vm-upload-queue`.
- Adding by URL (M3), and adding several files as the pages of one item in the GNOME
  dialog (M3).
- Recovering an upload whose commit failed after its bytes moved into the blob store:
  it is reported as gone and the client uploads again. Issue to file if the owner wants
  it.

## Plan

Follow the item endpoints in `api::items` (`write_and_publish`, `Actor`, `extract::Body`)
and the tags and collections functions as they are.

1. **`hoard-api`.** `CommitRequest { uploads: Vec<String>, tags: Vec<TagChoice>,
   collections: Vec<CollectionId> }` (`tags` and `collections` default to empty; unknown
   fields refused, as every change's body). `Committed { outcome: CommitOutcome, item:
   Option<ItemId> }`, `CommitOutcome { Added, Existing, Restored, Hidden }` in snake case,
   with an `Unknown` for a client reading a newer server, as other enums have.
   `ErrorCode::UploadIncomplete` (`upload_incomplete`, 409). Doc comments become the
   document's descriptions.
2. **`hoard_server::ingest`** (new module, `src/ingest.rs`):
   - `kind_of(file_type: Option<&str>, file_name: Option<&str>) -> Kind`: the media
     type's top level (`image/`, `video/`, `audio/`, ignoring case), else the
     extension, ignoring case: `jpg jpeg png gif webp avif heic heif jxl bmp tif tiff`
     image; `mp4 m4v mov mkv webm avi` video; `mp3 flac ogg oga opus m4a wav aac` audio;
     else `Other`. Unit tests.
   - Reading `filename` and `filetype` from the upload's stored `Upload-Metadata`
     (base64 values, `api::tus::decode_base64`); a value that is not UTF-8 is ignored.
   - `matching(connection, blob, actor) -> Match` where `Match` is `None`, `Item(ItemId,
     State)` or `Hidden`: the items with a version of a page whose `blob_id` is `blob`
     (not attachments), chosen as the acceptance check says.
   - `commit(tx, pages: &[NewVersion], tags, collections, actor, may_create_tags) ->
     Result<(Committed, Option<ItemsChange-ready data>), Error>`: the one write. With one
     page it looks for a match first; `Hidden` returns at once; `Item` restores a trashed
     one (`items::restore`) and applies the tags (`tags::change_item`) and collections
     (`collections::change_items`, add); otherwise `items::create`, then the tags and
     collections, then `enqueue_jobs(tx, item)`. In every outcome it deletes the upload
     rows. Its `Error` maps to `ApiFailure` as the tags and collections errors do.
   - `enqueue_jobs(tx, item) -> Result<(), db::Error>`: empty for now, with a doc comment
     saying the job slices add their kinds here.
3. **`api::items`: `POST /items`** (`edit_items`), registered in `api::routes()`:
   1. Parse the IDs (`UploadId::parse`; a bad one is `not_found`); refuse an empty list or
      a repeat (`invalid_request`).
   2. For each upload, in order: `Uploads::claim` it, then read its row
      (`uploads::rows::find` with the caller's user; none is `not_found`; past
      `expires_at` is `upload_expired`) and its offset (short of `length` is
      `upload_incomplete`). Hold the claims to the end of the request.
   3. Check the request in one read before anything moves: every tag ID exists; a name
      that no tag has needs `create_tags_and_collections` (403); every collection exists
      and is regular. A refusal here leaves the uploads as they were.
   4. `BlobStore::adopt(uploads.path(id))` for each upload, in order, giving the
      `NewVersion`s (file name, media type, kind from step 2).
   5. `write_and_publish` running `ingest::commit`; its publish sends the
      `items_changed` the acceptance check describes, with `Some(device)`.
   6. If that write fails, delete the upload rows in a write of their own (their files
      are gone) and answer the write's error.
   7. 201 for `added`, 200 otherwise, with `Committed`.
   Two concurrent commits of the same bytes are serialized by the one writer, and the
   match is looked for inside the write, so the second finds the first's item.
4. **Tests**, test-first: `tests/ingest.rs` over the real socket, uploading with the
   hyper client as `tests/uploads.rs` does (a helper that creates, PATCHes and returns
   the ID); unit tests in `ingest.rs` for `kind_of` and the metadata reading.
5. **Core and `hoard-dev`.** `hoard_core::api`: `commit(&CommitRequest) ->
   Result<Committed, ClientError>` following the item calls there and their tests;
   `hoard-dev commit` as the plan's acceptance check says.
6. **Docs.** `server.md`: the Ingest section as built (the endpoint, the steps' order,
   what a failure leaves), the Errors table's new code, Events (items created now
   publish), Where code goes (`ingest`); `auth.md` API table row; `core.md` (the call,
   `hoard-dev commit`); `cargo xtask openapi`.

## Decisions made here

The owner's, 2026-12-09, written into
[data-model.md](../design/data-model.md#duplicates) and
[interaction.md](../design/interaction.md#adding-files):

- Only a page's version counts as a match, not an attachment.
- A match in the Trash is restored and the add applied to it.
- A match the uploader cannot see is reported as held, with no item named and nothing
  applied.
- At the commit an item's kind comes from the client's declared media type (`filetype`),
  else the file name's extension, else `other`; probing corrects it later.

The orchestrator's, for the owner to approve with this plan:

- The endpoint is `POST /api/items` (`edit_items`); one commit makes or finds one item;
  separate items are separate commits.
- Several uploads in one commit are the pages of one new item, never a match (written
  into data-model.md).
- The upload is consumed in every outcome, `hidden` included.
- An upload whose bytes have not all arrived is `upload_incomplete` (409), a new code.
- Restoring a trashed match needs only `edit_items`, as part of the add (every role with
  `edit_items` has `triage` today).
- `filename` and `filetype` are the metadata keys read, as tus clients commonly send
  them.
- No job kind exists yet, so the commit calls an empty `ingest::enqueue_jobs`, which the
  next two slices fill; the roadmap's line is reworded to say so.

## State

Approved by the owner, 2026-12-09, with the orchestrator's choices above as written.
Built and `cargo xtask check` passes: API types, `hoard_server::ingest`, `POST /api/items`,
`tests/ingest.rs`, the core's `commit` and `hoard-dev commit`, the design files,
`openapi.json`. Awaiting the orchestrator's review.

finish-slice (orchestrator, 2026-12-09):
1. Acceptance checks: every one shown by its test in the orchestrator's `cargo xtask check`
   run (13 in `tests/ingest.rs`, 5 unit tests in `ingest.rs`, the core's
   `uploads_are_committed_into_an_item_and_found_again`); `enqueue_jobs` read in the code.
   For "Not verified": the 403 for a new tag name is shown by unit tests only (no role
   has `edit_items` without `create_tags_and_collections`); `hoard-dev commit` has a parse
   test only; a write failing after the adopt, and an adopt failing part-way, have no test.
2. `cargo xtask check` passes (exit 0, every step passed, android included).
3. Scope: every changed file is in the plan. Departures accepted: claims taken in ID order
   (avoids two commits deadlocking), rows forgotten after a part-way adopt failure,
   `commit` takes `CommitRequest` by value, small visibility changes in `tags`,
   `collections`, `api::uploads`, a shared `tag_choice` helper in `hoard-dev`.
4. Documentation: server.md, auth.md, core.md, data-model.md, interaction.md compared and
   matching; decision 0044 written for the owner's choice against the recommendation.
5. Review (Opus, one pass): three defects, all to fix; nothing filed or dropped.
   - D1. A commit request dropped (client gone, drain deadline) after an adopt and before
     the write leaves upload rows naming no file, and `forget` never runs, against
     server.md "The commit" step 6. Fix: run the commit's work from the claims onwards in
     a task of its own (`tokio::spawn`), as `api::uploads`' PATCH does, so a dropped
     request still finishes or forgets. A test if one fits the pattern of
     `a_write_that_commits_is_published_even_if_its_request_is_dropped`.
   - D2. When `adopt` fails, the failing upload's row is kept even when its file was
     already moved (`place` can fail after the rename). Fix: on that failure also forget
     the failing upload's row when its file is no longer at `Uploads::path`.
   - D3. The claims are taken before ownership is checked, so a commit naming another
     user's upload stops that user's running PATCH before answering 404, and a commit of
     the caller's unfinished upload cuts its own PATCH short before answering
     `upload_incomplete`; server.md step 3 says a refusal leaves every upload as it was.
     Fix: read the rows (ownership, expiry, offset) before claiming, refusing there; then
     claim in ID order and read rows and offsets again under the claims, refusing as
     before. A test: a commit of another user's upload while it is mid-PATCH leaves the
     PATCH running (or, if that is too timing-dependent, a unit-level test that the
     refusal takes no claim).

## Next step

D1, D2 and D3 are fixed (commit's work from the claims on runs in a spawned task; a failing
adopt also forgets its own row when the file moved; rows and offsets are read and refused
before claiming, then again under the claims) and server.md "The commit" matches. Tests:
`a_refused_commit_does_not_stop_an_upload_being_written` (D3),
`a_commit_whose_request_is_dropped_leaves_no_row_without_its_file` (D1). D2 has no test.
The orchestrator reruns the check and closes the slice.
