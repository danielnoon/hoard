# Slice: gnome-viewer-points

- Track: backlog-gnome, milestone M3
- Design areas: [gnome-screens.md](../design/gnome-screens.md) (The viewer, A date,
  Keyboard Shortcuts and About), [gnome.md](../design/gnome.md) (Images, Video and
  audio), [data-model.md](../design/data-model.md) (Fields),
  [server.md](../design/server.md), [tooling.md](../design/tooling.md) (Tests and time)
- Issues taken: #240, #243, #253, #254, #295, #336, #350, #384
- Model: medium; the hardest decision left is how the viewer's page wires a revealed
  control's wait to take the pointer (step 4), whose rule is given

## Goal

The GNOME viewer says why a file could not be loaded, shows a sound's cover, answers its
keys and double-clicks everywhere, respects Reduced Motion, and never meets a date it
cannot show.

## Acceptance checks

- [ ] #240: a video, a sound or a picture whose file cannot be read shows the reason: "The
  library did not answer" for no connection, a timeout or a lost connection; "This device
  is no longer allowed in this library" for a 401; "This library does not let you see this
  item" for a 403; "The file could not be loaded" for anything else. Tests: the mapping;
  the source element's error message carries the reason for a 401, a 500 and a refused
  connection; `shown::page` gives each sentence.
- [ ] #243: Keyboard Shortcuts draws no `Page_Up` or `Page_Down`: "Previous item" is Left
  with "Or Page Up" under it, "Next item" is Right with "Or Page Down", and "Move focus"
  has "Page Up and Page Down move by a screen" under it, in place of the row "Move focus by
  a screen". `grep -n 'Page_' crates/hoard-gnome/src/dialogs.rs` finds nothing.
- [ ] #253: a control hidden when a press lands on the media takes no pointer until the
  desktop's double-click time has passed since that press, so that the second press
  reaches the media. Tests of the rule in `chrome.rs`.
- [ ] #254: Ctrl with the main row's 0 and 1 key is Best Fit and Full Size on a layout
  where the digit needs Shift. Tests with AZERTY's `à`/`0` and `&`/`1`, with QWERTY, and
  that Ctrl+Shift with QWERTY's 1 key stays unused.
- [ ] #295: the server refuses a date outside 0001-01-02 to 9999-12-30 (UTC, both days
  whole) as `invalid`, in the built-in `date` and in a custom date; a file's own date
  outside it is no date; the migration empties those stored. Tests of each, both edges
  included. A test in `hoard-gnome` that both edges have a day in the zones UTC-12 and
  UTC+14.
- [ ] #336: a sound with a cover shows it in place of the tinted square, whole, its longer
  side 240 px, with rounded corners; without one, while it loads, and when it cannot be
  fetched or decoded, the square stays. A test of the size rule; the look under headless
  Weston or in the development copy is an observation, stated as such.
- [ ] #350: with the desktop's Reduced Motion on, an animation opens paused on its first
  frame; a paused animation, however it was paused, shows the play glyph, which goes when
  it plays. Tests: an animation started paused shows no frame until it is toggled; the
  rule of when the glyph shows.
- [ ] #384: a scripted server dropped after another took its port leaves the other's
  registration alone (a test that fails before the fix); `originals.rs`'s gate wait fails
  at once, with the fetch's own error, when the fetch ends before the gate.

## Out of scope

- A cover on tiles and in a grid of pages: `page-thumbnails` and `gnome-pages-grid`, M3.
- Attaching a cover: M3's attachments slices.
- A cover for Android: it has one. A reason on Android's viewer: `android-viewer-points`.
- The ghosting of some animated WebPs: #351.
- A sentence in GNOME of its own for a refused date: the refusal's present wording serves.
- Following a change of Reduced Motion while an animation is open: it is read when the
  animation is.

## Plan

