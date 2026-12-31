# Slice: vm-selection-commands

- Track: core-selection, milestone M3
- Design areas: [core.md](../design/core.md#a-selection) ("The commands", rules 3, 9 and 10; "An item's state"; "Bindings" for `ShellState`), [server.md](../design/server.md#many-items-at-once) and [Trash](../design/server.md#trash), read only
- Issues taken: none
- Model: large; the order in which commands on one item and over a selection are sent, and what each does to a run under an open viewer

## Goal

The core changes the state of a whole selection, undoes exactly that, deletes a selection
of the Trash for good, and marks one item or many sensitive, in order with every command on
one item and with the grids right afterwards.

## Acceptance checks

- [ ] `change_selected`, for each of the six `StateChange`s, changes a selection of items and
  one of everything less some, in All, the Inbox, the Trash, a tag, a regular and a smart
  collection and a search, against a real server; it answers a `Changed` whose `count` is
  what the library changed, and items added after the grid was read are not changed.
- [ ] `undo` puts back exactly the items changed: one already in the state asked for before
  the change stays in it. Of a `Changed` that cannot be undone it answers `Failed` and sends
  nothing.
- [ ] A command taken while a range is still being read waits for it, though the selection has
  ended or its grid is gone. A read that failed is tried once more, and then the command
  answers `NoAnswer` and sends no change; a range that is given up leaves what was loaded to
  be acted on.
- [ ] A selection of `TooMany` answers `TooMany` with nothing sent; "everything" of a smart
  collection whose query is another by now answers `ResultChanged`, with nothing changed.
- [ ] A command over a selection is sent once every command taken before it in that library is
  answered, and those taken after it wait for it; commands on two different items still do
  not wait for each other. A dropped future cancels nothing, and a panic in a send fails
  what waited and leaves later commands working.
- [ ] With no viewer open a grid shows the change at the answer, also when no notice comes.
  Under an open viewer it is met as another device's: loaded items that left keep their
  places, and the grid catches up when the viewer closes.
- [ ] `set_sensitive` on a device that does not see sensitive items takes the item out of
  every grid, its selection included, and departs it under an open viewer, whose state is
  then `Gone`; on one that sees them nothing leaves, and the tile and `ViewerItem::sensitive`
  follow.
- [ ] `delete_selected_for_good` answers once the library has taken it, `emptying` follows the
  job, and the items it did not name stay.
- [ ] When a `purge` job ends, well or not, a Trash's grid reads itself again in place, and
  `unseen` is right after it.
- [ ] `show_sensitive` turns the device's switch; `ShellState::sensitive_granted` and
  `shows_sensitive` follow `GET /api/me`, and every grid and count reloads.
- [ ] Both apps build and behave as before.

## Out of scope

- Edits over a selection, their undo and the summary: `vm-selection-edits`.
- Everything an app shows: `gnome-selection-actions`, `gnome-sensitive`.
- Commands of the developer client: `items-change`, `trash-delete`, `item-change
  --sensitive` and `device-change --shows-sensitive` are there already, so the roadmap
  line's "their commands in the developer client" needs nothing more.

## Plan

1. **`states.rs`, the order.** The queue is the library's, no longer an item's: commands in
   the order taken, each on one item or over a selection. One is sent when no unanswered
   command before it is on the same item or over a selection, and one over a selection when
   none is before it. `empty_trash` stays outside. Observers go on being told `taken` and
   `answered` of one item's; a new call tells them the answer of one over a selection (the
   change, and what the library answered). Panics and drops as today, for the command that
   panicked and those that waited for its item, or for it.
