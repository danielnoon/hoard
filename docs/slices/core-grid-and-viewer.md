# Slice: core-grid-and-viewer

- Track: `backlog-core`, milestone M3
- Design areas: [core.md](../design/core.md) ("An item's state", "Editing an item", the grid and the viewer in "Bindings"), [android-screens.md](../design/android-screens.md) (the details' chips), [server.md](../design/server.md) ("Grids", the snapshot: read only)
- Issues taken: #192, #238, #241, #315, #319, #321
- Model: large. The hardest decision left is how a page read again is told apart into items that left, items that moved and reads made too early, while this device's own commands are out.

## Goal

Stepping through a grid in the viewer neither skips nor repeats an item because a loaded one left the list, folder tiles' counts follow the library, and neither fast stepping nor a panicking send leaves the viewer stuck.

## Acceptance checks

- [x] #315: in a tag's grid of more than 200 items with a viewer open, removing the tag from items while stepping forward shows every item of the run once, in order. (test in `tests/viewer.rs`, against the server)
- [x] #315: the same when another device takes loaded items out of the grid's place (moved to the Trash, the tag removed, marked triaged in the Inbox), and when an item is marked triaged in a search for `is:inbox`. (tests in `grid/departed/tests.rs`)
- [x] #315: an item found gone so is back at its place when a change brings it back (the tag added again). (test in `grid/departed/tests.rs`)
- [x] #315: a notice naming loaded and unloaded items keeps the loaded ones that left, and sets `may_have_changed` for the rest. An item that only moved (a grid ordered by Changed) departs from nothing and sets `may_have_changed`. (tests in `grid/departed/tests.rs`)
- [x] #315: the randomized test takes changes from another device to loaded items, and keeps every item of the run once and in order.
- [x] #192: an `items_changed` that touches a grid with children has the children's shown pages read again in place: the counts change, `tiles_version` rises, `may_have_changed` stays false, in a collection, a tag and the two top levels. A burst of 30 notices costs one read in flight and one after it for each shown page. A child added, gone or moved sets `may_have_changed` and leaves the tiles. (tests in `grid/data/tests.rs` and `tests/grid.rs`)
- [x] #238: a `collections_changed` from another device sets `may_have_changed` on a grid that shows a search, and on one whose search's first read is out once it is installed. (tests in `grid/data/tests.rs`)
- [x] #319: when the send of an edit panics, its command and those queued after it for the item answer `Failed`, what they showed is put back, and a later edit of the item is sent. (test in `viewer/tests.rs`)
- [x] #321: stepping through 250 items without waiting never has more than two item reads out, and ends `Ready` on the last item. (test in `tests/viewer.rs` or `viewer/tests.rs`, with `GatedClient`)
- [x] #321: a read begun before an edit was answered is still dropped when the read after it had to wait. (test in `viewer/tests.rs`)
- [x] #241: `grep -rn "issue #241" docs` finds nothing, and Android's details no longer promise `filter_alt`.
- [ ] The tests of the files touched, `cargo clippy -p hoard-core --all-targets --all-features` and `cargo fmt --all --check` pass; CI passes on the pushed head.

## Out of scope

- Under a viewer, a change to an item the grid has not loaded, an item that arrives, and one that moves in the order: `may_have_changed`, as now, and pages read afterwards may be shifted. Accepted by the owner (2026-12-28) and listed in core.md.
- A page read between the library's change and its notice: it is read again once the departure is found, and a step onto it in that moment may show the item after.
- A grid with no viewer open: another device's removal shows the pill, as now.
- Any change to the server, the bindings' types or an app's code.
- Trying a refused local connection again (#321's other way).

## Plan

Test first, a commit for each issue. The small ones come first.

1. **#241**: documents only. An item's `collections` are the regular ones it is filed in (`hoard-api`, `Item::collections`); a smart collection is a query and is never among them. Take the sentences on it out of android-screens.md, say this in core.md where `Details` is described, and touch no code.
2. **#319** (`viewer/mod.rs`). A guard in `send_edits`, as `states::Sending`: dropped with the queue still its own, it takes the queue out, lets the state show the last read again with a new read asked for (as `answered` does for a failure), and answers each edit `EditError::Failed`. It must not panic while unwinding: a poisoned lock is left, and what it calls is inside `catch_unwind`, as there.
3. **#321** (`viewer/mod.rs`). At most two reads of the item are out per viewer (`READS_OUT`, as the grid's `IN_FLIGHT`). `settle` counts them. A read wanted while two are out waits, and the one that then starts is for the item shown at that moment. `Data::reads` rises when a read is wanted, not when it starts, so that an answer to one begun before an edit's answer is dropped as now. A read's end, by a panic too, gives its place back and settles again.
4. **#238** (`grid/data.rs`). `Notice::Collections` touches a grid that shows a search too, and `note_notice_during_search` no longer leaves it out.
5. **#192** (`grid/data.rs`, `grid/mod.rs`). An `items_changed` that touches the place, met without a reload, marks the children's pages as no longer fresh, so that `plan` reads the shown ones and those beside them again and any other when it is next shown. A page whose read is out is marked for one more, as `refresh_again` does. In the generation that learned the list, an answer for a page still held is stored in place when its children are the same by id, in order, and the count is the expected one; otherwise, or when it fails, the old tiles stay and `may_have_changed` is set. `Collections` and `Tags`, which have no items, do nothing else at an `items_changed` from another device; `Collection` and `Tag` treat their items as now.
6. **#315** (`grid/departed.rs`, `grid/data.rs`, `grid/mod.rs`), with a viewer open:
   - **The notice.** The loaded items it names have their pages read again; when it names others too, `may_have_changed` is set besides. (Today one unloaded item sets it and nothing is read.) Which items were named is kept until their page has answered.
   - **One page at a time, the lowest first**, so that each is asked for at an offset that counts what was found before it. A page of the run that answers with an unexpected total meanwhile is not kept, and is asked for again once these reads are done.
   - **The answer.** The items of the held page that it lacks have left when all of these hold: each was named; the rest are there in their order, followed only by items not on the held page; and the total is lower than the expected by at least as many. They are then `Departed` at their positions, and the count of departures rises. When they do not all hold, `may_have_changed` is set and the held page stays, as now. When nothing is lacking the page is stored, as now.
   - **A departed item found so** is marked as found: which change took it out is not known. A command of this device's on it never brings it back by itself (`comes_back` is false), but makes `in_doubt` true as one that may. A notice that names it, or a command on it answered well, has its page read again, and `regroup` finds it there if it is back. It stays departed over a reload under the viewer (`keep_or_forget_departed`).
   - **Pages stored from an answer with an unexpected total** (before the notice came) are remembered, and are read again when a departure is found.
   - Everything else about the departed (`lay`, `library_range`, `tile_after`, `close_viewer`) holds as it is.
   - The model of `grid/departed/tests.rs` (`World`) learns changes by another device: to a loaded item, with its notice delivered in any order against the reads and this device's commands.
7. **Documents.** core.md: "The grid under the viewer" in "Editing an item"; the bullets of "A grid under an open viewer", with the new rule, and the last one ("What the core cannot tell has left") reduced to what is still not followed, without the reference to #315; "What may have changed" (children's counts, `collections_changed`); the viewer's reads; an edit whose send panics.

## Decisions made here

- 2026-12-28, #315: under a viewer every loaded item that a change takes out of the list keeps its place, whoever changed it. Unloaded, arriving and moving items stay a documented limit, and the issue closes. (core.md, "An item's state")
- 2026-12-28, #192: folder tiles are read again in place at a change of items; the pill is for tiles added, gone or moved. (core.md, "What may have changed")
- 2026-12-28, #241: closed with no code, since an item is only ever in regular collections. (android-screens.md)

## State

Approved by the owner, 2026-12-28, from the draft shown before the slice began.

- Step 1 (#241): done, documents only.
- Step 2 (#319): done.
- Step 3 (#321): done.
- Step 4 (#238): done.
- Step 5 (#192): done.
- Step 6 (#315): done, with its documents.
- Step 7 (documents): done, each with its issue.

Reviewed once (extra-large model), 2026-12-28; CI on 9799a50d failed only on the test of point 1. Scope: every file changed is the plan's, or a test of one.

Dropped from the review: a read that panics as the latest wanted leaves the viewer `Loading` until `retry()`. It is older than the slice, and Try Again mends it.

## Next step

The implementer mends what the review found, test first; then the orchestrator checks, pushes and closes.

1. `viewer/tests.rs`, `a_read_that_panics_gives_its_place_to_the_next`: the third read can take the second panic, and the viewer then stays `Loading` (CI, and 6 of 71 runs here). Gate the reads so that the two that panic are the two earlier ones. Shown by 500 runs of the built test.
2. `grid/departed.rs`: a page's read again that is out when a lower item leaves takes the page's first item, named, for departed. Reproduced by the reviewer on a grid of 420 shown at 0 to 20, all read, `look(150)`: `named(200, OTHER); follow(); other(3, trashed); notice(); read_all(); finish()` ends with 200 departed and not 3. An answer to a read asked for before a lower page came to be waited for says nothing of who left: read it again in its turn.
3. `grid/departed.rs`: a page read again whose total is not the expected one while other pages wait to be read again is not judged yet: no pill, read again after them. Reproduced: `two_of_three(All)`, `other(150, trash)`, `named(3, OTHER)`, `follow()`, `notice()`, `read_all()` leaves `may_have_changed` set.
4. `grid/departed.rs`, the notice taken for an earlier command's late one (`accounted`): a later edit of this device's on the same item is ignored while its page is not fresh, and the pages after are one off. A notice may be taken for a command's once, and only for that command's own; when it cannot be told, the page is read again.
5. `grid/departed/tests.rs`, `check()`: assert that there is no pill after another device's changes too, wherever core.md promises none (its stated limits left out one by one, each named in the model). Add to the model an edit by another device of an item it does not take out, and reads that are out when a lower item leaves. Run it once over some 10,000 seeds.
6. A page both to be read again and `failed` must not hold back the pages put off.
7. `viewer/tests.rs`, `Fixture`: remove its directory at its end.
