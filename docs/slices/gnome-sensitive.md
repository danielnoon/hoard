# Slice: gnome-sensitive

- Track: gnome-selection, milestone M3
- Design areas: [gnome-screens.md, "Marking sensitive"](../design/gnome-screens.md#marking-sensitive), and
  what it says of sensitive items in "The grid" (the badge), "The tile's menu", the viewer's "Header" and
  item menu, "The action bar" (More Actions), "What follows a selection's action" to "More items than have
  an Undo", "Its grid" of the Trash (issue #316), "Empty Trash" and "Preferences";
  [interaction.md, "Marking sensitive"](../design/interaction.md#marking-sensitive);
  [core.md, "A selection"](../design/core.md#a-selection) (`set_sensitive`, `show_sensitive`, `unseen`)
- Issues taken: #316
- Model: medium. The hardest decision left: none of design; the widest change is telling a mark that hides
  the item from one that does not, whose rule step 1 gives.

## Goal

A person who may triage and sees sensitive items on this computer can mark an item or a selection sensitive
or not, sees which items are marked, turns sensitive items on for this computer in Preferences, and an
admin is told of a Trash that holds only what they do not see, and can empty it.

## Acceptance checks

Tests:

- [ ] What a tile, a selection and the viewer offer, for each run (Inbox, Trash, elsewhere), role, whether
      sensitive items show here, and what is known of the items (sensitive, not, mixed or unknown).
- [ ] Every toast, question and failure of the design for 1 item (with a name and with none) and for 12:
      text, button, whether it stays; the `BeyondUndo` questions; which question a selection asks, `TooMany` first.
- [ ] A mark and an unmark dim nothing and are kept nowhere as leaving.
- [ ] When sensitive items stop showing, a standing toast of a mark with Undo or Try Again goes, one answered
      later has no button, and toasts of other actions stay.
- [ ] The viewer's entry is the opposite one as soon as a mark is sent, back after a failure, and what the
      item says once it has been read so; a triage sent meanwhile stays masked.
- [ ] #316: the count, the row's end, the page and the question's body, for a Trash of 0 and of 214 items
      with and without hidden ones.
- [ ] The switch: absent without the grant; unavailable from the press to the state that says it; put back
      on a failure; a state with the old value meanwhile does not move it.

Seen in the real app over a scratch library, under a nested compositor (step 8), each with a screenshot:

- [ ] Preferences: Show Sensitive Items turned on and off reloads the grid and the sidebar's counts; with the
      server stopped it goes back and the toast says so; the group goes when the grant is withdrawn by another device.
- [ ] Seeing them: one item marked and unmarked from a tile and from the viewer, with its toast and Undo, the
      badge on the tile and the mark in the viewer's header following without a reload by hand; the badge beside
      a video's own badge and a selected tile's check mark, at the smallest tile size.
- [ ] Seeing them: a selection marked and unmarked by More Actions and by a selected tile's menu; the entries
      for all marked, none marked, mixed, and after Select All; the toast, its Undo and Ctrl+Z.
- [ ] Not seeing them, granted and turned off, and not granted: no mark entry in the tile's menu, the viewer's or a
      selected tile's, and no More Actions. Turning the switch off with a toast of a mark standing takes it down.
- [ ] More Actions at 1200, 620 and 360 sp: opens upwards, and is absent in the Trash.
- [ ] #316: a Trash of hidden items alone, and of both: count, page, button and question; Empty Trash… empties
      it and the page becomes "Trash Is Empty".
- [ ] With the server stopped: the failure toast for one item and for a selection, Try Again after it is back.
- [ ] Triage, Move to Trash, Restore and Delete Permanently… of one item and of a selection are as before.

- [ ] CI's run on the pull request passes.

## Out of scope

- Granting sensitive items to a person: Library Settings (`gnome-library-settings`' slices).
- Combine Into One Item in More Actions: `gnome-combine`. Details and its button: `gnome-selection-details`.
- #456 (tiles that may stay dimmed), #458 (Escape and a standing toast), #422, #454: open issues, unchanged.
- A `BeyondUndo` or `TooMany` grid in the running app: functions and their tests alone.

## Plan

**Replanned on 2027-01-01** ([decision 0215](../decisions/0215-marking-sensitive-is-offered-only-where-sensitive-items-show.md)):
the steps below are as first approved and built. What they say of someone who does not see sensitive items
(`HideAsSensitive`, `hide_as_sensitive`, "Mark as Sensitive…", `sensitive_question`, the three-way `Sight`) is replaced
by "Next step".

Everything is in `crates/hoard-gnome`; the core and the library have what this needs. A defect found in them is
a question, unless it is a line or two.

1. **What is offered and what leaves** (`item_states.rs`).
   - `Sight { Sees, TurnedOff, NotGranted }`, `Sight::of(&ShellState)`: `Sees` needs `sensitive_granted` and
     `shows_sensitive`. `NotGranted` by default. Kept beside `abilities` wherever those are (`Content`, `GridPage`,
     `ViewerPage`), set in `Window::shell_changed`.
   - `Change` gains `MarkSensitive` (by someone who sees: the item stays), `HideAsSensitive` (the same request by
     someone who does not: it leaves every run but the Trash's) and `MarkNotSensitive`. `undo`: the first and last
     are each other's; `HideAsSensitive` has none. `StateChangeAsked` gains the same three.
   - `StateActions` gains `mark_sensitive`, `hide_as_sensitive` and `mark_not_sensitive`. `offered(run, abilities, sight, known:
     SelectedSensitive)`: none in the Trash or without `triage`; `Sees`: mark unless `All`, unmark unless
     `None`; otherwise hide alone. One tile passes `All` or `None` by `GridItem::sensitive`; a selection passes
     `SelectionState::sensitive`. Where only the other actions matter (keys), the argument changes nothing.
   - `leaves`, `Leaving::out` and `Selections::out` follow. A mark that leaves no run is not kept in `Leaving` or `Selections`.
   - `send` maps the first two to `ShellModel::set_sensitive(id, true)` and the last to `false`; for a selection,
     `StateChange::MarkSensitive` and `MarkNotSensitive`.
2. **The words**: `done_toast`, `failure_toast`, `delete_question`'s like `sensitive_question(name, sight)`; in
   `selection_actions.rs` `done_toast` (given the `StateChangeAsked`, since a hide says nothing, not even for a count of 0), `failure`, `question`, and
   `sensitive_question(count, sight)`, which a hide always asks and which takes the place of `BeyondUndo`'s. `TooMany` comes before any
   question, as now. Responses "Cancel" and "Mark as Sensitive", `ResponseAppearance::Default`.
   Try Again sends without asking.
3. **The menus** (`grid/tile_menu.rs`): `state_section` has, between Mark as Triaged and Move to Trash, three entries
   without a key: `mark-sensitive` "Mark as Sensitive", `hide-as-sensitive` "Mark as Sensitive…", `mark-not-sensitive` "Mark as
   Not Sensitive". Three actions, because the viewer's menu is made once and shows entries by `hidden-when`.
   `GridPage` and `ViewerPage` get the actions as they have `trash`; a hide goes by a question as Delete Permanently…
   does (`PageEvents::ask_delete`, `ViewerPage::change_state`), then dims, or in the viewer advances.
4. **The action bar** (`action_bar.rs`): More Actions, a `gtk::MenuButton` packed at the very end, `view-more-symbolic`, tooltip "More
   Actions", `gtk::ArrowType::Up`, its menu made from what is offered each time that changes, its actions calling `on_action`. There
   while any of the three is offered; unavailable when the others are.
5. **The marks**: in `grid/tile.rs` an image at the top end, `view-conceal-symbolic`, on the style of
   `hoard-tile-badge` but round, as the mockup draws it, shown by `GridItem::sensitive`, with "Sensitive" in what the tile tells a
   screen reader, where the badge's text already is or in the same manner as the selected mark's. In the viewer a `gtk::Image` after Back,
   tooltip and accessible label "Sensitive", while `ViewerItem::sensitive` is `Some(true)`, whatever `sight` says.
   `Acted` keeps the last sensitive command apart from the other one: while it is there the entry offered is its
   opposite; it goes when it fails, when another item shows, and when the item read says what it asked for.
6. **Preferences** (`preferences.rs`, `application.rs`): a group "Sensitive Items" after Library with the
   switch row "Show Sensitive Items", "On this computer". `Preferences::show_sensitive(granted, shows)`, called when the dialog
   opens and at each shell state. A press calls `ShellModel::show_sensitive`; the row is unavailable until a state says
   the value asked for, or the call fails: then it goes back and the dialog's own toast says "Couldn't change whether
   sensitive items are shown". What decides is a small struct without GTK, with the tests.
7. **The Trash, #316** (`grid/view.rs`, `grid/place_row.rs`): from `GridState::unseen`. `trash_end`'s `empty` is a counted 0 with nothing unseen; the count is "214
   items, and hidden items" or "Hidden items" (the narrow form drops nothing: the row lets the count go when it does not fit); `page_for`
   gives a page "Nothing to Show", "The Trash holds only sensitive items, which are hidden", `user-trash-symbolic`;
   `empty_trash_question(unseen)` adds "This includes sensitive items, which are hidden." `Question.body` becomes a
   `Cow<'static, str>` if it must.
8. **Seeing it**: as `gnome-selection-actions` did, with Weston, Xwayland and an XTEST driver. Its scripts are gone with a
   reboot: write them again in `/tmp/claude-1000/s/819548084022/scratchpad/sensitive` (environment and its own D-Bus session; start; stop by
   the process ids kept; a driver that moves, clicks, types and takes a screenshot), with data directories of their own there,
   and keep them for the next slice. The debug server over a scratch library, `hoard-dev seed`; "another device" and the grant are `hoard-dev`
   against that server. Never the owner's desktop, app (`dev.beaw.Hoard`) or library, and never the development copy. One build at a
   time, `-j 4`, each with a time limit; stop every process you start, by its id.
9. **Strings**: every text above in `strings/catalog.toml`, beside those of its kind, with plurals by `one` and `other`, then `cargo xtask
   strings`. No key is added, so Keyboard Shortcuts stays.
10. **Documents**: gnome-screens.md says what is built of every section named above (and takes `view-conceal` out of what is only for M3);
    gnome.md the marks and the switch where it describes their neighbours; interaction.md "Marking sensitive" and its App
    settings row what is built on GNOME.

## Decisions made here

- [0215](../decisions/0215-marking-sensitive-is-offered-only-where-sensitive-items-show.md): marking is offered only
  where sensitive items show (owner, 2027-01-01). Replaces 0114. The owner also had it written in this track, with no
  pull request of its own.

## State

Approved by the owner, 2027-01-01. The owner also agreed to be shown the development copy after the slice, by the
orchestrator and not the implementer.

main (d6aa4676) is merged in; this track's decision 0212 is now 0213.

Steps 1 to 10 are done: `cargo test -p hoard-gnome` (709) and clippy are clean, and each flow of
"Seen in the real app" was driven under a nested compositor on 2027-01-01. The scripts are in
`/tmp/claude-1000/s/819548084022/scratchpad/sensitive` (`env.sh`, `start.sh`, `stop.sh`, `drive.py`,
`waittoast.py`), the screenshots in its `shots/`. "Another device" withdrawing the grant was
`hoard-dev` over the local socket, not a second paired device.

The independent review has run once (2027-01-01); its findings are in "Next step". Its two on a hide overtaken by the
switch went with decision 0215. All 79 screenshots were compared with the checks by the orchestrator.

## Next step

One round for the implementer. Nothing in the core, the server or Android's code changes (generated strings aside).

1. **The pivot.** Remove `Change::HideAsSensitive`, `StateActions::hide_as_sensitive`, `StateChangeAsked`'s one,
   the action and its menu entries, `sensitive_question` in both files, their strings and tests, and whatever only they
   used (dimming, `leaves`, the viewer's advance, the `BeyondUndo` exception). `Sight` becomes a plain "sensitive
   items show here" (`sensitive_granted` and `shows_sensitive`), false until a state says so. `offered` gives neither
   mark without it, whatever `Acted` holds. `ask_first` stays only if something else still needs it under that name.
2. **Toasts.** When the value goes from true to false, a standing toast of a mark, of one item or a selection, that has a button is
   taken down; a mark answered while it is false gets its toast without a button, a failure without Try Again. Ctrl+Z
   then finds nothing of it. Other actions' toasts stay. Where toasts are decided, a pure function with a test.
3. **The switch's pending change** is lost when Preferences is closed and opened again while the library has not
   answered: keep what is pending with the app, not the dialog, so the row opens unavailable and at the value asked for. Test.
4. **`Acted::read`** can clear the mask early after a mark and a quick Undo: clear only once its command has been
   answered and the item read says what was asked. Test the sequence mark, Undo, an old read, a new read.
5. **The Trash row's end** (`GridPage::show_row`, `!unseen && count`) becomes a pure function; test 0 and 214 items with and
   without hidden ones.
6. **Which question a selection asks** (`SelectionActions::act`) becomes a pure function; test `TooMany`, delete for good,
   `BeyondUndo` and none, for each action.
7. **See again**, with the scripts in the scratch directory: the checks "Not seeing them", the switch taking a toast down,
   one mark and unmark from a tile, the viewer and a selection with Undo, and Preferences closed and opened during a pending change. Stop
   every process started.
8. **Documents**: gnome-screens.md "Marking sensitive" and gnome.md (`Sight`, and whatever describes the removed parts)
   say what is then built.
