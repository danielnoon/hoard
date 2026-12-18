# Slice: gnome-details-tags

- Track: gnome-editing, milestone M2
- Design areas: [gnome-screens.md, "Details"](../design/gnome-screens.md#details) from
  "Editing the details" to "Starting copy of the editing form", with "Tags in the
  details", "Saving" (Quitting), "An edit that is not saved" (picks), "From item to
  item", "Keys in the details"; [gnome.md](../design/gnome.md) (quitting);
  [core.md, "Editing an item"](../design/core.md#editing-an-item) for the commands it
  calls; decision [0076](../decisions/0076-the-gnome-details-pane-while-it-is-edited.md)
- Issues taken: none
- Model: medium. It follows an approved, detailed design on the core's commands and
  the tag entry `gnome-add-with-options` built; the hardest decision left is keeping
  the form's widgets made once while the viewer's state changes under them.

## Goal

Someone who may edit sees the details' editing form, kept from item to item, and adds
and removes the item's tags in it, each change saving itself, with failures, keys,
stepping and quitting as gnome-screens.md designs them.

## Acceptance checks

GUI behaviour is the owner's to see (development copy or the pull request's Flatpak);
what a check names as a test is a unit test of `hoard-gnome` that runs in CI.

- [ ] With `abilities.edit` the pane shows the editing form: an untitled group with the
      title and description as the other form shows them (until `gnome-details-text`),
      Tags with the tag entry always there, Collections as now, Fields and File as the
      other form shows them. Without it, the other form, as now. A role change turns one
      into the other. (Code, and a test of the function that picks the form.)
- [ ] The editing form is made once: a viewer state change updates the tag entry's
      chips and the shown values without rebuilding the form, so the focus stays; the
      pane keeps its scroll position across a step (the other form still returns to
      its top). (Code; owner's eyes.)
- [ ] A tag entered (a suggestion, or a name by Enter or comma) calls
      `ItemViewer::add_tag` with the id of `ViewerState::item`: `Existing { id }` for a
      suggestion, `New { name }` for a name; the entry empties; the chip appears with
      the read that has it. Suggestions leave out the tags the item carries; entering
      one of those names empties the entry and sends nothing. "New tag “…”" is offered
      last, only with `abilities.make_tags`; without it a name that is no suggestion is
      sent all the same. Tests of the model (`TagChips` or a details-mode model beside
      it): what is sent for a suggestion, a name, a carried tag; that the offer is last
      and absent without `make_tags`.
- [ ] A chip's Remove (`window-close-symbolic`, tooltip "Remove") calls `remove_tag`;
      the chip goes at once (from the core's state) and returns if refused. A chip's
      name goes to the tag as a place, as in the other form.
- [ ] Keys in the tag entry, details mode: Backspace in the empty entry moves the focus
      to the last chip, and only on a press of its own (a held, repeating Backspace
      stops at the empty entry); on a chip Backspace or Delete removes it, the focus
      going to the chip before or to the entry; Left and Right move between chips;
      Right from the last chip and any character typed return to the entry; Left at the
      entry's start goes to the last chip; Enter or Space on a chip goes to its place.
      Add With Options keeps its own Backspace (removes the last chip). Test: the key
      decision as a pure function, per mode.
- [ ] Pasted tabs and line breaks become spaces; the entry takes 128 characters; its
      placeholder is "Add tags" while the item has no tag. Test of the paste rule.
- [ ] Text typed and not entered stays through Tab, a click away and the details
      closing and opening; a step and leaving the viewer empty it with no toast; while
      the state has no item, Enter does nothing and the text stays. Test of the
      model's step and Enter-without-item behaviour.
- [ ] An add or remove taking more than a second shows an `AdwSpinner` at the field's
      end until answered (the app's own timer, a GLib timeout, not a test wait).
- [ ] A failed pick: `NoAnswer`/`Failed` toast "Couldn't add the tag “ink”" /
      "Couldn't remove the tag “ink”" with Try Again (sends the same edit again);
      `Refused`/`NotValid`/`Gone` the same toast with no button; `NotAllowed` for an
      add with no `make_tags` and a name that was no suggestion: "You can't make new
      tags in this library"; any other `NotAllowed`: "You can no longer edit items in
      this library". After its item was left, the toast names the item by title or file
      name ("Couldn't add the tag “ink” to “Red panda, study 3”") and has no button. A
      toast's Try Again goes when the tag field is edited again or its item is left.
      Test: the toast (text and whether it has Try Again) as a pure function of the
      error, the kind of edit, the abilities and whether the item was left.
- [ ] Page Up and Page Down step from anywhere on the viewer's page, the details' rows
      included, in either form, and with the suggestions open (closing them); the focus
      stays on the same control, a focus on a chip going to the tag entry; the tag
      entry takes typing at once after a step and a tag entered once the new item is
      known is added to it. (Code; owner's eyes.)
- [ ] Ctrl+T puts the focus in the tag entry from anywhere on the viewer's page,
      opening the details first; for someone who may not edit it does nothing and is
      not listed in Keyboard Shortcuts; listed as "Add tags" in the Viewer section
      otherwise; with the form given way to "Couldn't load the details" or Gone, it
      opens the details and does no more.
- [ ] Escape on the viewer's page in the new order of "Keys in the details": closes the
      suggestions; empties text typed in the tag entry; moves the focus from the details
      to the media; leaves fullscreen; closes the sheet; goes back to the grid. Test:
      the order as a pure function of the page's state.
- [ ] Quitting (the window closing so that Hoard quits, and Ctrl+Q) waits for the
      app's edits on their way, two seconds at most, before the library is stopped.
      The count of commands not yet answered lives in the app. Test: the wait ends
      when the count reaches zero, and ends at the limit when it does not (the limit
      taken as a parameter, the test waiting on the outcome, never a fixed sleep).
- [ ] New strings are in `strings/catalog.toml` and the generated files are
      regenerated; gnome-screens.md and gnome.md describe what is built (the "Until
      gnome-details-tags is built" sentences changed).

## Out of scope

- Title, description and the typed rows: `gnome-details-text`. Picks (rating, date,
  yes/no, choice), the narrow sheet's check: `gnome-details-picks`.
- Notes under rows, "Changed on another device", text dropped toasts: those are for
  typed text, `gnome-details-text`.
- Undo of a removed tag (none in M2).
- Android.

## Plan

1. **The form.** `crates/hoard-gnome/src/viewer/details_pane.rs`: a second form, made
   once when `abilities.edit` (from the shell's state, as `sidebar.rs` reads
   `make_collection`), holding a `TagEntry` in details mode and the other sections as
   now; `update(state)` sets values in place. The pane switches forms on a role change
   only. Keep the scroll position across a step for this form.
2. **The tag entry in details mode.** `crates/hoard-gnome/src/tag_entry.rs`: a mode
   (`Mode::Options | Mode::Details`) or a callback-driven variant: in details mode
   chips come from `Details::tags` (id, name, path), entering emits an add instead of
   making a chip, a chip has a Remove button and a name button going to the place,
   suggestions exclude carried tags, "New tag" is last, keys as the acceptance check
   says. Keep the model's logic in widget-free functions with tests, as `TagChips` is.
3. **Edits.** In the viewer page (`viewer/mod.rs` or a new `viewer/editing.rs`): spawn
   each command on the GLib main context with the item id taken from the state at the
   time of the action; keep the count of commands not answered (shared with the
   application for quitting); a one-second timer per edit for the spinner; map the
   answer to a toast with a pure function; Try Again re-sends; the toast is withdrawn
   when the field is edited again or the item left.
4. **Keys.** Page Up/Down captured on the viewer's page (capture phase, so the rows
   cannot take them); focus kept across a step; Ctrl+T as an action with the
   accelerator, enabled only for an editor, and its line in Keyboard Shortcuts shown
   only then; Escape's order as a pure function.
5. **Quitting.** In `application.rs` where the library is stopped on quit: wait for
   the edit count to reach zero or two seconds, whichever first, without blocking the
   main loop (a GLib future with a timeout).
6. **Strings**: Add tags, New tag “{name}”, Remove, the toasts; regenerate.
7. **Docs** as the acceptance check says.

Local runs: `cargo test -p hoard-gnome --bin hoard-gnome <module>` for the modules
changed, `cargo clippy -p hoard-gnome`, the string generator. Never the workspace.
Optionally the development copy (`cargo xtask gnome-dev`, `hoard-dev seed`) to look,
never as evidence.

## Decisions made here

None yet.

## State

Approved by the owner, 2026-12-18. Built by the implementer (0c7f7b65, 39e49bd8,
92f36783); main merged in between (1d74a3af). finish-slice: step 1 (each named test
exists and passes for the implementer; GUI checks are for the owner's eyes), step 3
(scope: every file accounted for; `progress.rs`, decision 0079 and others came from
main) done; step 2 CI running on the pushed head; step 5 review (large model) running.
Known gap from the report: the editing form's "focus goes to Try Again" on a failed
load is not built (gnome-screens.md, Editing the details) — to fix in the review round.

## Next step

The review (large model, 2026-12-18) found these; the implementer fixes them all in
this slice's files, with a test wherever the logic can be pulled into a pure function
or a widget-free model, then reports:

1. Backspace's "press of its own" (`tag_entry.rs` ~657-666, ~764-786; `chip_pressed`
   ~1037-1084): the flag is cleared only on a release in the text, so after Backspace
   moves to a chip the next real press counts as a repeat, and a held Backspace on a
   chip removes every chip in turn. Clear the flag on focus leave; on a chip, a repeat
   (GDK key repeat, or a key still down) removes nothing. Test the repeat tracking.
2. An edit that fails after the viewer was left (`Edits::shown` changes only in
   `take`): in `Drop for ViewerPage` tell `Edits` the item is left (`shows(None)`), so
   the late toast names the item and has no button, and a Try Again toast already up
   is withdrawn.
3. `failure_toast` offers Try Again for `NoLibrary`; core.md says only `NoAnswer` and
   `Failed`. Fix and test.
4. Quitting (`application.rs` `quit_now` ~750-778): during the up-to-2 s wait Hoard can
   be opened again and quit twice. Set a quitting flag before the wait, so `activate()`
   does nothing (gnome-screens.md, "Opening Hoard meanwhile does nothing") and a second
   `quit()` does not send `Event::Quit` again.
5. Focus lost when the editing form hides or rebuilds what has it (`details_pane.rs`
   `show`/`draw` ~280-340, `choose_form`): focus in the tag entry when the read fails
   goes to Try Again, when the item is gone to the media; focus on the title or
   description label survives a redraw (do not rebuild `edit.head` if nothing changed,
   or move the focus as before this slice); focus in the form at a role change goes
   to the media (or the same place in the new form). The editing form's "focus goes to
   Try Again" on a failed load is part of this.
6. Ctrl+T with the suggestions open closes them; focusing the text uses
   `grab_focus_without_selecting` (Ctrl+T, the chip's "type returns to the entry", and
   the step), so typed text is not selected and replaced.
7. `focus_tags` returns whether `grab_focus` succeeded, so Ctrl+T's idle retry runs
   when the pane is not yet on screen.
8. The retry toast holds `Rc<Edits>` forever: clear `retry` on the toast's
   `dismissed`, and do not keep the viewer alive through it.
9. The spinner is per `Edits`, not per item: count slow edits by item, and show the
   spinner only for the item shown.
10. Hardening: with no title and no file name the late toast must not read "“”"; use
    the item's title, else its file name, else the toast without the item's name.
    Tab on a chosen suggestion the item already carries empties the text and keeps the
    focus in the entry.

Dropped: carried tags may be suggested while a stepped-to item's details load. The
carried tags are not known until the read answers, and adding a tag the item has is a
no-op at the server.
