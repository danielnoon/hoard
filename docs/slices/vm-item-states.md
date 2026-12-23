# Slice: vm-item-states

- Track: item-states, milestone M2
- Design areas: [core.md, An item's state](../design/core.md#an-items-state) (the
  commands, what the state gives, the rules, Emptying), and the paragraphs on the shell
  and the viewer under [Bindings](../design/core.md#bindings)
- Issues taken: none
- Model: large. The queue of commands shared by every view-model, and an emptying whose
  answer and whose events race, are subtle even from a complete plan

## Goal

An app can move an item to the Trash, restore it, mark it triaged, put it back in the
Inbox, delete it for good and empty the Trash through the core, and sees in the shell's
and the viewer's state what came of it.

## Acceptance checks

Each is a test against a real server on a scratch library, unless it says otherwise.

- [x] Each of the six commands of `ShellModel` does its change on the server: read back
      through the API client.
- [x] Each `StateError` is met: `NoLibrary` with no library; `NotAllowed` for a viewer
      role's `move_to_trash` and an editor's `delete_for_good` and `empty_trash`; `Gone`
      for text that is no id and for an item that is no more; `NotInTrash`; `NoAnswer`
      with the server stopped. `Failed` is shown by a unit test of the conversion.
- [x] A command for an item already in the state asked for answers `Ok`.
- [x] Two commands to one item go in the order taken: with the first request held at a
      gate, the second is not sent until the first is answered; meanwhile a command to
      another item, an edit of the same item and `empty_trash` are answered.
- [x] A command whose future is dropped after its first poll still reaches the server.
- [x] A viewer that shows the item reads it again when its command is answered, well or
      not, with no notice needed: shown with the event stream held or absent.
- [x] `ViewerItem::in_inbox` and `trashed` are `None` from the grid's tile and hold what
      the library holds once read, and follow a change made by another device.
- [x] An item in the Trash is `ViewerStatus::Trashed` in a viewer over any grid but the
      Trash's and in a viewer of one item, with its id and title, no file, attachments or
      original, and `details` `None`; it is `Ready` again after a restore. In a viewer
      over the Trash's grid it is `Ready`. A 404 is `Gone`, and so is a trashed item for
      a role that may not triage.
- [x] `Abilities::triage` and `delete_for_good` are right for an admin, an editor and a
      viewer, and follow a change of role.
- [x] `ShellState::emptying` goes `Running`, then `No`, for an emptying this device
      asked for and for one another device asked for. Unit tests of the state alone
      cover: `started`, `progress`, `retrying`, `requeued`, `failed`, `succeeded` with
      another job outstanding, a job's end arriving before the answer of `empty_trash`, a
      reset or new connection, and a change of library.
- [ ] Both apps show `Trashed` as they show `Gone`: a unit test in each.
- [x] core.md says what is built.

## Out of scope

- Everything about grids: departed items, the run under an open viewer, `tile_after`, a
  grid reloading at a command's answer. `vm-viewer-run`.
- Any button, key, toast or page in an app: `gnome-trash-inbox`, and M4 on Android.
- A command over several items: M3.
- Commands of `hoard-dev`: `item-change`, `item-delete` and `empty-trash` are there.
- Issues #297, #191 and #192 are in the grid, which this slice does not change. #297 and
  #191 are taken by `vm-viewer-run`; #192 stays in the backlog.

## Plan

1. **`crates/hoard-core/src/states.rs`**, a new module private to the crate but for
   `StateError`: the commands not yet answered, shared by every view-model.
   - `StateError` as core.md gives it, `uniffi::Error`, with `Display`,
     `std::error::Error` and `From<ClientError>`, after `EditError` in `viewer/edit.rs`:
     403 `NotAllowed`; 404 `Gone`; code `not_trashed` `NotInTrash`; `Connect`, `Timeout`,
     `ConnectionLost` and a 5xx `NoAnswer`; the rest `Failed`. Re-export it from
     `shell`, where its commands are.
   - `pub(crate) enum Change { MoveToTrash, Restore, MarkTriaged, ReturnToInbox, DeleteForGood }`,
     `Copy`, which knows its one request.
   - `pub(crate) trait Observer: Send + Sync { fn answered(&self, library: &(String, i64), item: ItemId, change: Change, result: &Result<(), StateError>); }`
   - `pub(crate) struct ItemStates`, held by `libraries::Shared` beside `streams`: a map
     from library, device and item to the queue of its commands, and a list of
     `Weak<dyn Observer>`, the dead ones dropped as it is walked. `observe(..)` adds one.
     `take(core, client, library, item, change) -> oneshot::Receiver<Result<(), StateError>>`
     queues the command and, when the item had none, spawns its sender with
     `Core::spawn_detached`, as `take_edit` and `send_edits` do for edits. The client is
     kept with each command.
   - At an answer, in this order: every observer is told, with no lock of `ItemStates`
     held; the command leaves the queue; its future is answered. So whoever awaits a
     command finds the view-models told already.
2. **`shell/mod.rs`**: the six exported async commands, with the doc comments of
   core.md. The body of an `async fn` first runs at its first poll, which is when a
   command is taken. The id is parsed first (`Gone`), then the active library and its
   client found (`NoLibrary`). `empty_trash` does not go through the queue; its request
   and what it does to the state run in a detached task too, so that dropping its future
   stops neither.
3. **`shell/records.rs`**: `Abilities::triage` (`Capability::Triage`) and
   `delete_for_good` (`Capability::EmptyTrash`); `TrashEmptying` as core.md gives it;
   `ShellState::emptying`, `No` in `unread`.
4. **The emptying's state**, pure and beside `Data` in the shell (a file of its own,
   `shell/emptying.rs`, tested without a server): the `purge` jobs known and not ended,
   and what the state shows. The session gives it each `ServerEvent::Job` whose kind is
   `purge`, each `Connected` and each `Reset`; `start_over` clears it. Where core.md
   leaves a case open:
   - `retrying`, `requeued` or `progress` of a job not known makes it known, and
     `Running` if it was not.
   - `succeeded` with another job known leaves `Running` with nothing done and no total,
     since the figures were the ended job's.
   - A happening this build does not know changes nothing.
   - **`empty_trash`'s answer may come after the job's own events.** An answer whose job
     has already ended, or that was asked before the latest connection, reset or change
     of library, does not make the state `Running`: remember the purge jobs that ended,
     and count the connections, resets and changes of library.