2. **Naming a selection.** `Selected` (grid/selection.rs) gains what the library needs: the
   client, and for "everything" the grid it is of (`hoard_api::Within`, with the smart
   collection's query and the `utc_offset` its pages were read with), the sort in force and
   the snapshot of the last first read that answered. After a new order that has not
   answered yet that is the old order's, which names the same items. `selected()` is `None`
   for "everything" until the place itself has been read once.
3. **The ranges of a `Selected`.** A range's read is shared by the grid and every `Selected`
   that holds it: whoever needs it first makes it, the others wait, its answer is kept and a
   failure is not. A command resolves its `Selected` in its turn: the ranges that failed, or
   that fail while it waits, are read once more under rule 3's proof; then `NoAnswer`. The
   grid that still holds such a range gives it up in the same way.
4. **`ShellModel`** (`shell/mod.rs`): `change_selected`, `undo`, `delete_selected_for_good`,
   `set_sensitive`, `show_sensitive`; `StateChange`, `Changed` and the two new cases of
   `StateError` as core.md spells them. An `undo` of nothing answers 0 and sends nothing.
5. **Who sees sensitive items.** `Change::MarkSensitive` takes an item out of every grid but
   where the device sees sensitive items. Each read of `GET /api/me` notes that for its
   library in `Shared`, in memory; until one has, a device is taken not to see them, which is
   how it starts, and the rule that a departed item an answer holds is departed no more puts
   a wrong guess right. `grid/departed.rs`: `Holds::loses_by` and `gains_by` and `ItemState`
   learn it.
6. **The grids at an answer over a selection.** No viewer: reload as for one item's command,
   when the grid holds, loaded, an item changed that the change takes out, or when the
   library answered no list; while the first reads are out one more reload waits for them,
   and a search's first read is read again. Under a viewer the notice does it.
   `grid/departed/tests.rs`'s world gains a change over several items as an event, and its
   random sequences include it.
7. **The end of a `purge` job** on the grid's stream reloads a grid of the Trash as this
   device's own change does.
8. **`ShellState`** gains `sensitive_granted` and `shows_sensitive`, false until read.
9. **The apps**: the exhaustive matches and literals over what changed, with no new words: a
   `TooMany` or `ResultChanged` cannot reach them yet.
10. **Tests** first: the order in `states.rs` over a gated client; against a server in
    `tests/selection.rs`, `tests/shell.rs` and `tests/viewer.rs`.
11. **Documents**: core.md, "The commands" as built, and "An item's state" where the queue and
    the leaving are described.

## Decisions made here

- None beyond the design.

## State

Approved by the owner, 2026-12-30, ahead of `vm-selection`'s close. Built, every step of the
plan. The tests of the core's library, its lints and those of the GNOME app pass locally; the
full check has not run. On a device that does not see sensitive items the undo of
`MarkSensitive` changes nothing, since the library passes over what the device does not see.

finish-slice, 2026-12-30, on 3aa9294e:

- Step 1: the orchestrator ran `--test selection` (16 pass) and the unit tests of `states`,
  `grid` and `shell` (180 pass). Android's build is CI's to show.
- Steps 3 and 4 done: every changed file is the plan's. That `MarkSensitive` has no undo where
  sensitive items are not shown is the design's (interaction.md, "Marking sensitive").
- Step 5: the review ran and found no blocking defect. What is to be fixed is under Next step. A smart
  collection's "everything" named with a query its items were not read by is an issue of its
  own: it needs the library's answer to say more.

## Next step

The implementer fixes what the review found, and commits:

1. **The reload at a `purge` job's end is not shown through the stream.** In
   `a_selection_of_the_trash_is_deleted_for_good_and_the_rest_stays` the deleted item's own
   notice reloads the grid, so the test passes without the arm for `purge` in
   `follow_events`. Make it fail without that arm (the job deletes only what the device does
   not see, or its notice is held back), and show the catch-up after a viewer closes.
2. **core.md contradicts itself**: "Emptying" says the Trash's grid needs nothing at an
   emptying's end; a page held for a command waits "30 seconds at most", which a command
   behind one over a selection can pass; and "An item's state" says a selection needs nothing
   changed there.
3. **A departed item stays departed** (`Data::selection_answered`) when a change answered with
   no list brings it back while a command of its own is out: ranges read under that viewer
   are a place off until it closes. Fix it when that is small, with a test; otherwise say in
   core.md that it is so until the viewer closes.
4. **Tests missing**: a range whose read fails while a command waits for it is read once more
   (rule 3); the random sequences of `grid/departed/tests.rs` also make a change over a
   selection while a command on one item is out or queued behind it.

Then the orchestrator pushes, reads CI, and closes the slice.
