# Slice: gnome-search-suggestions

- Track: gnome-suggestions, milestone M2
- Design areas: [gnome-screens.md, Suggestions](../design/gnome-screens.md#suggestions)
  and [The entry](../design/gnome-screens.md#the-entry); [gnome.md](../design/gnome.md)
  (the engineering, beside the paragraph on `tag_entry.rs`);
  [core.md](../design/core.md), `query_editor`, for reading only
- Issues taken: #226
- Model: medium; the hardest decision left is laying out a `GtkPopover` whose parent is a
  `GtkEntry`, for which step 3 gives the calls to use

## Goal

Typing in the GNOME app's search entry lists the tags and search keys that complete the
word at the cursor, in a popover hung from the entry, and Tab or a click completes it.

## Acceptance checks

- [ ] Completing replaces the suggestion's span and puts the cursor after one space: the
  space is added, or the one already there is used; a key (`rating:`) gets no space and
  the cursor follows its colon. Spans are in characters. Unit tests: a word at the end, in the
  middle (`cat ske| dog`), after `-`, with characters over one byte before it, a quoted
  name, a key.
- [ ] With the popover open, Up and Down go through the rows and round, Tab completes the
  row highlighted, Escape closes the popover and leaves the text and the search; Enter is
  left to the entry's own handler. With it closed, Tab, Escape and Down do what they do
  now. With Ctrl, Alt or Super, and for Shift+Tab, the keys pass. Unit tests of the pure
  rule.
- [ ] The first row is highlighted when the rows show, and again when they change.
- [ ] "Tags" and "Fields" head the rows only when both kinds are present. Unit test.
- [ ] A completion made of rows for an older text or cursor changes nothing. Unit test.
- [ ] Completing reaches the search as one change of the text: no empty text in between,
  which would end the search (read in the code: `syncing` is set around the edit and
  `text_changed` is called once after).
- [ ] The popover shows under the entry at its start edge and width over 700 sp, from 500
  to 700 sp and under 500 sp: the orchestrator's screenshots under headless Weston.
- [ ] Add With Options' and the details' tag entry behave as before: their tests pass
  unchanged except for the path of what moved.
- [ ] Issue #226: while a page other than the grid shows in the library (No Results, an
  empty place, a failed load, counting), a printable key that nothing else took is
  entered in the search entry, wherever the focus is in the window. Not with the viewer
  or a dialog open, not from a popover or a text field, and not Space or a key with Ctrl,
  Alt or Super. Unit test of the pure rule; whether the key arrives in the running app
  is the owner's look.
- [ ] CI is green on the pull request's head commit.

## Out of scope

- Suggesting values, operators, `or`, `-` or parentheses: issue #101.
- Matching without regard to accents: issue #215.
- Grouping digits in the counts ("1,204"): issue #208.
- Recent searches; a second part on a field's row; any change to the core.

## Plan

1. **`crates/hoard-gnome/src/suggestions.rs`** (new): what the tag entry's rows and the
   search's share. Move here from `tag_entry.rs`, unchanged, with their tests: `label`,
   `tag_row`, `bold_bytes`; make them `pub`. `tag_entry.rs` uses them from there.
   `move_selection` stays in the tag entry, whose rule differs (it can choose none). Add
   `pub fn field_row(suggestion: &Suggestion) -> gtk::Box`: no icon, `shown` with `bold`
   in bold, nothing at its end.

2. **`crates/hoard-gnome/src/search_suggestions.rs`** (new), first the rules, with no
   widgets, test-first:
   - `pub struct Completion { pub start: i32, pub end: i32, pub insert: String, pub cursor: i32 }`
     and `pub fn completion(text: &str, suggestion: &Suggestion) -> Completion`, in
     characters, clamped to the text. A replacement ending in `:` whose kind is `Field`
     gets no space. Otherwise, when whitespace follows the span, none is added and the
     cursor goes past the one there; else a space is added. Prior art:
     `applySuggestion` in Android's `SearchText.kt`.
   - `pub enum KeyAction { Choose { down: bool }, Complete, Close, Pass }` and
     `pub fn key_action(open: bool, key: gdk::Key, state: gdk::ModifierType) -> KeyAction`.
   - `pub fn step(chosen: usize, rows: usize, down: bool) -> usize`, going round.
   - `pub fn has_headings(rows: &[Suggestion]) -> bool`.
   - `Rows { text: String, cursor: u32, suggestions: Vec<Suggestion>, chosen: usize }` with
     `fn chosen_for(&self, text: &str, cursor: u32) -> Option<&Suggestion>`: none when the
     text or the cursor is not the one the rows are for.

3. **The widget**, `SearchSuggestions`, in the same file, after `TagEntry`'s popover:
   - `pub fn new(entry: &gtk::Entry, complete: impl Fn(Completion) + 'static) -> Rc<SearchSuggestions>`,
     `set_editor(Arc<QueryEditor>)`, `text_changed()`, `close()`,
     `key(key, state) -> glib::Propagation`.
   - A `GtkPopover` as the tag entry builds it (`autohide` off, no arrow, not focusable,
     class `menu`), parent the entry, unparented on the entry's `destroy`. Its child is a
     vertical box: the `GtkListBox` (classes `navigation-sidebar`, `hoard-suggestions`,
     not focusable, single selection, activated by one click), a separator, and a
     dimmed, wrapping label with the hint. The headings come from the list's header
     function, so that a row's index is its suggestion's.
   - **Asking.** `text_changed()` numbers the change (`generation`) and spawns a local
     future that reads the entry's text and `position()` only when it runs (inside the
     entry's `changed` signal the cursor has not moved yet), stops if a newer number is
     there, awaits `editor.suggest(text, cursor, 8)`, and stops again if a newer number is
     there or the entry no longer has the focus. No rows, or an error, closes the
     popover. The rows shown stay until the answer replaces them. `notify::cursor-position`
     asks again only while the popover is open; it never opens it.
   - **Closing** (`close()`) raises the number too, so that an answer on its way opens
     nothing: on Escape, on the entry losing the focus (`GtkEventControllerFocus`,
     `contains-focus`), and when the window's surface changes width
     (`notify::width`, connected on the entry's `realize`, disconnected on `unrealize`),
     since the width is measured when the rows show.
   - **Placing.** As the tag entry does: `list.set_width_request(entry.width())` less the
     popover's own padding if it shows wider than the entry, and `set_pointing_to` the entry's whole rectangle; then `popup()`.
     `GtkEntry` has no layout manager to lay a popover child out again, so call
     `present()` after `popup()` whenever the rows changed while it was open.
   - A row's click, and Tab, call `complete` with `completion(...)` of
     `Rows::chosen_for` the entry's text and cursor now. When the rows are for an older
     text, Tab does nothing and is still taken, so that the focus stays.

4. **`window.rs`** (`Content`): make one `SearchSuggestions` for the entry.
   - `text_changed` calls `suggestions.close()` when `syncing` (back, forward and ending a
     search write the entry), else `suggestions.text_changed()`; on empty text `close()`.
   - The entry's capture-phase key controller asks `suggestions.key(key, state)` first and
     goes on to its Escape and Down only when that gives `Proceed`.
   - Enter (`connect_activate`) closes the suggestions before anything else.
   - The `complete` callback sets `syncing`, deletes `start..end` and inserts the text with
     the entry's `delete_text` and `insert_text`, sets the position, clears `syncing`, and
     calls `text_changed()` once. Take care that `syncing` is off by then, or the search
     does not follow.
   - `set_core` gives it an editor made with `TextUnits::Chars`, beside the two there.
   - `set_width` closes it before the entry moves.

5. **Typing on a status page** (issue #226). When the grid's view is unmapped GTK moves the
   focus elsewhere, so the view's own key handler cannot serve. Add a bubble-phase
   `GtkEventControllerKey` on the window (`window.rs`) that calls `Content::typed` with
   `search::typed_char(key, state)` when `search::typing_starts(...)` allows:
   `pub fn typing_starts(grid_shown: bool, viewer: bool, dialog: bool, focus_takes_text: bool) -> bool`
   in `search.rs`. `GridPage` gets `pub fn shows_grid(&self) -> bool` (its stack's visible
   child is `GRID`); with no page there is nothing to search. `focus_takes_text` is the
   window's focus being a `gtk::Text`, a `gtk::TextView` or inside a `gtk::Popover`. The
   grid's own handler stays as it is.

6. **Strings** (`strings/catalog.toml`, then the generator, `docs/design/strings.md`): one
   new string, `search_suggestions_hint`, "Tab completes, Enter searches for what is
   typed". The headings are `place_tags` and `details_fields`; add this use to their
   notes.

7. **CSS**: the rule for `popover.menu list.hoard-suggestions > row:selected` already
   covers this list; bring its comment up to date. Add only what the hint and the
   headings need.

8. **Docs**: `gnome-screens.md`, Suggestions: what is built, in its "As built" manner
   (the decisions below are already in it);
   `gnome.md`: a paragraph on `search_suggestions.rs` and `suggestions.rs` beside the tag
   entry's.

Tests are unit tests in the files, as the crate's others are; nothing in this crate's tests
starts GTK. Local commands: `cargo test -p hoard-gnome <name>`, `cargo clippy -p
hoard-gnome`, `cargo fmt --all`, each under `timeout`.

## Decisions made here

By the owner, 2026-12-22, in
[gnome-screens.md](../design/gnome-screens.md#suggestions):

- The first row is highlighted as soon as the list shows, as the picture has it, and Tab
  completes the row highlighted.
- Issue #226 is taken into this slice.

Settled by what is already decided: a completed key gets no space, since `rating: 4` is a
mistake in the query language, and Android's search already does so.

## State

Approved by the owner, 2026-12-22, with issue #226 added.

Steps 1 to 8 are built. `cargo test -p hoard-gnome` (498 passed) and
`cargo clippy -p hoard-gnome --all-targets` pass. Nothing has been seen on a screen: the
popover's placing and width at the three window sizes, and typing on a status page in the
running app, are still to be looked at.

Checked by the orchestrator, 2026-12-22, in a debug build of b6ffe1e3 under headless Weston,
with keys sent to the app's own key controllers by a temporary hook: at 1200 px and 640 px the
popover hangs from the entry at its width; the first row is highlighted; Down then Tab
completed "por" to "Porch " and the search followed; Escape closed the popover, and a second
Escape ended the search; headings show with both kinds; a key on No Results reached the
entry. Faults seen there, and by the independent review (which has run), are below.

## Next step

The implementer fixes these, in this order, then runs the crate's tests and clippy:

1. **The popover is measured before the entry is laid out.** In a window under 500 sp,
   typing in the grid opens the search bar and enters the character at once, so the rows
   show while the entry has no width yet: the popover came up 225 px wide, left of the
   window, and stayed so. Have it follow the entry: split the placing out of `show()` into
   `place()`, keep the entry's rectangle in the window's coordinates (`compute_bounds`
   against the root) that it was last placed for, and on the entry's frame clock's
   `after-paint` (connected on `realize`, disconnected on `unrealize`, in place of the
   surface's `width` watch) call `place()` again, with `present()`, when the popover is visible and
   that rectangle has changed. This replaces closing on a change of the window's width.
   No tick callback: it would keep the clock running.
2. **A row wider than the entry widens the popover** and, centred as it is by default,
   moves it off the entry's start edge. Put the popover's content in an `AdwClamp`
   (unit px) whose `maximum-size` and `tightening-threshold` are the entry's width and
   whose `width-request` is it too; ellipsize at the end the name, parent and alias labels
   in `suggestions.rs` (`label`); give the popover `halign` start. The tag entry has no
   clamp, so its popover keeps its natural width. Drop the hint's `max_width_chars` if the
   clamp makes it needless.
3. **An answer for a cursor that has moved opens rows that complete nothing.** After the
   await, also stop when the entry's text or `position()` is not what was asked for. With
   the popover closed nothing asks again, which is right: moving the cursor never opens
   it. Make the check a small pure function with a unit test.
4. `KP_Up` and `KP_Down` act as Up and Down in `key_action`, with a test.
5. `tag_entry.rs`: the doc comment left above `new_row` belongs to `label`, which moved.
6. `gnome-screens.md` and `gnome.md`: bring what they say of the width, of names too long
   (now cut with an ellipsis) and of closing on a change of width to the above.

Dropped from the review: closing on an input method's preedit. On Wayland the compositor
takes those keys first, and Escape and Down already behaved so.
