# Slice: vm-viewer-run

- Track: item-states, milestone M2
- Design areas: [core.md, An item's state](../design/core.md#an-items-state) ("The
  grids, with no viewer open", "A grid under an open viewer"), and the grid's and the
  viewer's paragraphs under [Bindings](../design/core.md#bindings); the server's snapshot
  in [server.md, Grids](../design/server.md#grids)
- Issues taken: #297, #191
- Model: large. A page read, a command's answer and the command's notice arrive in any
  order, and the grid must place every item right in each

## Goal

Going through a grid in the viewer while moving items to the Trash, restoring them or
marking them triaged skips no item and shows none twice, and the grid behind has caught up,
without a pill, once the viewer closes.

## Acceptance checks

Unit tests are of `grid::data` alone; integration tests run against a real server on a
scratch library.

- [ ] Integration: over 250 items in All, a viewer moves several items of the first page
      to the Trash, then steps on into pages not read before: every other item comes once
      and in order, `position` and `count` never move, and `may_have_changed` stays false.
- [ ] The same for a mark in the Inbox, for a restore and a delete in the Trash, and for a
      mark in a search in the Inbox scoped to it (unit tests may show the last two).
- [ ] Integration: an item that departed and is stepped back to is `Trashed`, `Gone` or
      `Ready` as core.md says; after its undo it is in the run at its position and later
      pages are read at the right place.
- [ ] Unit, over every order of the events: with a leaving command out, the library's
      change, a page read computed before or after it, the notice and the answer, in each
      order they can come, end with the same tiles at the same positions.
- [ ] Unit: a randomized test, its seed printed on failure, of many commands, undos, page
      reads, evictions and refreshes against a model of the library, ends each run with
      the departed at their positions, every other item once and in order, and no pill.
- [ ] A command that fails after the library's notice of it was left alone is met as
      another device's change is.
- [ ] Integration: when the last viewer is dropped the grid reloads by itself, keeping
      what is shown until the new tiles answer, holds what the library holds, and
      `may_have_changed` was never true. With another viewer still open it does not
      reload.
- [ ] Integration: `tile_after` is the tile the grid then holds for the item viewed: for
      an item after the departed, for one departed, for the last one departed, in a
      collection with children; `None` when the grid will hold no item, for a viewer of
      one item, and until the counts are known.
- [ ] Integration: a grid with no viewer, holding an item another device had already
      moved, reloads at the command's answer though no notice came of it.
- [ ] #297: a reload of this device's own change, at once or waiting, keeps a search's
      failure with `SearchAnswer::Failed`, and the place is read once the search ends.
- [ ] #191: a page's read again that fails sets `may_have_changed`.
- [ ] core.md says what is built.

## Out of scope

- What core.md lists as not followed: a change the core cannot tell takes an item out, an
  item that moves (a grid ordered by Changed), an undo into a grid that does not hold the
  item as departed, another device's changes. Issue #315 stays open.
- An app using `tile_after`, or any button: `gnome-trash-inbox`.
- Issue #192 (child tiles' counts).
- The server: used as it is.

## Plan

All of the logic goes into `grid/data.rs`, or a file beside it (`grid/departed.rs`), as
methods of `Data` with no I/O, since only there can every order be tested. `grid/mod.rs`
and `viewer/mod.rs` only carry it.

**Words.** The *run* is the grid's items as the viewer goes through them, by position:
what `List::total` and the pages of `items` are. The *library's offset* of a run position
is that position less the departed before it.

1. **What a grid holds** (`Data`):
   - `departed: BTreeMap<u64, Departed>` by run position: the item's id and tile, and what
     is known of its state from this device's commands (in the Trash, triaged, deleted).
   - `commands`: per item, this device's commands not yet answered, and whether a notice
     of it was left alone meanwhile.
   - `departures: u64`, counted at every departure and return.
   - `held: BTreeSet<u32>`, pages not to ask for until a command is answered (step 4).
   - A generation (`begin_generation`) empties `held` and keeps `commands`; it keeps
     `departed` when a viewer is open and the order stays, and empties it otherwise
     (replanned, decision 0091). A page kept over it is `placed`: its tiles are still at
     their positions of the run, so an item on it departs as one read in this generation.
     The first read is dropped while a command that may change its total is out, for an
     item loaded or departed. An answer that holds a departed item, or a first one too
     short for one, corrects the departed (`regroup`) and is asked for again.
2. **What takes an item out, and back.** By what the grid shows: every item not in the
   Trash (All, a tag, a collection, and a search but one in the scope of the Inbox): out by
   `MoveToTrash`. The Inbox and a search in its scope: out by `MoveToTrash` and
   `MarkTriaged`. The Trash: out by `Restore` and `DeleteForGood`. A departed item keeps
   its state up to date with each command answered well and comes back when it belongs
   again: in the Inbox, one triaged and then trashed does not come back by `Restore`
   alone. Nothing comes back into the Trash's grid, since an item trashed again is newer
   than the grid's snapshot; nor does a deleted item anywhere.
3. **Being told.** `states::Observer` gains `taken(library, item, change)`, called by
   `ItemStates::take` before the command can be sent, with nothing to do for a viewer. A
   `grid::Inner` is an observer, added when the model is made (so before any viewer of
   it), for its own library and device; nothing once `stopped`. The grid keeps its own
   account of the commands out, under its own lock, because an answer and a notice must
   be told apart in one step; it does not ask `ItemStates`.
   - An answer, well, with a viewer open, for an item this generation has loaded
     (`fresh`) and that the change takes out: it departs. For a departed item: its state
     is updated, and if it belongs again it returns, and its page, if loaded, is read
     again in place, which finds an item that did not come back where it was (a grid
     ordered by Changed) and sets `may_have_changed` then.
   - An answer, well or `Gone`, with no viewer open, for an item loaded in this
     generation that the change takes out: the grid reloads as at a notice of this
     device's (`ReloadNow`).
   - An answer, well, for an item not loaded in this generation, while the first reads
     are out: those reads may be from before the change, so one more reload waits for
     them (`reload_pending`).
   - Any other answer, if a notice of the item was left alone: that notice is met now, as
     step 5 meets one that is not left alone.
   - Every answer lets the pages in `held` be asked for again.
4. **Reading around the departed.** `Job::Page` carries the offset and limit to send: for a
   page of items, the library's offset of its first position, and its 100 less the
   departed in it (at least 1, what is over being left out when the answer is laid).
   `read_page` sends those. An answer is laid at the page asked for, not at
   `answer.offset / PAGE`: the departed at their positions, the answered items in order
   around them, `Waiting` in a gap an answer too short leaves before a departed item. A
   page of departed items alone is a page, not an empty one. The answer's total is held
   against `total` less the departed. Dropped, and asked for again, is an answer
   - asked for before the latest departure or return (the job carries the count): at once.
     A failure is met as a failure whenever it was asked for;
   - whose total disagrees while a command is out that would take out an item loaded, or
     bring back one departed: the library may have made the change and not answered yet,
     and the items would be laid one place off. Its page goes into `held` until the next
     answer to a command. **core.md does not have this case; it is added.**

   A page dropped stays in `refresh` if it was a read again.
5. **The notice.** For an `items_changed` of this device with a viewer open, that touches
   the place: leave out of its items each one departed, and each one loaded that a command
   out would take out, noting that it was left alone. None left: nothing changes. Some
   left: met as today, for those. A returned item's late notice is met as today too: its
   page is read again and is found the same. `note_during_search` still sees every notice.
6. **The last viewer dropped** (`close_viewer`): with items departed, they are taken out:
   the loaded tiles move up to the library's offsets (`Waiting` where one is not loaded),
   `total` falls by their number, `tiles_version` rises, and the grid reloads as at a
   notice of this device's, in the same change of the data, so that no state between is
   announced.
7. **`tile_after`** (`ViewerState`, after `tile`): the children, plus the lesser of the
   library's offset of the position and the last item the library has; `None` where there
   is none. `Peek` gives it. A departure changes nothing of `GridState`, so it sets
   `nudge` for the viewers to follow. The grid is told of an answer before its viewers, so
   a command's future answers with every viewer's `tile_after` right.
8. **#297**: one helper for the reload of this device's own change, used by `ReloadNow`,
   by `reload_pending` in `mutate` and by steps 3 and 6: it begins the generation and keeps
   a search's failure over it, as `drop_refused_order` does. The place is then read when
   the failure goes: with the search ended, or a new one's read begun.
   **#191**: in `answered`, a read again that fails once the list is learned sets
   `may_have_changed`.
9. **The apps**: `ViewerState` built by hand in both apps' tests gains `tile_after`.
   Nothing else.
10. **Tests**: `grid/data/tests.rs` (or `grid/departed/tests.rs`) for steps 2 to 8, test
    first, with a small model of the library: a list it changes, and the range and total it
    answers. The randomized test draws from a small generator written in the test, seeded
    from fixed seeds: no new dependency. `tests/viewer.rs` and `tests/grid.rs` for the
    integration checks, holding requests with `GatedClient`.
11. **`docs/design/core.md`**: "An item's state" says all of it is built, and gains what
    the plan settles: a disagreeing total while a command is out (step 4), a notice left
    alone whose command then fails (3), the page read again at a return (3), what comes
    back (2), an answer while the first reads are out (3). The grid's paragraphs under
    Bindings (the loader, "What may have changed") and the viewer's (`tile_after`,
    "Following the grid") follow, with #297's and #191's rules.

Kotlin is not built here: the CI job `android` builds it and runs its tests.

## Decisions made here

- #297 and #191 are taken, #192 is not (owner, 2026-12-23).
- A reload in the same order under an open viewer keeps the departed (owner, 2026-12-23,
  decision 0091).

## State

Approved by the owner, 2026-12-23. All steps are built, with their tests and `core.md`.
Beyond the plan: a page is also held while a leaving and a returning command are both
out, whatever its total (their changes hide each other in it); the observers are told
`Failed` when the task that sends an item's commands panics, so that no grid counts a
command as out for good; a page with an item whose command is out is not evicted.

Orchestrator, 2026-12-23: the diff was read against the plan; every changed file is
accounted for, and the three additions above are accepted. The review has run (one pass,
extra-large model, on 0775b8dd; by reading only): no blocking defect; its findings are the
round below.

The round, 2026-12-23: item 2, the tests of item 3 and the grid's part of item 1 are
built, with their part of `core.md`. Beyond the round's words: the grid remembers the
items whose command was answered well (`Data::accounted`), since the notice can come after
the reload the answer began and would show the pill.

The question of what a viewer steps to after a reload is answered (owner, 2026-12-23): a
reload in the same order keeps the departed at their places. Decision 0091 and `core.md`
("A grid under an open viewer") are written to it. The owner had it land in this track,
with no pull request of its own.

It is built, 2026-12-23, with its tests, `core.md` and the plan's step 1. What a stray is
shrank with it: an item held through a same-order reload has its position, so it departs
without a reload; only one held in another run (before a new order or search, or a reload
with no viewer open) is a stray. That leaves one skip: a command still out when the viewer
closes or the grid reloads without one, answered after a viewer is opened again, closes
the run up by its item.

The part built after the replan has had its own review (one pass, extra-large model, by
reading, on 2fe82a64): no blocking defect; its findings are the round below.

## Next step

The implementer builds this round, test first where there is behaviour; then the
orchestrator pushes, reads CI and closes the slice.

1. In the Trash's grid, an undo answered while a reload's first read is out asks for its
   stale page as a refresh, which is compared with the old tiles and shows a pill for this
   device's own change. A return asks for its page again only when that page was read in
   this generation; a stale one is read anyway.
2. The tests' model of the Trash puts an item trashed again at its new end, as the library
   does, so that the test of item 1 fails without its fix.
3. A named test each, failing without the rule: the late notice of a command answered well,
   coming after the reload its answer began with a viewer opened meanwhile, shows no pill
   (`accounted`); the notice of a command that takes nothing out, for an item of a page not
   read again yet, coming before the answer, shows none either.
4. `core.md`: the notice paragraph also names an item of a page not read again yet with any
   command out; the stray paragraph's last sentence says "has not read in this
   generation" where it says "holds no more".

Dropped: pruning `accounted`. It grows by one id for each item acted on by hand, lives as
long as the grid, and an entry removed too early shows the pill it is there to prevent.

Left as they are: a departed item on an evicted page with `Restore` and `MoveToTrash` both
out, and a returned item's late notice after its page was evicted; they are in issue #315.
