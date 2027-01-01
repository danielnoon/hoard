# Slice: item-of-good-files

- Track: server-pages, milestone M3
- Design areas: [server.md, Pages](../design/server.md#pages),
  [Jobs](../design/server.md#jobs),
  [From a file to a ready item](../design/server.md#from-a-file-to-a-ready-item),
  [The commit](../design/server.md#the-commit), [Events](../design/server.md#events),
  [data-model.md, Adding and reshaping](../design/data-model.md#adding-and-reshaping)
- Issues taken: none
- Model: large. The hardest decision left is keeping the item, its pages' refusals and its
  jobs consistent whichever job ends last and wherever a crash falls.

## Goal

A new item of several files is made of the files that are fine, and each refused file is
refused by itself, announced and readable afterwards.

## Acceptance checks

- [x] An item committed of a picture, a file that is not media and a second picture
  becomes ready with the two pictures, at positions 0 and 1; the refused file's blob row,
  file and thumbnails are gone.
- [x] That refusal is published as `page_refused` with the item, the page, `not_media` and
  the committing device, before the item's `items_changed`, to those streams only that an
  `item_refused` of the same item would reach.
- [x] `POST /api/items` answers `pages`, the IDs of the pages in the order of the uploads,
  for `added`; the one page whose version has the bytes for `existing` and `restored`;
  and none for `hidden`. `GET /api/items/{id}` gives each page's `id`.
- [x] `GET /api/items/{id}/pages/{page}` answers `pending` while the item is processing,
  `joined` once it is ready, 410 `not_media` or `not_convertible` for a page refused in
  the last 30 days, its item refused too or not, and 404 for a page the item never had,
  for an item that is purged and for one the caller may not see.
- [x] A page whose `convert` fails for good goes by itself, as `not_convertible`, whether
  it ends before or after the item's other converts; the item becomes ready with the rest.
- [x] When every file is refused there is no item: one `item_refused`, no `page_refused`,
  and each page's own reason read from its state.
- [x] A file whose `ffprobe` keeps failing is refused by itself at the probe's last
  attempt when another page is fine; with no page fine the job fails and the item is
  refused, as today.
- [x] A `convert` the runner failed at recovery costs its page only: the ready sweep, or
  the item's last `convert`, refuses that page and goes on with the rest.
- [x] The item's title, date, keywords and cover come from the first page that was not
  refused by the probe.
- [x] An ID of a refused page is never given to another page.
- [x] `converting` names the page being converted.
- [ ] CI passes on the pushed head.

## Out of scope

- Adding pages to an item that exists, and pending pages: `add-pages`.
- What a client does with any of it: `vm-upload-pages`. The core reads the new event and
  fields and ignores them.
- Cancelling a file while it converts: issue #407.

## Plan

1. **Migration `0025-refused-pages`.** `refused_pages (item_id BLOB, page_id INTEGER,
   reason, refused_at, PRIMARY KEY (item_id, page_id)) STRICT, WITHOUT ROWID`, with the
   checks of `refused_items` and an index on `refused_at`. `pages` is rebuilt with `id
   INTEGER PRIMARY KEY AUTOINCREMENT`, as `jobs.id` is and as `0017` rebuilds `versions`,
   so that an ID is never reused.
2. **`items::refuse`.** `refuse_pages(tx, item, &[(i64, RefusalReason)]) ->
   Result<Option<RefusedPages>, db::Error>`, `None` unless the item is processing:
   - keeps a `refused_pages` row for each page named that is still the item's;
   - when a page is left, deletes those pages, then the `blobs` rows nothing else names
     (share `purge::delete_items`' second half), and sets the positions of the rest to 0,
     1, 2 in ascending order, one row at a time (`UNIQUE (item_id, position)`);
   - when none is left, calls `refuse` with the reason of the first page by position.
   - `RefusedPages { pages: Vec<(i64, RefusalReason)>, removed, sensitive, item:
     Option<RefusalReason> }`, `item` set when the whole item went.
   - `refuse` itself keeps a `refused_pages` row, with its own reason, for each page the
     item still has and that has none. `prune` prunes both tables.
   - `page_state(connection, item, page, actor, triages)`: the item read as `GET
     /api/items/{id}` reads it, or else its `refused_items` row by `refused`'s rules,
     decides whether the caller may see; then the page.
3. **The probe.** Reads and judges every page, gathering the refused ones instead of
   stopping at the first. A retryable failure of a page is kept and the rest are read: below the last attempt
   (`context.attempt() < Self::MAX_ATTEMPTS`) the run fails with it and refuses nothing;
   at the last attempt such a page is refused as `not_convertible` when another page is
   fine, and otherwise the run fails with it as today. A permanent failure (no `ffprobe`)
   fails the run at once, as today. The refusals come first, as a step of their own like today's `refuse`
   (the store's `Removal` before the write, the files removed, then the notices), and
   only then the cover and `apply`: the cover's `Pin` and the `Removal` must never be
   held together. `index == 0` becomes the first page not refused.
4. **The endings.** `Job::ended` answers `Vec<Notice>`, and `Notice` gains
   `PageRefused(PageRefusal { item, page, reason, device, hidden })`. `Convert::ended`:
   failed for good refuses its page; once no `convert` of the item is queued or running,
   every page still unconverted is refused too; then, the item still there, the
   thumbnails and `end_job` as now. Files are left to reconcile. Notices: one
   `page_refused` a page, or `item_refused` alone when the item went.
5. **The ready sweep.** An item with no pending job: as now when a failed `thumbnails`
   or a failed `probe` names it. When a failed `convert` does, its unconverted pages are
   refused and, a page left, its `thumbnails` enqueued with that job's device, the item
   staying processing. It publishes nothing. `Swept` counts the items that go on.
6. **The API.** `hoard_api`: `Page::id`, `Committed::pages` (both with a serde default for
   an older server), `PageState` tagged by `state` (`pending`, `joined`, `unknown`),
   `ServerEvent::PageRefused`, `page` in `Converting`. `items::create` answers the page
   IDs beside the item's (or they are read after it), `ingest::matching` the page that
   matched. The endpoint `page_state` with its requirement row in auth.md. `cargo xtask
   openapi`. The core and the developer client: what the new variants and fields need to
   compile.
7. **Documents**: the sections named above, moving what is built out of "not built".

## Decisions made here

- When the first page is refused later, its conversion having failed, the item keeps the
  title, date, keywords and cover its file gave it (server.md, "Pages").
- An item whose every file is refused is announced by `item_refused` alone, and each
  page's own reason is read from its state (server.md, "Pages").
- A file whose `ffprobe` keeps failing is refused by itself at the probe's last attempt,
  and a page whose `convert` the runner failed by itself too (server.md, "Pages").

## State

Approved by the owner, 2027-01-01. Built, steps 1 to 7. Every acceptance check but the CI
run was shown by tests on the owner's machine.

Reviewed once, on the extra-large model: no defect in behaviour. What follows is fixed in
one round and not reviewed again.

## Next step

1. Before the probe's last attempt, a page's retryable failure ends the run at once:
   reading the rest changes nothing, and each may take `ffprobe`'s whole time limit.
   server.md's text on it changes with it.
2. Stale statements: server.md, "its first, or the `item_refused` that refuses it its
   only one" (a `page_refused` may come before); server.md, Formats, "any other is refused
   as an item"; server.md, the commit, where `existing` on a processing item "fails with
   it" (its page may be refused by itself); `formats/mod.rs`, `Judgement::Neither`;
   `hoard_api::ErrorCode::{NotMedia, NotConvertible}` (and `openapi.json` if it changes);
   `reconcile.rs`, `expire`.
3. Tests: `PageRefused` with `hidden` for a sensitive item, and a processing item in the
   Trash, through `refuse_pages` and `notices`; `refused_pages` in reconcile's test of
   the pruning; a stop that ends `ffprobe` refuses nothing at the last attempt; a library
   opened with a multi-page item whose `convert` was at its last attempt when the server
   died, which goes on without that page.
