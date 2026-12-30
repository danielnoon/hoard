# Slice: gnome-uploads-points

- Track: backlog-gnome, milestone M3
- Design areas: [gnome-screens.md](../design/gnome-screens.md) (Progress, Closing while
  files are being added, the states of the library), [gnome.md](../design/gnome.md) (the
  bundled server's lifetime), [server.md](../design/server.md) (what `serve` tells the app
  that supervises it), [strings.md](../design/strings.md)
- Issues taken: #267, #330, #349, #357
- Model: medium; the hardest decision left is how the rows' thumbnails are fetched and
  dropped with the list (step 4), whose rules are given

## Goal

The upload list shows what was added and counts what was not, Enter never stops the
uploads by accident, and a database upgrade has all the time it needs.

## Acceptance checks

- [ ] #267: a row that is Added or Already in the library, whose item is known, shows the
  item's thumbnail in place of its kind's icon; the icon stays until then, and when the
  item has none or it cannot be fetched. Items are read only while the list is open, one
  at a time. Tests: which row wants a thumbnail; the order and the one at a time, against a
  scripted reader. The look: seen under headless Weston or in the development copy.
- [ ] #330: in a window 370 px wide, Enter or Space pressed at once on "Stop Adding Files?"
  keeps Hoard open; once the person has moved to Stop and Close, Enter stops. The existing
  tests of `QuestionKeys`, and the key pressed under headless Weston.
- [ ] #349: while the server says it is upgrading its database, no time limit runs; five
  minutes run anew from when it says it has finished. Tests: the supervisor's rules, an
  earlier wait's deadline included; the server says both, in order, for a database with
  migrations pending, and neither for a new or an up-to-date one; the app knows both lines
  as the server's log writes them.
- [ ] #357: the head, once nothing is unfinished, is "12 Files Added" with no failure,
  "10 Files Added, 2 Failed" with some, and "2 Files Couldn't Be Added" when every row
  failed. Tests of each, with one file as well as several.

## Out of scope

- A thumbnail before the item is ready: it needs the file's path on the core's row.
- Saying on the starting page that the library is being upgraded.
- A limit on the upgrade itself (owner, 2026-12-29): the person can quit.
- Android's upload list.

## Plan

1. **Heading (#357).** `progress::list_head` counts the rows that are `Failed` and the
   others (Already in the library counts as added here, as now). New strings in
   `strings/catalog.toml`, `label = true`: `added_and_failed_list_head`, plural on the
   added count, "{count} files added, {failed} failed"; when all failed,
   `files_not_added`'s words in a `label` string, reusing `notification_files_not_added`
   if its use allows it. Regenerate as strings.md says.
2. **Quit question (#330).** `ItemStates::guard_focus` becomes a free function in
   `item_states.rs`, `pub fn guard_focus(dialog: &adw::AlertDialog, window: &gtk::Window)
   -> glib::SignalHandlerId`, used by both; `application.rs::quit` calls it before
   `present` and disconnects the handler in its `closed`. Closing gives the close response,
   "keep".
3. **Upgrade (#349).**
   - `hoard-api/src/serve.rs`: `UPGRADE_BEGINS` and `UPGRADE_ENDS`, two fixed sentences
     ("upgrading the library's database", "the library's database is upgraded"), and
     `pub enum Upgrade { Begins, Ends }` with `Upgrade::of_line(&str) -> Option<Upgrade>`,
     which matches a log line's end.
   - `hoard-server/src/db/mod.rs`, `open_with`: when migrations are pending on a database
     that holds a library, `tracing::info!` the first before the copy and the second after
     `migrate` succeeds.
   - `server_process.rs`: `spawn` takes `on_line: impl FnMut(&str) + 'static`, called for
     each line as it is kept. `application.rs::spawn` turns a line into
     `Event::UpgradeBegan { generation }` or `UpgradeEnded { generation }`.
   - `supervisor.rs`: `AnswerDeadline` carries `wait: u32` besides `generation`; the
     supervisor counts waits, and a deadline of another wait than the present one does
     nothing. `UpgradeBegan` of the running server whose core is not made begins a wait with
     no deadline; `UpgradeEnded` begins one with `ANSWER_DEADLINE`. Both do nothing for
     another generation or in any other state.
4. **Thumbnails (#267).** `item_actions.rs`'s `read` becomes a free `pub async fn
   read_item(core: &HoardCore, id: &str) -> Option<ViewerItem>`. `Progress` gets the core and
   the window's `Thumbnails` where `set_uploads` is called now (after the loader is made).
   A pure `progress::wants_thumbnail(&UploadRow) -> Option<&str>` gives the item's id.
   While the popover is mapped one task goes through the rows that want one and have none,
   in the list's order: reads the item, asks the loader for `thumbnail.small`
   (`Thumbnails::known`, else `want`), and puts the texture in the row's prefix: 32 px
   square, cropped to fill, corners as the app's small pictures have them. New rows are
   taken as they become ready. Closing the list ends the task and cancels its token; what
   is drawn stays. A failure leaves the icon and is tried again at the next opening.
5. **Design files:** gnome-screens.md (Progress: the head and the row's picture; Closing;
   the note on five minutes), gnome.md (`ANSWER_DEADLINE`), server.md (the two lines),
   strings.md if it lists what it would.

## Decisions made here

Owner, 2026-12-29:

- The thumbnail comes once the item is ready (gnome-screens.md, Progress).
- The head counts both (gnome-screens.md, Progress).
- No limit while the database is upgraded (gnome.md, the bundled server's lifetime).

## State

Approved by the owner, 2026-12-29.

Nothing is built yet.

## Next step

Step 1.
