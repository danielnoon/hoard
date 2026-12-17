# Slice: gnome-add-progress

- Track: gnome-adding, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md): Progress, When a batch
  has finished, Closing while files are being added, Background and quitting, Icons,
  Reasons in words; [gnome.md](../design/gnome.md): The bundled server's lifetime
  (Background Apps' line), Starting and watching the server
- Issues taken: none
- Model: medium. The hardest decision left is which of several existing patterns each
  part follows (the listener-to-main-loop channel, the window's toast, the
  application's close and quit paths); the core's upload list says everything the
  screens draw.

## Goal

While files are added the GNOME app shows their progress at the sidebar's foot or in
the narrow header, with the list of each file's state, Cancel, Cancel All, Try Again and
Show; says when a batch has finished, by a toast or a notification; asks before a quit
that would stop uploads; and Background Apps says "Adding 5 files".

## Acceptance checks

- [ ] Over 700 sp, while the upload list has a batch with anything waiting, uploading
  or being processed, the sidebar's `AdwToolbarView` has a bottom bar: a flat button
  with "Adding 7 of 12", dimmed "40 seconds left" (left out while
  `seconds_left` is `None`), and a `GtkProgressBar` of `sent / bytes`. While
  `finishing` the line reads "Finishing up…" and the bar pulses. With nothing
  unfinished and a failure not yet looked at, it reads `dialog-warning-symbolic` "2
  files couldn't be added". Otherwise there is no bottom bar.
- [ ] Under 700 sp the same is a `GtkMenuButton` in the content header after the add
  button, tooltip "Adding Files" ("Finishing up…" while finishing), holding a ring the
  app draws that fills with `sent / bytes` and turns while finishing, or
  `dialog-warning-symbolic` for a failure. Under 500 sp the header's title gives way to
  it.
- [ ] Either opens the list, a `GtkPopover` 390 px wide or the window's width less 24
  where that is smaller: head "Adding 12 Files" ("12 Files Added" once nothing is
  unfinished) and "Cancel All" while anything is unfinished; a scrolling list with a
  row per file: kind icon, name, second line, and the row's end, per the state table
  in gnome-screens.md's Progress (Converting and the refused-file sentences excepted).
- [ ] Cancel on a waiting or uploading row calls `UploadQueue::cancel`; Cancel All calls
  `cancel_all`; Try Again (shown only while `can_retry`) calls `retry`. A click on an
  Added row whose item is known, or Show on an Already in the library row, closes the
  list and opens that item by itself in the viewer (`HoardCore::viewer`, no grid).
- [ ] Closing the list with nothing unfinished calls `forget_finished`, and the foot or
  the header button leaves.
- [ ] Each failure's second line is "Couldn't be added: " and one sentence per
  `UploadFailure`, in the catalog, written to the pattern of Reasons in words.
- [ ] At a batch's end (`on_batch_finished`), with the window active: a toast "10 items
  added" ("1 item added") with "Show", which opens the Inbox; "Already in the library"
  for a batch of nothing but held files; no toast for a cancelled batch or one where
  every file failed.
- [ ] At a batch's end with the window hidden, closed or not active: one
  `GNotification` per batch, "12 Items Added" / "They are in the Inbox" with "Show", or
  with failures "2 Files Couldn't Be Added" / "10 items were added" (no body when none
  were) with "Show Details". Show and a click on the notification bring the window up
  at the Inbox; Show Details brings it up with the list open. The notification is
  withdrawn when the window next becomes active.
- [ ] Closing the window when closing quits (Run in Background off, or refused), Ctrl+Q,
  and the `quit` action from Background Apps, while any row is waiting or uploading,
  first present an `AdwAlertDialog` "Stop Adding Files?" with the body counting the
  waiting and uploading files of the batch, "Keep Open" (default and close response)
  and destructive "Stop and Close"; Keep Open does nothing, Stop and Close quits as
  today. With nothing waiting or uploading it quits without a word. Asked while
  windowless, the window comes up to ask.
- [ ] While windowless and the upload list is busy, Background Apps' line is "Adding 5
  files", counting the batch's unfinished files, updated as it changes; otherwise the
  line it has today.
- [ ] Unit tests in GTK-free modules, run with `cargo test -p hoard-gnome`: the foot's
  text for a state (counts, time left, finishing, failures, nothing); the popover's
  head; each row's second line and end for each `UploadRowState`; the toast's text or
  none for a `BatchSummary`; the notification's title and body; the quit question's
  count or none; the background line for a state.
- [ ] Every new string is in the catalog and the generated files are regenerated.
- [ ] gnome-screens.md's Progress says the row shows a kind icon; gnome.md's "Starting
  and watching the server" no longer says "Adding 5 files" is unbuilt.
- [ ] Owner's eyes: the foot, the narrow button and its ring, the list's rows and
  actions, the toast, the notification with the window hidden, the quit question, and
  Background Apps' line, while adding a folder of a few large videos.

## Out of scope

- Converting's progress and the rows for a refused file: `gnome-formats`.
- A thumbnail in a row: the core's row carries no path or item before it is added; the
  kind icon from the name (`gio::content_type_guess`) is what the design's "thumbnail
  or kind icon" allows. A thumbnail becomes an issue.
- What GNOME Shell does when Hoard asks its question instead of quitting from
  Background Apps: observed by the owner and written into "Left to the slices".

## Plan

1. **Text, with no GTK: `crates/hoard-gnome/src/progress.rs`.** Pure functions over the
   core's records, tested in the same file (pattern: `background.rs`, `navigation.rs`):
   - `pub enum Indicator { None, Progress { line: String, detail: Option<String>,
     fraction: f64, finishing: bool }, Failed { line: String } }` and
     `pub fn indicator(state: &UploadListState) -> Indicator`: Progress while any row is
     Waiting, Uploading or Processing ("Adding 7 of 12" from `batch.finished` and
     `batch.files`; `detail` is "40 seconds left" from `seconds_left`, or "Finishing
     up…" while `finishing`; `fraction` `sent / bytes`, 0 when `bytes` is 0); Failed
     when nothing is unfinished and some row is Failed ("2 files couldn't be added",
     the count of Failed rows); None otherwise. A time is worded in whole seconds under
     a minute and whole minutes above, rounded up ("1 minute left", "3 minutes left").
   - `pub fn list_head(state) -> String`: "Adding 12 Files", or "12 Files Added" once
     nothing is unfinished (`batch.files`; with no batch, the row count).
   - `pub enum RowEnd { Cancel, Spinner, SpinnerAndCancel, Added, Show, TryAgain, Nothing }`
     and `pub fn row(row: &UploadRow) -> (String, RowEnd)`: the second line and the
     row's end, by the state table in gnome-screens.md's Progress (Uploading: "86 of 131
     MB" with sizes in the units `glib::format_size` gives; Processing: "Processing";
     Failed: "Couldn't be added: " + `reason(&UploadFailure)`; Try Again only while
     `can_retry`; Added with `item: None` ends in Added but the row does nothing).
   - `pub fn reason(failure: &UploadFailure) -> &'static str`: one sentence each.
     Unreadable "The file could not be read"; NoAnswer "The library did not answer";
     Interrupted "The upload was interrupted"; TooLarge "The file is too large for this
     library"; NotAllowed "This library does not let you add files"; DeviceRevoked
     "The library no longer knows this device"; Refused and Failed "Something went
     wrong in the library". Reuse a catalog key whose text and note fit (the grid's
     reasons) only if the note can name both places; otherwise new keys.
   - `pub fn toast(batch: &BatchSummary) -> Option<String>`: "10 items added" / "1 item
     added" for `added > 0`; "Already in the library" when `added == 0`,
     `already_held > 0`, `failed == 0` and `cancelled == 0`; else none. (A batch with
     anything cancelled and nothing added has none; a batch with some added counts
     them, failures or not.)
   - `pub fn notification(batch: &BatchSummary) -> Option<(String, Option<String>,
     bool)>`: title, body, whether its button is Show Details. With failures: "2 Files
     Couldn't Be Added", body "10 items were added" or none when `added == 0`, Show
     Details. Without: "12 Items Added", "They are in the Inbox", Show; "Already in the
     library" for a batch of nothing but held files (title only, Show); none for a
     cancelled batch with nothing added or failed.
   - `pub fn unsent(state) -> u32`: rows Waiting or Uploading, for the quit question.
   - `pub fn background_line(state) -> Option<String>`: "Adding 5 files", counting
     `batch.files - batch.finished`, while `busy`; none otherwise.
   Plurals in the catalog with `label = true` where GNOME shows them as headings
   (decision 0074): the list's head, the notification's titles, the foot's line;
   sentence case for body text and the toast.
2. **The upload list reaches the app: `application.rs`.** When the core is made,
   `watch_uploads(core)` beside `watch_shell`, the same pattern (a listener struct
   sending over an unbounded channel to a loop on the main loop): it keeps the last
   `UploadListState` in `App` and passes each to the window
   (`Window::uploads_changed(&state)`; a window built later, in `show_window`, is given
   the last state as it is given the shell's), updates Background Apps' line while windowless
   (`background::status_line` takes the upload state too: `background_line` first,
   else today's line; `hide_into_background` and each change while windowless call
   `portal::set_status` with it, only when it differs from the last line set), and
   handles `on_batch_finished` (step 5).
3. **The indicator: `crates/hoard-gnome/src/progress_widgets.rs`** (GTK).
   - The foot: a flat `gtk::Button` holding a vertical box (label, dimmed `dim-label`
     detail, `GtkProgressBar`), or `dialog-warning-symbolic` and the failure line,
     placed with `adw::ToolbarView::add_bottom_bar` on the sidebar's view
     (`Sidebar::widget()`), shown only over 700 sp and while the indicator is not None.
     While finishing, the bar pulses from a `glib::timeout_add_local` of 100 ms that
     runs only while finishing (a UI animation, not a test wait).
   - The narrow header button: a `gtk::MenuButton` packed after the add button,
     tooltip "Adding Files" or "Finishing up…", holding the ring: a custom widget, a
     `gtk::DrawingArea` 16 px, drawing a track and an arc of `fraction` with cairo in the
     foreground colour (`widget.color()`), and while finishing a full circle with a gap
     that turns, driven by a tick callback (`add_tick_callback`) only while finishing;
     `dialog-warning-symbolic` in place of the ring for Failed. Shown under 700 sp
     (a breakpoint setter beside the sidebar button's) while the indicator is not None.
     Under 500 sp the `AdwWindowTitle` is hidden while the button shows.
   - Both open the same `gtk::Popover` (the foot's button by `popover.set_parent` and
     `popup`, the header button as its `popover`): width 390, or the window's width
     less 24 when smaller (set on each open). Its head: a label with `list_head` and a
     flat "Cancel All" button while anything is unfinished. Under it a
     `gtk::ScrolledWindow` (max content height 360, propagate natural height) holding a
     `gtk::ListBox` (`boxed-list` style off, `navigation-sidebar` off; rows as
     `adw::ActionRow`): prefix a kind icon (`gio::content_type_guess(name)` →
     `gio::content_type_get_symbolic_icon`), title the name, subtitle the second line,
     suffix by `RowEnd` (Cancel: a flat `window-close-symbolic` button, tooltip
     "Cancel"; Spinner: `adw::Spinner`; Added: `object-select-symbolic`, the row
     activatable when the item is known; Show: a flat "Show" button; Try Again: a flat
     "Try Again" button). Rows are rebuilt on each state by id, keeping the list's
     scroll; a row whose state did not change is left as it is.
   - Closing the popover with nothing unfinished calls `UploadQueue::forget_finished`.
4. **Actions on rows** (window): Cancel → `cancel(row.id)`, Cancel All →
   `cancel_all()`, Try Again → `retry(row.id)`, an Added row or Show → close the popover
   and open the item alone: `Content::open_item(core.viewer(item)?, None, false)`.
5. **A batch's end** (application): with the window shown and active
   (`window.is_active()`), `progress::toast` → `adw::Toast` with the button "Show",
   whose action is `win.show-inbox` (a new window action that goes to the Inbox as a
   visit, as choosing the sidebar's row does). Otherwise, `progress::notification` →
   `gio::Notification` sent with id `"batch-finished"` (one at a time: a new batch's
   replaces the last), default action and button `app.show-inbox` or
   `app.show-uploads` (new application actions: present the window, then go to the
   Inbox, or open the upload list's popover). On `notify::is-active` becoming true,
   `application.withdraw_notification("batch-finished")`.
6. **Asking before a quit** (application). `quit()` becomes: if `progress::unsent` of
   the last state is above zero and no question is open, present the window if it is
   hidden, and present an `adw::AlertDialog` ("Stop Adding Files?", body with the count
   and the batch's files, "Keep Open" default and close response, "Stop and Close"
   destructive) over it; Stop and Close goes on to today's quit, which is moved
   unchanged into `quit_now()`. With nothing unsent, `quit_now()` at once. Closing the
   window when closing quits (`Close::Quit` and Run in Background off) asks the same
   way, before the window is hidden: `close_window` checks first. The Background Apps
   close button activates `app.quit`, so it takes the same path.
7. **Strings and shortcuts.** Every string in the catalog under the adding section, with
   notes naming where each shows; `cargo xtask strings`. No new key bindings.
8. **Docs.** gnome-screens.md's Progress: the row's icon is the kind icon (a thumbnail
   issue filed by the orchestrator); gnome.md: "Starting and watching the server" no
   longer says "Adding 5 files" is unbuilt, and a paragraph under "Adding media" says
   where the list is watched, how the notification is identified and withdrawn, and
   that the question is asked from `quit`.
9. **Local checks**, one at a time with a time limit: `cargo test -p hoard-gnome
   progress`, `cargo test -p hoard-gnome background`, `cargo clippy -p hoard-gnome
   --all-targets`, `cargo fmt --all`, `cargo xtask strings`.

## Decisions made here

None yet.

## State

Approved by the owner, 2026-12-16. Built in 53598f4 and 3db697d. Finish-slice: scope
matches the plan; the independent review (Opus) ran once and its findings below are
being fixed; these fixes are not reviewed again. Dropped from the review: a window that
can flash before the question while the portal has not yet answered once (narrow; noted
for "Not verified"); a folder still being read before its rows appear gets no question
(the design counts files waiting or uploading).

## Next step

The implementer fixes these, in this slice's files, and returns a report.

1. **A width change wipes the list.** `attach()`'s `popdown` fires `closed`, which calls
   `forget_finished`. Only a close by the person forgets: ignore the popdown `attach`
   makes (a flag), and open the list on the right parent after it moves if it was open.
   The same for Show Details on a window whose breakpoint fires after the idle open.
2. **Rows rebuilt on every update.** Match rows by `id`, keep each row's widget, and
   update its subtitle and end in place; replace the end widget only when the kind of
   end changes; keep the list's order without removing and re-appending rows. A
   button keeps its focus across updates.
3. **The quit question stuck.** Reset `asking` on the dialog's `closed` signal (any
   way it goes), not only on a response; while the question is open, `close_window`
   does nothing (the question stands); `quit()` while asking presents the window again.
4. **"Finishing up…" after the batch is done.** While the list is open the foot and the
   ring still follow the state (finishing off, the bar full, the timer and tick stopped);
   only their leaving waits for the list to close.
5. **"0 Files Added" over an empty list.** When the list holds no rows (Cancel All
   before anything finished), close it.
6. **Head and rows disagree.** The head counts the rows the list shows ("Adding 5
   Files" over five rows; "5 Files Added"), not `batch.files`.
7. **Sizes.** Use `glib::format_size` for both sizes, in `progress.rs` (glib needs no
   GTK init in tests), so units and rounding are the system's; "86.0 MB of 131.1 MB"
   style is acceptable if `format_size` gives that; then the second line is a catalog
   string with two text placeholders ("{sent} of {size}"). Update the tests.
8. **Notes and case.** `files_not_added`'s note: not the tooltip. A notification title
   "Already in the library" needs a key with `label = true`; the tooltip "Finishing
   Up…" a key with `label = true` (the foot's dimmed line keeps sentence case).
9. **Quit body for one.** When every file of the batch is unsent, the body counts only
   them ("1 file has not been added yet…" / "5 files have not been added yet…"), else
   "5 of 12 files…".
10. **Stale design text.** gnome-screens.md, Icons: the ring is drawn by the app
    (`progress_widgets.rs`). gnome.md, "Closing and quitting" (about lines 143-152):
    bring it to the question before a quit as built.
11. **`set_status`** records the line only after `portal::set_status` has been sent
    successfully (if the portal call reports failure; if it does not, leave it).
12. **Tests:** `list_head` with no rows; `quit_body`'s clamp; sizes at 0 and 999,999
    bytes; `background_line` while busy with `files == finished`; `notification` with
    added, failed and cancelled all above zero.