5. **The viewer** (`viewer/mod.rs`, `viewer/records.rs`): `ViewerItem::in_inbox:
   Option<bool>` and `trashed: Option<bool>`, last in the record; `ViewerStatus::Trashed`
   after `Gone`, whose comment becomes a 404 alone. What is now `gone: bool` tells the
   two apart. A trashed item read where the grid is not the Trash's keeps its id, kind,
   title (a title edit not yet answered held, as now) and thumbnail, with `in_inbox` and
   `trashed` as read; its file, subtitles, cover, original and `details` go. A viewer is
   an `Observer`: an answer for its library and the item it shows makes it read the item
   again, as `answered` does for an edit. It is added in `ItemViewer::start`.
6. **The apps, one arm each**: wherever GNOME matches or compares `ViewerStatus::Gone`
   (`viewer/shown.rs`, `viewer/details.rs`, `viewer/mod.rs` `take`, `item_actions.rs`),
   and Android's `Details.kt` and `ViewerLogic.kt`, `Trashed` does what `Gone` does. The
   Kotlin `when`s have an `else`, so the compiler does not ask for the arm. Records built
   by hand in both apps' tests gain the new fields.
7. **Tests**: `tests/shell.rs` for the commands, the abilities and the emptying;
   `tests/viewer.rs` for the viewer; unit tests for `StateError`, the emptying and the
   two apps. Holding a request: `GatedClient::hold`, as
   `edits_of_one_item_go_in_order_and_another_items_do_not_wait_for_them` does. An
   existing test that says a trashed item is `Gone` now says `Trashed`.
8. **`docs/design/core.md`**: "An item's state" says what is built and what
   `vm-viewer-run` still builds, and gains the four cases of step 4; the shell's
   paragraph (eight abilities, `emptying`, the commands) and the viewer's (`Trashed`, the
   two fields, the read at an answer) follow; "What lives in the core" no longer says
   that changing an item's state is not built.

Kotlin is not built here: a build of the Android app is heavy, and the CI job `android`
builds it and runs its tests. Say so in the report.

## Decisions made here

- #297 and #191 go to `vm-viewer-run`; #192 stays in the backlog (owner, 2026-12-23).

## State

Built, 2026-12-23: steps 1 to 8. The Rust tests named by the plan pass locally, for
`hoard-core` and the GNOME app's viewer. The Kotlin arms and tests are written and not
compiled here: the CI job `android` builds them, and the check of both apps stays open
until it has.

Orchestrator, 2026-12-23: the diff was read against the plan, every changed file is
accounted for, core.md matches. The review has run (one pass, extra-large model, on
c8b04345): no blocking defect; its findings are the round below.

## Next step

One round from the review, all in files this slice changed, each test first:

1. `shell/emptying.rs` and core.md: the behaviour stays; the rule is written down. After
   `failed`, any event of another emptying but an unknown happening, or an answer of
   `empty_trash`, replaces `Failed`: `started`, `progress`, `retrying` and `requeued`
   make it `Running`, and `succeeded` makes it `No` (that emptying took everything
   trashed before it), or `Running` with another job known. Tests: `(1 started)
   (2 started) (1 failed) (2 succeeded)` ends at `No`; `(1 failed) (2 retrying)` at
   `Running`; `failed` of a job never known at `Failed`.
2. `viewer/mod.rs` `take_edit`: a title edit taken while the item shown has no `details`
   (`Trashed`, or not read yet) shows in `ViewerItem::title` at once, as `title_held`
   gives it. The read after its answer puts back what failed.
3. core.md, Emptying: the job's events are followed only while a listener watches the
   shell; with none, `empty_trash` leaves it `Running` until the next watch connects.
4. `states.rs`: a panic in a send or an observer must not leave the item's queue behind,
   its futures waiting for ever. A guard in the sender's task drops the item's queue when
   the task unwinds, so that each waiting future answers `Failed` and a later command
   starts a new sender. It must not touch the queue at the normal end, where a new one
   may already be there. `answer_of`'s comment and detail follow. Test: a client that
   panics once.
5. Tests: `empty_trash` held at a gate over a switch away and back does not make it
   `Running` (`tests/shell.rs`); a `Trashed` item's `kind` and `thumbnail` are those it
   had; the read again at a command's answer in a viewer over a grid, its stream held
   (`tests/viewer.rs`).
6. `StateError::NoLibrary`'s comment: no library, or one with no token kept.

Then: CI on the new head, and the close-out.
