# Slice: page-thumbnails

- Track: server-pages, milestone M3
- Design areas: [server.md, Pages](../design/server.md#pages),
  [Derivatives](../design/server.md#derivatives), [Jobs](../design/server.md#jobs),
  [Errors](../design/server.md#errors)
- Issues taken: none
- Model: medium. The hardest decision left is how one page's failure is carried past the
  others, and the plan settles it.

## Goal

The server makes and serves a thumbnail for every page of an item, those of the items a
library already holds included, and refuses to make an item of more than
`hoard_api::ITEM_PAGES` pages.

## Acceptance checks

- [x] An item committed of three pictures has, once it is ready, both sizes of each
  page's thumbnail served at `GET /api/items/{id}/files/{blob}/thumbnails/{size}`.
- [x] A page with no picture (a sound without a cover) between two pictures leaves the
  item ready, its own thumbnail 404 and the other two served.
- [x] A page whose thumbnail fails does not keep a later page from getting its own: the
  job's `run` on an item whose first page's blob is not stored and whose second's is
  makes the second's and then fails.
- [x] A page converted on the way in gets its thumbnails from its conversion, or from its
  original where the conversion has no picture, whichever page it is.
- [x] Migration `0024` enqueues one `thumbnails` job for each ready item of more than one
  page, in the Trash or out of it, whose payload reads back as `MakeThumbnails` with that
  item and no device; and none for an item of one page or a processing one.
- [x] `POST /api/items` with `ITEM_PAGES` + 1 uploads answers 409 `too_many_pages`.
- [x] What a page costs, in time and in bytes, is measured and written in server.md.
- [ ] CI passes on the pushed head.

## Out of scope

- Refusing one page by itself, `pages` in the commit's answer and `page_state`:
  `item-of-good-files`.
- Pending pages, and `thumbnails` for one page: `add-pages`. The job stays one per item.
- Priorities, so that a large library's backfill does not hold up a new item's
  thumbnails: issue #42. Jobs are taken oldest first, two at once.
- Trying a failed `thumbnails` job again and showing it: issue #41.
- Any client: `core-pages` and `gnome-pages`. A client reads `too_many_pages` as the
  refusal it does not know how to name, as today.

## Plan

1. **Every page** (`crates/hoard-server/src/thumbnails/mod.rs`). Take what
   `MakeThumbnails::run` does with the first page out into a function of one page (its
   default version's blob and its original's), and call it for each of `found.pages`, in
   order.
   - A page whose two files exist is skipped, as now, so a run again makes only what is
     missing.
   - `is_stopping()` is looked at before each page as well as between sizes;
     `Failure::stopped` ends the run at once.
   - Any other failure is kept and the next page is tried. At the end, no failure is
     success; otherwise the job fails as retryable when any page's failure was, else for
     good, with the first such failure's message. `unless_gone` is asked as it is now, and
     an item that is gone ends the run with success.
   - The run still publishes nothing and reports no progress. `ended` does not change.
   - Write the tests first: in `tests/thumbnails.rs` for the first two checks and the
     converted page (an item of several uploads is a commit naming them all), and in the
     module's own tests beside `an_item_whose_file_is_not_stored_fails_for_good` for the
     third.
2. **The items there already**: `crates/hoard-server/migrations/0024-page-thumbnails.sql`
   and its line in `db::migrations::MIGRATIONS`. One `INSERT INTO jobs (kind, payload,
   run_at, enqueued_at) SELECT …` over `items` with `processing = 0` and more than one
   row in `pages`, the payload `json_object('item', <the ID as hyphenated lower-case
   text, from hex(id)>, 'device', NULL)`, both times now in milliseconds. A processing
   item needs none: its own jobs are still to run. Test it beside
   `an_item_made_before_processing_existed_is_ready`, migrating to just before it,
   and parse the payload with `serde_json::from_str::<MakeThumbnails>`.
3. **The most pages** (`crates/hoard-api/src/lib.rs`): `pub const ITEM_PAGES: usize =
   1_000;` beside `SELECTION_IDS`, and `ErrorCode::TooManyPages` before `Unknown`, added
   to `codes_read_back_as_written`; its status, 409, in `api/error.rs` and that file's
   test of statuses. `api::items::commit` answers it straight after the list is found not
   empty, before anything is claimed or read. The check is a test in `tests/ingest.rs`
   with IDs of the right form that name no upload. Name the limit in `CommitRequest`'s
   and the operation's doc comments, add the 409 to its `responses`, and run
   `cargo xtask openapi`.
4. **Measure**: an ignored test in `tests/thumbnails.rs`, as `tests/grid_at_scale.rs`
   is written, that commits one item of 100 different 12 MP JPEGs made by `ffmpeg` and
   prints how long its `thumbnails` job took and the bytes of its files, by page. Run it once
   with `CARGO_BUILD_JOBS=4 timeout 30m nice cargo test --release -p hoard-server --test
   thumbnails -- --ignored --nocapture`.
5. **Documents**: server.md. "Pages" says the two parts above are built and keeps the rest
   as not built; "Derivatives" (the first page only, in the store's and the job's
   parts), "Jobs" (`thumbnails`, how failures of several pages end it), "Errors"
   (`too_many_pages`), the commit's step 1 and the measurement under "Measured thumbnail
   cost". Also the comments in `ingest.rs` and `thumbnails/mod.rs` that say "the first
   page".

## Decisions made here

- `ITEM_PAGES` is 1,000, by the owner (server.md, "Pages").
- The pages of the items a library already holds get their thumbnails by a migration that
  enqueues one job for each such item (server.md, "Pages").

## State

Approved by the owner, 2027-01-01. All five steps are done. Measured: 235 ms and 8.6 KiB a
page (server.md, "Measured thumbnail cost").

The checks are demonstrated (the named tests run again by the orchestrator, 2027-01-01), scope and
documents compared, and the review has run once. Not reviewed again: the fixes below.

## Next step

Fix the review's findings, all in the files this slice changed:

1. A panic in one page (`page_thumbnails`' `resume_unwind`, and the `expect` on ffmpeg's
   PNG in `thumbnails/decode.rs`) must not keep the later pages from theirs: it becomes a
   retryable `Failure` of that page. Test it if a seam exists; add none for it.
2. The commit's OpenAPI 409 names `upload_incomplete` beside `too_many_pages`, and the
   default no longer does. `cargo xtask openapi`.
3. `what_a_page_costs`' comment does not claim the detail of a photograph, and server.md's
   caveat covers the time (and the 1,000-page estimate) as it does the bytes.
4. server.md, "Pages": until the backfill's job for an item has run, its later pages'
   thumbnails answer 404, and nothing announces them when they are made; and jobs run
   oldest first, so a large backfill delays a new item becoming ready (issue #42).
5. Tests: the three pages' served thumbnails have their own pictures' shapes; the
   conversion is told from the original by what the thumbnail shows, if that can be had
   simply; a second run over several pages makes only what is missing.