1. **Reasons (#240).** In `viewer/shown.rs`, `pub enum FileFailure { NoAnswer,
   DeviceRevoked, NotAllowed, Other }` (`Copy`), with `of_status(u16)` and
   `of_error(&HttpError)`, following `GridFailure::from` in
   `hoard-core/src/grid/records.rs`: `Connect`, `Timeout` and `ConnectionLost` are
   `NoAnswer`; 401 and 403 as above; the rest `Other`. A function gives the existing
   strings `grid_no_answer`, `grid_device_revoked`, `viewer_not_allowed`,
   `viewer_file_failed`; no new string. `FileState::CouldNotFetch` and
   `file::Answer::CouldNotFetch` carry it.
   - `viewer/source.rs`: `End::Failed` and `Unread::Failed` carry the failure beside the
     text for the log. The error's details structure `READ_FAILED` gets a string field
     `reason`; `FileFailure` has the two conversions, an unknown name being `Other`.
   - `viewer/player.rs`: `Event::Error { read_failed: Option<FileFailure> }`.
2. **Shortcuts (#243).** `dialogs.rs`, with `set_subtitle` as Search here has it. New
   strings `shortcut_page_up` "Or Page Up", `shortcut_page_down` "Or Page Down" and
   `shortcut_move_focus_pages` "Page Up and Page Down move by a screen" in
   `strings/catalog.toml` (sentences, no `label`); `shortcut_move_focus_screen` goes.
   Regenerate the files as strings.md says.
3. **Digits (#254).** In `viewer/zoom.rs`, a pure `level_key(key: gdk::Key, shift: bool,
   others: &[gdk::Key]) -> Option<LevelKey>` (`Fit`, `Full`): the keyval is `_0`/`KP_0` or
   `_1`/`KP_1`; else, without Shift, the key gives `_0` or `_1` at another level of the
   event's layout (`others`). The page's key handler gets the keycode, and reads `others`
   from `gdk::Display::map_keycode` filtered to the event's group (`gdk::KeyEvent::layout`),
   only when Ctrl is held and Alt is not. The two `match` arms call the same code as now.
4. **Double-click (#253).** `chrome.rs`: `pub fn takes_pointer(shown: bool, revealed_by_press:
   Option<Duration>, double_click: Duration) -> bool`: shown, and either no press revealed
   them or `double_click` has passed since it. The page keeps the time of a press on the
   toolbar that came while the controls took no pointer (set in the capture-phase click,
   before `activity`), clears it once the time has passed, uses `takes_pointer` for
   `set_can_target` in `refresh_chrome`, and sets a timer for when it next changes, beside
   the one for hiding. The time is `gtk::Settings`'s `gtk-double-click-time`. A video's
   first press pauses it, which shows the controls: the rule covers that too. Pointer
   movement within the time does not end the wait, since a double-click jitters.
5. **Dates (#295).** `hoard-server/src/fields.rs`: one `pub(crate)` range of milliseconds,
   0001-01-02T00:00:00.000Z to 9999-12-30T23:59:59.999Z (a day inside each end, so that the
   day exists in every time zone), used by `built_in_value`, `custom_value` and `probe.rs`
   where a file's date is chosen (a tag's date outside it falls through to the next
   source). The refusal is `wrong_type(key, "a date from 0001-01-02 to 9999-12-30, in
   milliseconds")` for an integer outside it. Migration `0021-dates-in-range.sql`: `content_at`
   outside the range becomes NULL, and rows of `item_fields` of a date field outside it are
   deleted; no item's changed date moves. Its test follows the album migration's. State
   the range in the doc comments of `hoard-api`'s `FieldType::Date` and `content_at`, and
   regenerate the OpenAPI document if it holds them.
6. **Cover (#336).** The page keeps a `gtk::Picture` beside the square in the sound's box,
   one visible at a time, class `hoard-viewer-sound-cover` (corners of 12 px, overflow
   hidden). A pure `cover_size(width, height) -> (i32, i32)` in `shown.rs`: the longer side
   240, a small picture enlarged, neither side under 1. When a ready item is shown as a
   sound (`shown_kind`) and has a cover, fetch `cover.request` once per item with
   `Thumbnails::fetch` and decode it with `file::load`, without animation; drop the answer
   and the task when the item is left, as `loads` does for the file. A failure is only
   logged. It must not touch `FileState`.
7. **Reduced Motion (#350).** `animation::Playing::start` takes `paused: bool`, and
   `Playing::paused()` tells. The page passes whether `gtk::Settings`'s
   `gtk-interface-reduced-motion` is `Reduce`. The glyph is a `gtk::Image`
   (`media-playback-start-symbolic`, classes `osd` and `circular`, 32 px in a 64 px circle)
   centred in the media's overlay with `can-target` off, visible when the page is
   `Picture` with a paused animation; kept in `draw` and on each toggle.
8. **The flaky test (#384).** Found by reading: `testing/script.rs`'s registry is keyed by
   port, and `ScriptedServer`'s drop removes whatever is registered at its port. A test
   that drops its core first frees the port before that; another test that takes it in
   between loses its registration, and its fetch is refused at once. `unregister` takes
   the server's own state and removes the entry only if it is that one (`Weak::ptr_eq`).
   In `originals.rs`'s tests, the fixture's gate wait also ends, with the outcome, when the
   fetch does. Then run the module's tests over and over for at most ten minutes, at most
   four test threads (`timeout 600`), and report the count. If it still fails, return with
   what the failure now says.
9. **Design files:** gnome-screens.md (The viewer's playing of an animation, Controls over
   the media's sound and hiding, States, Pointer and keys, Keyboard Shortcuts),
   gnome.md (Images, Video and audio), data-model.md and server.md for the range and the
   migration.

Tests stay local to `hoard-gnome`, `hoard-server` (fields, probe, the migration) and
`hoard-core`'s `http::testing`.

## Decisions made here

Owner, 2026-12-29:

- With Reduced Motion on, an animation opens paused; a paused one always shows a play
  glyph (gnome-screens.md, The viewer).
- Page Up and Page Down are said in a row's subtitle (gnome-screens.md, Keyboard Shortcuts
  and About).
- The server refuses dates outside the years 1 to 9999
  ([decision 0189](../decisions/0189-a-date-is-within-the-years-1-to-9999.md),
  data-model.md, Fields); a migration empties the ones stored.

## State

Approved by the owner, 2026-12-29. Built (3af12530 to 6e862451).

Finishing (`finish-slice`):

- Step 1, read in the code by the orchestrator: each check's tests exist and pass by the
  implementer's local runs; CI is to confirm on 6e862451 or later.
- Step 3: every changed file is the plan's. `embedded/mod.rs` is step 5's "where a file's
  date is chosen".
- Step 4: gnome-screens.md, gnome.md, data-model.md and server.md compared; they match.
- Step 5: the review of 6e862451 has run. Four defects and three missing tests are under
  Next step. Two stale lines (ROADMAP's `gnome-attachments`, gnome-screens.md on #336) and
  the Czech and Slovak exception to #254 are corrected in the documents. Filed as an
  issue, being a change to the plan: Try Again does not fetch a failed cover again.
- For the owner: on Czech and Slovak layouts Ctrl with the 1 key is Zoom In, since the key
  gives `+`; Ctrl+Plus was kept.
- For "Not verified": nothing was driven in the running app: the reason pages, Keyboard
  Shortcuts, Ctrl+0 and Ctrl+1 on AZERTY, a double-click over hidden controls, Reduced
  Motion, and the cover and the glyph in the real viewer (the widgets were seen in a
  throwaway test under headless Weston). #384's cause was found by reading and not
  reproduced; `originals::` ran 5,000 times without a failure after the fix.

## Next step

The implementer fixes the review's findings, one commit, tests with each:

1. **#253, `viewer/mod.rs`, the capture-phase click.** `!header.can_target()` is also true
   while the controls are shown and waiting, so each press in the wait restarts it. Only a
   press that lands while the controls are hidden (not shown) sets `revealed_by_press`; a
   press during the wait leaves the time as it was, and one after it has run out while
   the controls are hidden sets it anew. Make the choice a pure function in `chrome.rs`,
   used by the page, and test the sequence: hidden, press at 0, press at 300 ms, and the
   controls take the pointer at 400 ms.
2. **#295, `probe::exif_date` and `embedded/mod.rs`.** A `DateTimeOriginal` that parses but
   is no usable moment (`0000:01:01 00:00:00`, `0000:00:00 00:00:00`, out of range) must
   fall to `DateTimeDigitized`, then to the next source. Test both with a good
   `DateTimeDigitized`.
3. **#254, `zoom::level_key` and `same_key`.** Only the Shift level of the same key and
   group counts as "another level", not every level (`lt` and `us` have variants with a
   digit on a letter key's third or fifth level). Put the filtering by group and level in
   a pure function and test it, AZERTY and such a variant included.
4. **Test, `fields.rs`.** The custom date's test reads the edges back from the custom
   field too.

Update the design files' sentences where a fix changes them. Then CI, then the close-out.
