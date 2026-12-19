# Slice: gnome-details-picks

- Track: gnome-editing, milestone M2
- Design areas: [gnome-screens.md, "Details"](../design/gnome-screens.md#details):
  "A row for each type of field" (rating, date, yes/no, choice), "A date", "Saving"
  (a pick saves when it is made), "An edit that is not saved" (a pick), "Keys in the
  details" (the rating's keys, a popover or list open), "Editing in the narrow sheet",
  "Starting copy of the editing form"; [core.md, "Editing an item"](../design/core.md#editing-an-item);
  decisions [0041](../decisions/0041-a-custom-date-is-a-moment.md),
  [0076](../decisions/0076-the-gnome-details-pane-while-it-is-edited.md)
- Issues taken: none
- Model: medium. It follows the approved design on the rows and edits the two slices
  before built; the hardest decision left is the date's day-only edit across time
  zones (keeping a value's time of day, noon for a new one), kept in pure functions.

## Goal

In the editing form, the rating, every date, yes/no and single-choice field has its
row, each saving when the pick is made, with a toast when it could not be saved; with
it every field has its row, and the narrow sheet holds all of them.

## Acceptance checks

GUI behaviour is the owner's to see; what a check names as a test is a unit test of
`hoard-gnome` that runs in CI.

- [ ] Rating: an `AdwActionRow` "Rating" with five flat star buttons at its end
      (`starred-symbolic` up to the rating, `non-starred-symbolic` after), one control
      and one Tab stop; a click on a star sets that rating, on the star that is the
      rating clears it; with the focus on it Left/Right lower and raise by one (lowering
      from one clears), 1 to 5 set, 0, Delete or Backspace clear; to a screen reader a
      slider named "Rating" valued "4 of 5" or "Not rated". Tests: click and key
      outcomes as pure functions of the rating; the accessible value text.
- [ ] Date (Created and each custom date): an `AdwActionRow` with the day at its end
      ("14 Mar 2026"), "Not Set" dimmed with none; Enter, Space or a click opens a
      popover hung from the row with a `GtkEntry` (placeholder "YYYY-MM-DD", the
      value's day there and selected, the focus in it), a `GtkCalendar` under it opening
      at the value's month or this month and following a typed day, and "Clear" when
      there is a value. Enter on a valid day saves and closes; on text that is not a
      day the entry is marked and Enter does nothing; choosing a day in the calendar
      saves and closes; Clear clears and closes; Escape or a click outside closes
      without saving. Only the day changes: a value keeps its time of day in the
      computer's zone, a new one is noon. Tests: parse of "YYYY-MM-DD"; the new moment
      for a day given an old moment (time kept, across a DST change) and given none
      (noon local); the day's display text.
- [ ] Yes/no: an `AdwComboRow` with Not Set, Yes, No; a choice: an `AdwComboRow` with
      Not Set then the field's `choices` in order; picking saves (`set_field`), Not Set
      clears (`clear_field`); a choice renamed or removed elsewhere changes in the list
      as it happens, without rebuilding the row or moving the focus. Tests: the model's
      list and the pick → command mapping, and the list update keeping the selection.
- [ ] Each pick shows at once (the core's state) and saves when made; a save taking
      more than a second shows the row's spinner (the per-lane slow count); a failed
      pick puts the row back (from the core's state) and a toast says "Couldn't save
      “Rating”" with Try Again for `NoAnswer`/`Failed`, without for a refusal, "You can
      no longer edit items in this library" for `NotAllowed`; after its item was left
      the toast names the item and has no button; a toast's Try Again goes when the row
      is edited again or the item left. A pick the core finds not valid is met as one
      refused. Tests: the toast for a field pick through `failure_toast`.
- [ ] While a date's popover or a choice list is open, every key but Escape, F9 and
      F11 is its own; F9 closes it with the details; Escape's order closes it first.
      Test: the Escape order with a popover open.
- [ ] Every field has its row on every item (no field of a known type is shown as a
      plain property row any longer, apart from Added and Changed and a value typed
      from JSON while the fields cannot be read), in `Details::fields`' order.
- [ ] The narrow sheet (under 700 sp): the same rows in the same order with the same
      keys; the sheet keeps its height and scrolls a focused row into view; popovers
      hang from their row; Page Up/Down keep the sheet open and the focus. (Code;
      owner's eyes.)
- [ ] New strings ("Not Set", "Yes", "No", "YYYY-MM-DD", "Clear", "Rating", "4 of 5",
      "Not rated", the toasts) in `strings/catalog.toml`, regenerated; gnome-screens.md
      describes what is built, and its "Left to the slices that build it" items this
      slice answers (`GtkCalendar`'s `day-selected`, the rows sitting together) are
      settled.

## Out of scope

- Editing the time of day (not in M2). Multi-choice fields (none in M2). Android.
- Hiding built-in fields a library does not use: issue #49.

## Plan

1. **Pure models** (a new `viewer/pick_rows.rs`): the rating's click and key outcomes
   and accessible text; the date's parse, display and new-moment rule (using the local
   zone through GLib's `DateTime`, which the app already uses, or `chrono` only if it
   is already a dependency of `hoard-gnome`; no new dependency); the combo list and
   pick → command for yes/no and choice. Tests first.
2. **Widgets** (`viewer/row_widgets.rs`): `StarsRow`, `DateRow` with its popover,
   `ComboRow` for yes/no and choice; kept by key in the editing form as the typed rows
   are, replacing the `PropertyRow`s for these kinds (`details_pane.rs`).
3. **Edits** through `Edits` (`viewer/editing.rs`) with a lane per field key, as the
   typed rows; toasts through `failure_toast`'s field-pick branch.
4. **Keys**: the rating's keys on its control; the popover/list being open in the
   page's key handling and Escape order.
5. **Narrow sheet**: check the form in the sheet; scroll a focused row into view
   (`GtkScrolledWindow` + `GtkViewport` scroll-to-focus, or the focus's `compute_bounds`).
6. **Strings and docs** as the acceptance check says.

Local runs: `cargo test -j 4 -p hoard-gnome --bin hoard-gnome <module>`, `cargo clippy
-j 4 -p hoard-gnome --all-targets`, the strings generator, each with a `timeout`.

## Decisions made here

- A day chosen in the calendar saves and closes however it is chosen: a click, or
  Enter or Space on a focused day, in any month shown, a greyed day included; arrow
  keys and the month arrows only move (owner, 2026-12-19; as gnome-screens.md "A date"
  already said).
- An empty date entry is not marked as wrong, and Enter in it does nothing; only text
  that is not a day is marked (owner, 2026-12-19; gnome-screens.md "A date").

## State

Built, 2026-12-19: `viewer/pick_rows.rs` (pure models, tested), `viewer/pick_widgets.rs`
(`PickRow`: stars, date with popover, yes/no and choice combos), wired in
`details_pane.rs` (`Shape::Pick`, `FieldRow::Pick`, a `GtkViewport` with scroll-to-focus
for the narrow sheet), `editing.rs` (`Edit::Pick`, `Edits::pick`, `EscapeStep::ClosePopover`),
`mod.rs` (pick event, popover keys, F9 closes popovers), 6 strings, gnome-screens.md.
Widgets were smoke-run under Broadway (construct, show, pick, list update, date entry and
calendar) and that throwaway test was removed; no GUI look was seen.

## Next step

The review (large model, 2026-12-19) found these; the implementer fixes them all, in
this slice's files, test-first where the logic is pure, then reports:

1. The calendar (`pick_widgets.rs` ~226-259, ~445-455): GTK4 emits `day-selected` only
   when the day changes and not on a month turn, so today, the current day, a typed
   day and the first click after a month turn do not save, and the capture gesture's
   `pressed` flag can stay set when a month arrow claims the sequence. Build the
   owner's rule above: decide on the click's release (read `calendar.date()` then) and
   on Enter/Space on the calendar, not on `day-selected`; reset any flag on cancel and
   stop. Put gnome-screens.md "A date" back to the owner's rule (remove "pointer only,
   shown month" and the "built as not saving" note in "Left to the slices").
2. Escape with a text row's context menu or emoji chooser open (`details_pane.rs`
   `open_popover`/`close_popover`, `pick_widgets.rs` ~597-632, `viewer/mod.rs` ~1200,
   ~1211, ~1281, ~1291): `popover_open` must be built from the pick rows' own popovers
   only (`PickRow::open_popover()`), so a text row's menu keeps its keys.
3. `pick_rows.rs` `pick_day` (~177-180): "the same day sends nothing" compares
   milliseconds; compare days (`day_of(old) == Some(day)` → nothing), so re-entering
   the current day on a fall-back day cannot shift the moment by an hour. Test with the
   repeated hour (e.g. 2026-11-01 01:30 EDT under `EST5EDT,M3.2.0,M11.1.0`).
4. A stale choice (the library holds a choice the field no longer has, shown as Not
   Set): choosing Not Set sends `clear_field`. Test the pick → command mapping for it.
5. Write the empty-entry rule (decision above) into gnome-screens.md "A date" if it is
   not there in those words.

Filed, not fixed here: a date outside GLib's range (before year 1 or after 9999) shows
blank in both forms and can only be cleared.
