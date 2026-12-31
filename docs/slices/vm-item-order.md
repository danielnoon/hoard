# Slice: vm-item-order

- Track: core-collections, milestone M3
- Design areas: [core.md](../design/core.md#collections) ("An order changed by hand", "Filing"), [core.md](../design/core.md#a-selection) (rules 3, 4 and 7), [server.md](../design/server.md#arranging-and-filing-many) ("One collection's items", "Undo")
- Issues taken: none
- Model: large; tiles move before the library answers, while reads, notices, other reorders and the selection go on, and must end as the library has them

## Goal

A regular collection's items are put in another order by hand in its grid, by a drop or a
step, shown at once and undone exactly, and a selection made elsewhere is filed at a place in
that order.

## Acceptance checks

Against a real `hoard-server` with the `GatedClient` in a new `tests/item_order.rs`, unless it
says otherwise.

- [x] `place_items` of a selection of this grid moves the items before the one at `before`, or
  to the end with `None`, side by side in the order the collection had them, also when `before`
  is one of them. While the request is held at the gate, `tiles` already shows the new order;
  after the answer the grid's order is the library's.
- [x] `step_items` moves the selected items, or with nothing selected the item at `position`,
  `Earlier`, `Later`, `ToStart` and `ToEnd`, as server.md says, shown at once. Several steps
  given while the first is held end where the library's order ends, and no older order shows
  between the first step and the last answer.
- [x] `place_items` of a selection made elsewhere files it before `before`, in the order its own
  grid shows, with `out_of` taken out of that collection in the same request; items already
  here stay where they are.
- [x] `undo_filing` of each of these restores every position exactly, after a renumbering too,
  and for a filing with `out_of` in both collections. `Filed::count` is the items of the
  selection that moved, or were added or taken out, and not those renumbered.
- [x] A refusal reloads the grid, which puts the tiles back. With no answer the tiles are as
  they were before, `may_have_changed` is true and the grid is not `Failed`. When this
  device's own notice of the change came all the same, the grid reloads instead.
- [x] Answered `Refused`, with nothing sent and no tile moved: another place, a smart
  collection, another order than the collection's own, a search, "everything", a position that
  is a folder tile or not loaded, and `out_of` this collection. `TooMany` for such a selection.
- [x] Pure, in `grid/placing`: over random grids with pages missing and random moves in a row,
  every loaded tile is where a plain list of the same items has it, no item shows twice, the
  count stays, and putting back gives exactly the tiles there were.
- [x] The selection stays what it was through a reorder: the same items are selected, and
  `selected_in` finds them at their new positions. Read pages asked for before the call never
  overwrite the new order.
- [x] A step that has nowhere to go changes nothing and reloads nothing.

## Out of scope

- The order of a place's child collections, `place_children` and `step_children`:
  `vm-collections`, which uses the same moving of tiles.
- The drag, the drop's place between tiles, keys and toasts: `gnome-collections-drag`.
- A developer client's command: `collection-items-change` sends every `move`, and
  `items-file --before` a filing at a place.
- #440 (a move that lets a caller infer a hidden neighbour): the server's order code, which
  this slice does not change.

## Plan

1. **`grid/placing.rs`** (new, with `placing/tests.rs`), pure, on `Data`:
   - Moving the loaded tiles of a list: given the positions moved, in order, and the target,
     each loaded tile's new position is computed from the counts before it, and the pages are
     built again from the loaded tiles alone, never from every position. A position whose tile
     is not known is `Tile::Waiting` within its page; a page with none known goes. It takes
     the `ListKind`, for `vm-collections`.
   - `Placing`: the reorders out, the tiles and `asked_of` as they were before the first, the
     generation, whether a reload is wanted, and whether the library answered any.
2. **While a reorder is out** no page of items is asked for, an answer to one asked for before is
   dropped, and a reload this device's change asks for (`Reaction::ReloadNow`) waits. When the
   last is answered: if the library answered any, or a reload waited, the grid reads itself
   again once, in place; if none got an answer, the tiles are put back and `may_have_changed`
   is set. With nothing shown moved and nothing changed, neither. A reload by the app, a new
   order and a new search end the waiting and forget what was before: they are read at once,
   and the last answer reads the grid again if it still shows the collection's own order.
   The positions the selection keeps are forgotten as at a new order (`forget_positions`).
3. **What is shown.** The loaded tiles of the selection, found by their items. `Earlier` and
   `Later` are shown only when every item moved is loaded, since which is first and last is not
   known otherwise; the others move what is loaded, and the rest comes with the reload. Under an
   open viewer nothing is shown, and the grid catches up when it closes, as at an edit.
4. **`GridModel::place_items` and `step_items`**, `Step`, spelled as core.md has them, sent
   through `ItemStates::take_over`. `Refused` and `TooMany` are found at the call. A selection is
   *of this grid* when it was made in a grid of this collection, in this library, with no
   search, whichever `GridModel` that was: it is sent as `PATCH /api/collections/{id}/items`
   with `move`, `keep` and `before` or `to`, and any other as `PATCH /api/items` with `file`,
   `before`, `order` and `out_of`. The observers are told by `selection_edited` with the
   collections named, before the grid settles, so that it reloads once. A guard settles the
   grid as unanswered-and-to-reload when the sending panics.
5. **`Filed`** (`shell/filing.rs`): of a `file` with `before`, `moved` joins the `put` of `into`,
   left out when null; of a reorder, `put` with `moved`, and no undo when null.
6. **Tests first**: the pure rules and the random runs, then the server's.
7. **Documents**: core.md, "An order changed by hand" and "Filing" as built, with the rules of
   steps 2 to 4; the introduction of "Collections"; interaction.md, "Collections (M3)".

## Decisions made here

- A reorder that gets no answer puts the tiles back and sets `may_have_changed` (owner,
  2026-12-31; core.md, written with `vm-filing`).

## State

Built, 2026-12-31: every step of the plan, and every acceptance check passes on the
implementer's machine (`tests/item_order.rs`, the tests of `grid/placing`, one in
`grid/tests.rs` for a sending that panics, and those of `shell/filing.rs`). CI has not run on it.

