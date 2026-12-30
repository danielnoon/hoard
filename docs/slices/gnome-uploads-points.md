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

- [x] #267: a row that is Added or Already in the library, whose item is known, shows the
  item's thumbnail in place of its kind's icon; the icon stays until then, and when the
  item has none or it cannot be fetched. Items are read only while the list is open, one
  at a time. Tests: which row wants a thumbnail; the order and the one at a time, against a
  scripted reader. The look: seen under headless Weston or in the development copy.
- [x] #330: in a window 370 px wide, Enter or Space pressed at once on "Stop Adding Files?"
  keeps Hoard open; once the person has moved to Stop and Close, Enter stops. The existing
  tests of `QuestionKeys`, and the key pressed under headless Weston.
- [x] #349: while the server says it is upgrading its database, no time limit runs; five
  minutes run anew from when it says it has finished. Tests: the supervisor's rules, an
  earlier wait's deadline included; the server says both, in order, for a database with
  migrations pending, and neither for a new or an up-to-date one; the app knows both lines
  as the server's log writes them.
- [x] #357: the head, once nothing is unfinished, is "12 Files Added" with no failure,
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

Approved by the owner, 2026-12-29. Built, the same day: steps 1 to 5 are done and their
crates' tests and lints pass here.

Seen under headless Weston (Xwayland, key events by XTEST, a scratch library), 2026-12-29:
the heading "4 Files Added, 1 Failed"; the rows' thumbnails, with the icons of a refused
file and a sound kept; at 370 px, Enter and Space pressed at once on the question keep
Hoard open, and Enter on Stop and Close, reached with Tab, quits. An upgrade was not run
end to end: the server's test reads the two lines from its log as written to a pipe.

Choices made while building:

- A row's picture has corners of 5 px, as `.thumb` in the mockups has; its kind's icon
  takes the same 32 px of width, so that names line up.

Finishing (`finish-slice`), on f867c669:

- Step 1, the orchestrator's own: hoard-gnome 650, hoard-api 34 and hoard-server's `db::` 62
  passed; the built server, on a scratch library set back one version, logged both lines
  around the migration, and neither for a new or an up-to-date library. The Weston
  observations are the implementer's.
- Step 3: every changed file is the plan's (`strings.xml` is generated).
- Step 4: gnome-screens.md, gnome.md and server.md match the code (32 px corrected).
- Step 5: the review of f867c669 has run: one medium and one low finding and four missing
  tests are under Next step. Filed: #423 (the open list does not try again when the library
  is back, as the plan has it).
- For "Not verified": the app was not run through an upgrade, nor a wait of five minutes
  seen; "2 Files Couldn't Be Added" was not seen on screen; dark style, the Flatpak and a
  real session were not tried.
- Filed: #424 (a Tab stop with no visible focus in the narrow question).

## Next step

The implementer fixes the review's findings, tests with each:

1. **#267, the rows' pictures hold whole thumbnails.** Each row keeps its 256 px texture,
   outside the loader's 192 MiB, for every file of a batch, and keeps it after the list is
   closed. (a) A row holds a texture of its own no larger than it shows: 32 px times the
   widget's scale factor, cropped as now, made with what GTK or gdk-pixbuf already gives
   (no new dependency); the size and crop rule pure and tested. (b) When the state has no
   rows, the list drops its widgets whether or not it is on screen.
2. **gnome.md, Thumbnails:** the upload list uses the loader too, asks after the tiles on
   screen, and asks again for a failure the loader remembers.
3. **Tests.** The rule of what is tried again at the next opening, as a pure function in
   `progress.rs` (a failure is, a drawn row is not). `thumbnail_of`'s use of the loader over the
   in-memory client, as far as a test without a display allows: a remembered failure is
   asked for again, a 404 is not, a dropped request is cancelled. In
   `hoard-server/tests/binary.rs`, the real binary on a library set back one version says both
   lines on its standard error as `Upgrade::of_line` reads them, and on an up-to-date one
   neither (migration 0021 can run twice; say so in the test, and set it back in a way that
   the next migration will not break silently). `UpgradeBegan` while quitting.

Then CI, then the close-out.
