# Slice: gnome-search

- Track: gnome-library, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md#search) (Search, What
  changes with width, The content header, Keyboard, States),
  [gnome.md](../design/gnome.md#navigation) (Navigation),
  [interaction.md](../design/interaction.md#search) (Search),
  [strings.md](../design/strings.md)
- Issues taken: #88 (strings for a query's mistakes)
- Model: medium (Sonnet). The hardest call left to the implementer is GTK plumbing: one
  entry and one scope switch moved between header, row and search bar as the width
  changes. Every rule is decided below.

## Goal

The GNOME app searches: Ctrl+F, Shift+Ctrl+F or typing in the grid puts the query in an
entry whose results replace the grid 150 ms after the last key. A search inside a place
has a scope switch. The row above the grid gives the count and order, or a mistake's
reason in words with the wrong span underlined. Under 500 sp the search moves into a
search bar, and a search is an entry in back and forward.

## Acceptance checks

- [ ] `cargo test -p hoard-gnome` passes with the new tests named in the plan;
  `cargo clippy -p hoard-gnome --all-targets -- -D warnings` and
  `cargo fmt -p hoard-gnome --check` are clean; `cargo xtask strings` leaves no diff.
- [ ] Every `MistakeKind` has a sentence in `strings/catalog.toml`, and
  `search::reason_in_words` maps each one with an exhaustive `match` (no `_` arm). A
  test calls it for every kind and checks it is not empty (#88).
- [ ] Ctrl+F puts the cursor in the entry. A printable key typed in the grid (not
  Space, not with Ctrl, Alt or Super) is entered there. 150 ms after the last key the
  grid shows the results; Enter shows them at once and moves focus to the grid; Down
  moves focus to the grid. (Unit tests for the key rule; the owner's run for the rest.)
- [ ] In a collection, a tag or the Inbox, the scope switch shows the place's name and
  "Everywhere" from the first character. Ctrl+F turns it to the place and
  Shift+Ctrl+F to everywhere, before or during a search. In All and at the top of Tags
  there is no switch. (Unit test of `scope_shown`; the owner's run.)
- [ ] The row above a search's grid says "38 results" ("1 result") in bold. Over
  700 sp a dimmed "in Reference › Anatomy", "in the Inbox" or "everywhere" follows; at
  its end, dimmed, the direction in force ("Newest first"). (Unit tests of
  `result_line` and `order::order_line`.)
- [ ] A wrong query underlines its first wrong span with Pango's error underline, and
  the row gives the warning icon and the reason in the error colour, then
  "· showing the last results". The grid keeps the last result dimmed and still opens
  items. An unfinished query only dims the grid. (Unit tests of `shown_mistake` and
  `underline_range`; the owner's run.)
- [ ] A search with no matches shows "No Results", with "Nothing in Anatomy matches
  this search", or "Nothing in the library matches this search". A scoped search also
  gets a Search Everywhere button that widens it. (Unit tests of `page_for`.)
- [ ] Under 500 sp the header shows the place's name and a search button; Ctrl+F, the
  button or typing opens a search bar under the header with the entry and, under it,
  the switch. Between 500 and 700 sp the switch is at the start of the row above the
  grid. Crossing 500 sp while searching keeps the text, the cursor and the results.
  (The owner's run; screenshots at 400, 620 and 1200 px.)
- [ ] Escape, the clear button, or emptying the entry goes Back to the place, as it
  was. Alt+Right brings the search back with its text, scope and scroll. Escape puts
  focus in the grid; clear and emptying leave the cursor in the entry. (The owner's
  run.)
- [ ] Keyboard Shortcuts has a Search section with "Search here" (Ctrl+F) and "Search
  everywhere" (Shift+Ctrl+F).
- [ ] CI's run on the pull request's head passes.

## Out of scope

- Suggestions, and with them Tab completion and Up and Down in the entry: slice
  `gnome-search-suggestions`, track `gnome-suggestions` on the roadmap (owner,
  2026-12-11). Until then Tab and Escape behave as they do with no suggestions open.
- Recent searches (`keep_search`, `recent_searches`): the GNOME design does not show
  them.
- Reasons that name a field's type ("Rating needs a number from 0 to 5"): `NotAValue`
  reads "Invalid value" (owner, 2026-12-11).
- Saving a search as a smart collection, and the chips builder: M3.

## Plan

Read first: gnome-screens.md's Search section and the width table, `window.rs`
(`Content`, `Visit`, `go_to`, `back`, `show`, the breakpoint), `grid/view.rs`
(`page_for`, `PageEvents`, the key controller at `EventControllerKey::new()`),
`grid/place_row.rs`, `grid/order.rs`, `navigation.rs`, and the core's
`grid/search.rs` and `query/records.rs` (`QueryCheck`, `Mistake`, `MistakeKind`,
`TextSpan`). Grids are made with `TextUnits::Chars`, so every `TextSpan` counts chars.

### 1. Strings (`strings/catalog.toml`, then `cargo xtask strings`)

Add a section "# Search (GNOME; docs/design/gnome-screens.md, Search)". Notes say
where each string shows; Android's search will reuse the reasons. Keys and texts:

| Key | Text | Fields |
|---|---|---|
| `search_clear` | Clear | label (tooltip of the entry's clear icon) |
| `search_everywhere` | Everywhere | label (the switch's second toggle) |
| `search_results` | one "{count} result", other "{count} results" | `count = "number"` |
| `search_in_place` | in {place} | `args = { place = "text" }` |
| `search_in_inbox` | in the Inbox | |
| `search_everywhere_suffix` | everywhere | |
| `search_showing_last` | · showing the last results | |
| `search_no_results` | No results | label |
| `search_no_results_in` | Nothing in {place} matches this search | `args = { place = "text" }` |
| `search_no_results_in_inbox` | Nothing in the Inbox matches this search | |
| `search_no_results_everywhere` | Nothing in the library matches this search | |
| `search_everywhere_button` | Search everywhere | label |
| `shortcuts_search` | Search | label (dialog section) |
| `shortcut_search_here` | Search here | label |
| `shortcut_search_everywhere` | Search everywhere | label |
| `order_line_newest_first` … | Newest first, Oldest first, A to Z, Z to A, Highest first, Lowest first, Largest first, Smallest first, Ascending, Descending, Random | one key each: `order_line_newest_first`, `_oldest_first`, `_a_to_z`, `_z_to_a`, `_highest_first`, `_lowest_first`, `_largest_first`, `_smallest_first`, `_ascending`, `_descending`, `_random`; not labels |

The existing `search` key ("Search") is the entry's placeholder too: widen its note to
say so.

The reasons (#88), one key each, `mistake_<snake case of the kind>`, no full stop.
`{text}` is the text of the mistake's span, as typed:

| Kind | Text |
|---|---|
| UnterminatedString | A quote is never closed |
| MissingOperand | Something to search for is missing |
| MissingKey | A field name is missing before “:” |
| MissingValue | A value is missing after “:” |
| UnclosedGroup | A bracket is opened but never closed |
| UnexpectedCloseParen | A bracket closes that was never opened |
| TooDeep | Too many brackets inside one another |
| UnknownKey | No field is called “{text}” |
| NoSuchTag | No tag is called “{text}” |
| NoSuchCollection | No collection is called “{text}” |
| SmartCollection | “{text}” is a smart collection, which a search cannot look in |
| NoSuchUser | No one is called “{text}” |
| NoSuchChoice | “{text}” is not one of this field’s choices |
| NotAValue | Invalid value |
| OperatorNotAllowed | This field cannot be compared that way |
| ListNotAllowed | This field takes only one value |
| EmptyNotAllowed | This field needs a value |
| TooLong | The search is too long |
| Other | Something in the search is wrong |

### 2. `src/search.rs` (new, pure, no GTK widgets; `gdk` key types allowed)

Pattern: `navigation.rs`, pure functions with a `#[cfg(test)] mod tests`.

```rust
/// How wide the window is, as the breakpoints say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width { Wide, Medium, Narrow } // over 700 sp, 500 to 700, under 500

/// The pause after the last key before the grid follows the text.
pub const DELAY: Duration = Duration::from_millis(150);

/// The character a key typed in the grid enters into the search, if it is one: a
/// printable character, not Space, with no Ctrl, Alt or Super (Shift is allowed).
pub fn typed_char(key: gdk::Key, state: gdk::ModifierType) -> Option<char>;

/// The mistake to mark: the first by span start whose `unfinished` is false. None
/// while the check is Good or only Incomplete.
pub fn shown_mistake(check: &QueryCheck) -> Option<Mistake>;

/// The byte range of `text` to underline for `span` (chars). An empty span underlines
/// the char before it, or the first char when it is at the start; none for empty text.
/// Clamped to the text.
pub fn underline_range(text: &str, span: TextSpan) -> Option<(u32, u32)>;

/// The text of `span` in `text` (chars), clamped.
pub fn span_text(text: &str, span: TextSpan) -> String;

/// A mistake's reason in words (exhaustive match on MistakeKind).
pub fn reason_in_words(kind: MistakeKind, span_text: &str) -> String;

/// Whether the scope switch shows: a search with text is set on a grid whose place
/// has a scope (`state.scoped_search`).
pub fn scope_shown(state: &GridState) -> bool;

/// What the row above a search's grid says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResultLine {
    /// "38 results", the dimmed suffix (none under 700 sp, or in a place with no
    /// scope), the order at the end.
    Count { count: String, suffix: Option<String>, order: Option<&'static str> },
    /// A wrong query: its reason; the order at the end.
    Mistake { reason: String, order: Option<&'static str> },
    /// Nothing known yet (no count): the row is blank but for the order.
    Blank { order: Option<&'static str> },
}

/// The row's line for `state`, whose `search` is set. The suffix is: for a search
/// not widened in a scoped place, "in " and the place's path parts' names and its own
/// name joined with " › " (`navigation::path_parts`), or "in the Inbox"; for one
/// widened from a scoped place, "everywhere"; none in a place with no scope and
/// none unless `width` is Wide. A Wrong check gives Mistake; an Incomplete one, or a
/// count not yet known, gives Count of the last count if `item_count` is known, else
/// Blank.
pub fn result_line(state: &GridState, width: Width) -> ResultLine;

/// What a change of the entry's text does. `shown` is whether the grid shown has a
/// search set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextChange {
    /// No search shown and text typed: start one.
    Start,
    /// A search shown and text still there: set it after DELAY.
    Update,
    /// A search shown and the text emptied: go Back.
    End,
    /// No search and no text.
    Nothing,
}
pub fn text_change(shown: bool, text: &str) -> TextChange;
```

Tests: `typed_char` (a letter, a shifted letter, a digit, Space, Ctrl+a, Alt+a, a
function key, Return); `shown_mistake` (Good, only unfinished, unfinished then wrong,
two wrong out of order); `underline_range` (a span in ASCII, in text with multi-byte
chars before it, empty span mid-text and at the start, span past the end, empty
text); `reason_in_words` for every kind; `scope_shown` (Inbox with text, All with
text, a tag with an empty text, no search); `result_line` (scoped Wide with path,
Inbox, widened, All, Medium without suffix, one result, Wrong, Incomplete keeping the
count, no count yet); `text_change` for its four outcomes.

### 3. `grid/order.rs`: the order in words

```rust
/// The direction in force in sentence case, for the end of a search's row:
/// "Newest first" for the added date descending, "Random" for a random order; none
/// with no order.
pub fn order_line(state: &GridState) -> Option<&'static str>;
```

Use the existing kind→direction mapping (the same pairs as `direction_*`) with the
`order_line_*` strings. Tests: added descending, title ascending, rating descending,
size ascending, random, none.

### 4. `grid/view.rs`: the page of a search

- `Page::NoMatches { place: Option<String>, inbox: bool, scoped: bool }` from
  `GridStatus::Empty { kind: EmptyKind::NoMatches { scoped } }`: `place` is the
  state's name for a collection or tag. `page_for` takes what it needs from
  `PageKind`. The status page has `system-search-symbolic`, `search_no_results`, the
  body as in the strings above (everywhere when not scoped), and when `scoped` a
  button `search_everywhere_button` (pill, suggested-action, as the other status
  buttons) calling a new `PageEvents::search_everywhere: Box<dyn Fn()>`. Replace the
  `// No search is set on a grid yet` arm. Tests in view.rs's tests: scoped in a
  collection, in the Inbox, unscoped.
- A new `PageEvents::typed: Box<dyn Fn(char)>`: the existing capture-phase key
  controller calls it with `search::typed_char`'s char and stops the event, after
  every key it already handles.
- While the state's search is set and its check is not Good, the grid view (the
  `GtkGridView`, not the page) has the CSS class `dim-label`, which libadwaita draws
  at reduced opacity; tiles still take clicks.
- `GridPage::set_search_row(&self, line: Option<ResultLine>)` and
  `GridPage::set_row_start(&self, widget: Option<&gtk::Widget>)`, passed to the
  `PlaceRow`, below. The page computes the line itself from each state it gets, with
  `search::result_line(state, width)`. `GridPage` gets `set_width(Width)` in place of
  `set_narrow(bool)`, where narrow is `width != Wide`, as now.

### 5. `grid/place_row.rs`: the result line

`PlaceRow` gets a second mode. With a `ResultLine` set, it hides the path bar and
shows, at its start: an optional start widget (the scope switch between 500 and
700 sp), then the count label (CSS `heading`) and the suffix (`dim-label`). For a
Mistake it shows `dialog-warning-symbolic` and the reason (both with CSS class
`error`), then `search_showing_last` (`dim-label`). At its end it shows the order
(`dim-label`, body text) where the count label sits today. Layout keeps the
existing rules: laid out by text direction, the end part hidden when it does not fit
(`navigation::fits`). Back to the path and count when the line is set to `None`.
`set_start(&self, widget: Option<&gtk::Widget>)` parents the widget (unparenting it
from wherever it was first).

### 6. `window.rs`: the search

New fields in `Content`:

- `entry: gtk::Entry`: primary icon `system-search-symbolic`, placeholder
  `strings::search()`, secondary icon `edit-clear-symbolic` with tooltip
  `search_clear`, shown only while the entry holds text. Max width 440 sp above
  700 sp (`max-width-chars` around 50, centred in the header, `hexpand` below it).
  Insensitive while no grid is shown or the state is not `searchable`.
- `scope: adw::ToggleGroup` of two toggles named `place` and `everywhere`. The place
  toggle's child is a `GtkLabel` with the place's name (`title_of`), ellipsized at the
  end with `max-width-chars` 16 (about 160 sp); the other is labelled
  `search_everywhere`. Visible when `search::scope_shown`.
- `search_box: gtk::Box` (horizontal, spacing 6): the entry and, over 700 sp, the
  scope switch; it is the header's title widget above 500 sp.
- `search_bar: gtk::SearchBar` added as a top bar after the header (before the
  banner). Its child is a vertical box: the entry, and under it the scope switch,
  centred. Do not set its `key-capture-widget`: typing is ours. Call
  `search_bar.connect_entry(&entry)` only if it does not take Escape for itself; if it
  does, leave it out and say so in the State.
- `search_button: gtk::ToggleButton` (`system-search-symbolic`, tooltip
  `strings::search()`), packed at the header's end before View Options, visible only
  under 500 sp, bound both ways to `search_bar`'s `search-mode-enabled`.
- `width: Cell<Width>`, `pending_everywhere: Cell<bool>`, `delay: RefCell<Option<glib::SourceId>>`,
  `syncing: Cell<bool>` (set while the app writes the entry or the switch itself, so
  its own writes start nothing), `waiting: RefCell<Option<Rc<GridPage>>>` (below).

**Width.** Add a second `adw::Breakpoint` with `max-width: 500sp` after the 700 sp
one. Only one breakpoint applies at a time, the last that matches, so it repeats the
700 one's three setters, and also sets the header's `title-widget` to the
`adw::WindowTitle` (the 700 one and none leave it as `search_box`; set
`title-widget` to `search_box` at build) and `search_button` visible. Replace the
apply and unapply handlers with one `connect_current_breakpoint_notify` on the window
that maps the current breakpoint to `Width` and calls `Content::set_width`. That
moves the entry and the switch: Wide, the entry and the switch in `search_box`;
Medium, the entry in `search_box` and the switch in the grid page's row start
(`GridPage::set_row_start`); Narrow, both in the search bar's box, and the search bar
opened if a search is shown or the entry has focus. Moving the entry keeps its text
and cursor; if it had focus, give it focus again after the move. Then it passes the
width to the grid page.

**Starting.** On the entry's `changed`, unless `syncing`, `search::text_change`:

- `Start`: make a grid of the place shown (`core.grid(place, …)`, as `show` does), set
  `GridSearch { text, everywhere: pending_everywhere || !scoped }` on it, and keep it
  as the waiting page: a `GridPage` built but not put in `grid_bin`. The page shown
  stays until the waiting page's state is not `Loading`. Then it becomes a visit:
  `history.visit(leaving())` and the waiting page is put in `grid_bin` the way
  `show` puts a page, laid out from the old one's width. While it waits, further
  text changes set the search on the waiting page's model. Escape, clear or emptying
  while it waits drops it with no visit. If `set_search` errs, log it as `show` logs
  and drop it.
- `Update`: cancel the pending delay and arm a 150 ms `glib::timeout_add_local_once`
  (`search::DELAY`) that sets `GridSearch { text, everywhere: current scope }` on the
  shown model. Enter cancels it and sets at once, then focuses the grid.
- `End`: `Content::end_search(focus_grid: false)`.

`Content::end_search(focus_grid)`: cancels the delay, drops a waiting page, and goes
`back()` if a search is shown; with `focus_grid` the grid takes focus, otherwise the
entry keeps it. Escape in the entry (a key controller on the entry) calls it with
`true`; the clear icon with `false`, after emptying the entry under `syncing`.
Escape with no search and an empty entry puts focus in the grid. Down in the entry
focuses the grid.

**Keeping the entry in step.** After every `show` (visit, back, forward, sidebar),
under `syncing`: the entry's text is the shown state's `search.text` or empty; the
switch is on `everywhere` or `place` from `search.everywhere`; `pending_everywhere`
resets to false; the underline is redrawn. A search visit has the same `Location` as
its place, so `title_of`, the sidebar's row and Up behave as for the place.

**Each state** of the shown grid (`state_changed`): set the entry's attributes to a
`pango::AttrList` with one `AttrInt::new_underline(pango::Underline::Error)` over
`search::underline_range(text, mistake.span)` of `shown_mistake`, or none; refresh
`scope` visibility and its place label; refresh the window title as now.

**The switch.** Its `active-name` notify, unless `syncing`, sets the shown model's
search to the same text with `everywhere` = the new value (no visit, no delay). With
no search shown it sets `pending_everywhere`.

**Actions.** `win.search` (Ctrl+F) and `win.search-everywhere` (Shift+Ctrl+F): under
500 sp open the search bar first. Focus the entry; with a search shown select all
its text, and set the switch to `place` or `everywhere` (which sets the search, as
above); with none, set `pending_everywhere` to false or true. `PageEvents::typed`
does the same as Ctrl+F without selecting, then appends the char at the end of the
entry and puts the cursor after it. `PageEvents::search_everywhere` sets the switch
to `everywhere`. Register the accelerators where the others are set
(`application.rs`).

**The search button** closing the bar with a search shown calls
`end_search(true)`.

### 7. `dialogs.rs`

A Search section, after Library: `shortcut_search_here` Ctrl+F,
`shortcut_search_everywhere` Shift+Ctrl+F, as the other sections are built.

### 8. Documents, in the same commits as the behaviour

The decisions above are already in gnome-screens.md, gnome.md and the roadmap. Left
for the implementer: in gnome-screens.md's "Left to the slices that build it", strike
the items this slice settles (the error underline on a `GtkEntry`, a custom entry in
a `GtkSearchBar`, an `AdwToggleGroup` in a header bar's title), each with what was
found and the date; and any fact the build finds that the design gets wrong.

## Decisions made here

- Escape, the clear button and emptying the entry act as Back: the search stays in
  forward for Alt+Right (owner, 2026-12-11; gnome-screens.md, History).
- A bad value reads "Invalid value" (owner, 2026-12-11; gnome-screens.md, A mistake
  and Reasons in words).
- Suggestions are not in this slice: `gnome-search-suggestions`, in a new track
  `gnome-suggestions` after `gnome-library` (owner, 2026-12-11; ROADMAP.md).
- One entry and one scope switch are moved between header, row and search bar,
  instead of two entries kept in step: the same text, cursor and results carry over
  with nothing to copy (owner's approval, 2026-12-11; gnome-screens.md,
  Search in a narrow window).
- A search visit has its own grid, and the place's page stays until the search's
  grid answers, so the place behind it is kept as it was and nothing flashes
  (orchestrator, from the core's model; gnome.md, Navigation).
- The suffix ("in Reference › Anatomy", "everywhere") shows only over 700 sp, as the
  narrow mockups have it; the end of the row is the direction alone ("Newest first"),
  as the mockups have it (owner's approval, 2026-12-11; gnome-screens.md).

## State

Approved by the owner, 2026-12-11, with the orchestrator's three calls under Decisions.

Built: all eight steps. Local checks: `cargo test -p hoard-gnome` (201 passed), clippy
`--all-targets -D warnings` clean, `cargo fmt`, `cargo xtask strings` no diff. Not run:
the GUI (the owner's run). The search bar is not connected with `connect_entry`, so the
app handles Escape itself. A search's waiting grid is promoted when its state is neither
`Loading` nor `refreshing` (the core sets `refreshing` while a search's first read is out).
A key typed in the grid with a search shown leaves the scope as it is.

Orchestrator's check (2026-12-11): step 1 local checks re-run and pass (201 tests,
clippy, fmt, strings unchanged; 19 arms in `reason_in_words`, no `_`); GUI checks go
to "Not verified" and the owner's run. Step 3 scope: every changed file is the plan's.
Step 2: CI running on 4a47bf4. Step 5: Opus review running. Noted for the fix round:
`Content::show` reads the replaced page's width after taking it (always 0, since
gnome-places); a tag's suffix reads "in Tags › sketch" (drop the Tags root); the
struck-through "Left to the slices" items are rewritten as present facts.

## Next step

The review's fix round (Opus review, 2026-12-11; CI passed on 4a47bf4 before it). Fix
each, with a test where the item says so, then update State. Not reviewed again.

1. **Promotion waits for the search itself.** `refreshing` is never set by a search's
   first read (only by `reload`), so the State line about it is wrong and a waiting
   grid is promoted on the place's own reads: an Incomplete first character (`"`)
   promotes a copy of the place labelled "N results". In `hoard-core`, add to
   `GridState` (records.rs) `#[uniffi(default = false)] pub showing_results: bool`:
   "The tiles are a search's results: from the first answer installed for a search
   until the search ends." Set it in `Data::derive` from `self.reading.is_some()`.
   Core test in `crates/hoard-core/src/grid/search/tests.rs`, in the pattern of the
   tests there: false before the search's answer, true after, false after
   `set_search(None)`, and false for a search set with Incomplete text. In
   `window.rs` `waiting_changed`, promote only when `state.showing_results` or the
   status is `Failed`; drop the `refreshing` test. While a page waits: the shown
   (place) page's grid dims when the waiting state's check is not Good, and when it
   is Wrong its row shows the waiting state's `ResultLine::Mistake` (a
   `GridPage::set_line_override(Option<ResultLine>)`, cleared on promotion or drop).
   Fix the State line.
2. **The entry's width.** Over 700 sp the entry is at most 440 sp and centred; 500 to
   700 sp it is as wide as there is room. Drop `set_width_chars(50)`; give the entry a
   small `width-chars` (10), `hexpand`, inside an `adw::Clamp` with `maximum-size`
   440 and `unit` `Sp`; the title box (clamp, then the switch over 700 sp) is `hexpand`
   and `halign` Fill, not Center. The header must not be clipped at 701 sp with a
   scoped search.
3. **Last shown with a search.** `Window::last_shown` keeps the place's position, not
   the search's: when the grid shown has a search, the position is the
   `kept.first_shown` of history's newest back entry if its place is the same, else 0.
   Unit-test the choice as a pure function if it fits in `navigation.rs`.
4. **Focus on promotion.** If the focus was in the old page (or Enter or Down asked for
   the grid while waiting), the promoted grid takes focus.
5. **The scope switch at 500 to 700 sp in the Inbox.** A page's row shows whenever it
   holds a visible start widget or a result line, also in places that have no row of
   their own.
6. **Narrow bar after going elsewhere.** Under 500 sp, `show` of a grid with no search
   closes the search bar unless the entry has focus (the clear icon keeps it open).
7. **The sidebar's row during a search** goes to the place's top level as a visit,
   leaving the search in Back (owner, 2026-12-11): in `choose`, "already there"
   needs the shown grid to have no search. Write it into gnome-screens.md's sidebar
   bullet.
8. **A tag's suffix** drops the Tags root: "in anatomy › sketch" (owner, 2026-12-11),
   in `search::result_line`, with its test. Write it into gnome-screens.md.
9. **`Content::show` reads the replaced page's width after taking it**, so it is
   always 0 (since gnome-places): read the width before the old page is taken.
10. **Design file:** gnome-screens.md's "Left to the slices" items this slice settled
    are rewritten as present facts in the Search section (what was built, unseen
    until the owner's run) and removed from that list, not struck through.

Run `cargo test -p hoard-gnome`, `cargo test -p hoard-core --lib grid::search`, clippy
on both crates, `cargo fmt --all --check`, `cargo xtask strings`.