Settled while building: `out_of` given with a selection of this grid is `Refused`, as is a
selection of another library; core.md says so.

Checked by the orchestrator, 2026-12-31: `tests/item_order.rs` 11 passed and
`--lib placing` 11 passed, run again here; the diff read against the plan, every changed
file accounted for; core.md and interaction.md match the code. The one sleep in the tests is
a poll with a deadline. Pushed as ae3a1c80; its CI run and the independent review are out.

For "Not verified": a search that takes over while a reorder is out has no test; the rules
under an open viewer and at the app's own reload are shown by pure tests only; no screen
uses any of it yet.

Open: gnome-screens.md says a step at the start or end "only gathers" the tiles, where
server.md, core.md and the code change nothing. For the owner.

Reviewed, 2026-12-31 (one pass, on ae3a1c80): three low defects and some hardening, all
listed under Next step. Filed instead: a range of a selection still unread when its
collection is reordered is read at its old offsets.

## Next step

The implementer fixes these, each with a test that fails before it, and reports:

1. **A lost reorder with a reload waiting** (`Data::reorder_ended`): when the last reorder
   ends with none answered and tiles were shown moved, the tiles are put back and
   `may_have_changed` is set *before* the waiting reload begins, so that a reload that
   fails leaves the order the library last gave. The reload is still made (acceptance check
   5: this device's own notice reloads the grid). Under an open viewer both wait for its
   closing, in that order. A reorder that panicked is treated the same. core.md, "While a
   reorder is out", says so.
2. **Nothing was sent** (`Inner::reorder`): when `items.await` fails, the tiles go back and
   `may_have_changed` is not set, since the library cannot have made the move.
3. **A filing from elsewhere with no answer** (`Inner::place_items`) sets `may_have_changed`
   only where the grid still shows its collection's own order, as `reorder_ended` does.
4. **Tests against the server:** the loss known first and the notice after it, the order
   check 5 names and no test runs; a reorder held at the gate with a viewer opened and
   closed; one held while the app reloads, sets a new order, and searches.
5. **Test support:** `lose_once` and `fail_once` match the method as well as the path.
6. **A kept selection summary** is not read again for a reorder the library answered, which
   changes no item's data.
