# Slice: add-pages

- Track: server-pages, milestone M3
- Design areas: [server.md, Pages](../design/server.md#pages),
  [Jobs](../design/server.md#jobs), [Grids](../design/server.md#grids),
  [The commit](../design/server.md#the-commit), [Events](../design/server.md#events),
  [auth.md](../design/auth.md#the-api), [core.md](../design/core.md),
  [data-model.md, Adding and reshaping](../design/data-model.md#adding-and-reshaping)
- Issues taken: none
- Model: large. The hardest decision left is the joining: a ready item that changes under
  its readers, in order, whichever job ends first and wherever a crash falls.

## Goal

`POST /api/items/{id}/pages` adds pages to an item that exists; each is pending until it
is read, converted and thumbnailed, and then joins at the item's end.

## Acceptance checks

- [x] Pages added to a ready item are answered 201 with their IDs in the order of the
  uploads. Until they join, `GET /api/items/{id}`, a grid's page count and the search's
  `pages` key leave them out, their state is `pending`, and their files and thumbnails are
  served to whoever may see the item.
- [x] A page joins at the item's end once its last job has ended, and never before a page
  given earlier that is still being judged: of a slow first and a quick second, neither
  joins until the first has, and both are then in the order given.
- [x] The joining sets the item's changed date and changed by (who added the page) and
  publishes `items_changed` with the device that added it. The page fills none of the
  item's fields, tags or cover.
- [x] A refused pending page is gone with its files, announced by `page_refused` with the
  device that added it, read as 410 from its state, and leaves the item and its changed
  date as they were; the pages after it still join.
- [x] A page added to a processing item is the item's when it becomes ready, which waits
  for it; the item's own files being all refused, the item is made of the added page; no
  file fine at all, the item is refused once.
- [x] The request needs `edit_items` and `reshape`; an item in the Trash is
  `invalid_request`, one the caller may not see or that is gone is 404, and one that
  would pass `ITEM_PAGES`, pending pages counted, is `too_many_pages`. Every refusal
  leaves the uploads to be used again.
- [x] An item deleted for good takes its pending pages and their blobs with it.
- [x] A stop or a crash in the middle loses no page: at the next start each goes on, and a
  page whose `probe` or `convert` the runner failed is refused, and one whose
  `thumbnails` it failed joins.
- [x] The core has a call for `page_state` and for `add_pages`, and the developer client a
  command for each.
- [ ] CI passes on the pushed head.

## Out of scope

- Order, splitting, combining: `server-reshaping`.
- The upload list and the viewer: `core-pages`.
- Covers and subtitles of a page: `page-attachments`.

## Plan

1. **Migration `0026-pending-pages`.** `pages` gains `pending INTEGER NOT NULL DEFAULT 0
   CHECK (pending IN (0, 1))`, `pending_by INTEGER REFERENCES users (id) ON DELETE SET
   NULL` and `pending_device INTEGER` (who added it, both cleared as it joins), with a
   partial index on `item_id WHERE pending = 1` and one on `pending_by`. A pending page
   has its position from the start, after every page of the item; positions stay 0, 1, 2.
2. **A chain of its own for each added page**, whatever its item's state. `Probe`,
   `Convert` and `MakeThumbnails` gain `added: Option<i64>`, the added page's ID (serde
   default, left out of the payload when none). A job with it works on that page alone;
   one without it is the item's own and sees the pages that are not pending.
   - `Probe`: reads and judges that page, updates its version, and fills none of the
     item's fields, tags or cover. A file refused goes through the existing `refuse` step.
     A failure worth retrying fails the run, as any job's; failed for good, `ended`
     refuses the page as `not_convertible`.
   - `ended` of each enqueues the page's next job: `convert` when its default version is
     convertible, else `thumbnails`; a `convert` that failed with the page unconverted
     refuses it. Then `settle` (4).
   - `convert.rs`: `to_convert` takes a page whose item is processing or that is pending;
     its progress sums leave out the pending pages for an item's own page, and count that
     page alone for a pending one. `enqueue_for` and `unconverted` leave pending pages
     out, as does the "is a convert queued" test of the item's own chain
     (`json_extract(payload, '$.added') IS NULL`, still through the index by item).
   - `MakeThumbnails`: the one page; success when the page or its item is gone.
3. **`items::refuse::refuse_pages`** also takes a pending page of a ready item, and never
   another page of one. For a processing item the pages left count the pending ones, so
   that the item goes whole only when none of either is left. The item's own `probe`
   failing for good refuses the pages that are not pending, and the whole item when there
   is no other.
4. **`items::ready::settle(tx, item) -> Vec<Notice>`** replaces `end_job` in every
   `ended`. Processing item: when no job of it is queued or running, its pending pages
   join and it is made ready, as now with one notice. Ready item: its pending pages, in
   order, join while none of a page's jobs is queued or running, stopping at the first
   that has one. Joining clears the three columns, sets `changed_at`, and `changed_by` to
   who added it, the last one's when several join; one `items_changed` for each device
   among them, by the item's places and sensitivity.
5. **The ready sweep**, before what it does now, goes through the pending pages with no
   job queued or running: refused when a failed `probe` names the page, or a failed
   `convert` does and it is still unconverted; given its `thumbnails` when a failed
   `convert` names it and it is converted; otherwise left. What it does for a processing
   item reads the item's own failed jobs only, and an item that had pending pages and no
   failed job of its own is settled, not refused. Then each item it touched is settled. It
   publishes nothing.
6. **Readers.** Leave pending pages out: `items::find`, the grid's page count
   (`items/grid.rs`), the search's `pages` (`search/compile.rs`). Take them in:
   `items::file`, `purge`, `ingest::matching`, `page_ids`. `items::find_page(connection,
   item, page)` reads one page, pending or not, for the chain's jobs. `page_state`:
   pending when the item is processing or the page is. The first-page queries need no
   change: pending pages come last and a ready item always has one that is not.
7. **The request.** `hoard_api::{AddPages { uploads, time_zone }, PagesAdded { pages }}`;
   `POST /api/items/{id}/pages`, operation `add_pages`, `edit_items` and `reshape`, its
   row in auth.md; `cargo xtask openapi`. The commit's steps are taken out of
   `api/items.rs`'s `commit` and `run` into functions both use: the checks of the list,
   the claims, the hashing and the placing, in a tracked task. The item is looked at
   before anything is claimed and again in the write, in this order: gone, hidden, or in
   the Trash for who may not triage, `not_found`; in the Trash, `invalid_request`; past
   `ITEM_PAGES`, pending counted, `too_many_pages`. `ingest::add_pages` is the write:
   blobs, pages, versions, the uploads consumed, a `probe` a page. Nothing is published.
8. **The core and the developer client.** `ApiClient::page_state` and `add_pages`, with
   the tests its other calls have; `NOT_HERE` is empty again. `hoard-dev add-pages <item>
   <file>…` (uploads each and adds them, as its commit of files does) and `page-state
   <item> <page>`.
9. **Tests** wait for events or states. The endings and the sweep as unit tests in
   `items/ready.rs`, each order of endings included; the rest through the server in
   `tests/items.rs`, `tests/probe.rs` and `tests/convert.rs`; the limit with rows written
   straight to the database.
10. **Documents**: server.md's Pages, Jobs, Grids, Events and From a file to a ready item,
    data-model.md, auth.md, core.md's list of calls.

## Decisions made here

- A page added to a processing item whose own files are all refused keeps the item, which
  then has the added page and no fields from a file (server.md, "Pages").

## State

Steps 1 to 10 are built, tested and described. `reshape` is checked in the handler, since
an operation declares one capability or alternatives: its security is `edit_items`, and
its row in auth.md says it needs `reshape` as well.

Reviewed once, on the extra-large model. Main was merged in after the slice was built.
What follows is fixed in one round and not reviewed again. Dropped: the sweep giving an
item its `thumbnails` again at each start while it waits for an added page (finished jobs
leave no row to tell by, and the job finds them made).

## Next step

1. Becoming ready is not an edit (data-model.md, "State"): pages that join a processing
   item as it becomes ready leave its changed date and changed by as they are. Only a
   joining to a ready item sets them. Test first, and say so in server.md, "Pages".
2. `thumbnails::unless_gone` asks only whether the item, or the added page, exists, as it
   did before, rather than reading every page.
3. `GET /api/items/{id}/pages/{page}` of an unknown page of a known item says that there is
   no such page, not no such item, in its message. Its code stays `not_found`.
4. Two requests at once that together would take one item past `ITEM_PAGES`: a test that
   one is refused with its uploads kept, and the other's pages are added.
5. server.md, stale: the `probe` bullet (failing for good refuses the item's own pages and
   goes on when an added one is left); `refuse_pages` "while the item is processing"; the
   `thumbnails` bullet (the item's own job leaves pending pages out); "Ready" and the
   events table (the notice, and an `item_refused`, name the device of the job that ended
   last, which is the adder's when an added page's did); "does nothing once the page has
   joined", true of `convert` only. And that a processing item left with pending pages
   alone answers no pages until it is ready.
