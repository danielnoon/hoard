# Slice: gnome-view-options

- Track: gnome-library, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md#view-options) (The content
  header; A grid: Tiles, Keyboard, Scrolling, View options; Keyboard Shortcuts),
  [gnome.md](../design/gnome.md#settings) (Settings, Grid),
  [interaction.md](../design/interaction.md#grids) (Grids, Browsing a grid, What each
  screen needs from the core: A grid), [core.md](../design/core.md#what-lives-in-the-core)
  (`GridModel::set_order`, `GridState.order`, `default_order`, `sortable`, `own_order`,
  `GridOrder`, `kept.json`'s `orders`), [strings.md](../design/strings.md)
- Issues taken: #139
- Model: medium. The hardest decision left to the implementer is keeping the popover's
  radio items and the window's stateful actions in step with `GridState.order` as the
  grid's states arrive, without a choice feeding back into a second `set_order`. It is
  main-loop state over patterns `gnome-grid` and `gnome-places` set (stateful
  `gio::SimpleAction`s, `GridPage::take`, the kept-position restore). There is no
  concurrency, protocol state or security check in it.

## Goal

In the GNOME app the header's View Options popover sets the place's sort and its
direction from the orders the core lists, gives Shuffle Again for a random order, and
sets the tile size, which Ctrl+Plus and Ctrl+Minus step through and which is kept in
the app's settings file.

## Acceptance checks

Pure logic is tested with no GTK in `cargo test -p hoard-gnome`, with clippy and
`cargo fmt --check` clean on the crate and `cargo xtask strings` leaving nothing
changed. Observations are made under headless Weston (`--renderer=pixman
--idle-time=0`, `weston-screenshooter`, as `gnome-grid` and `gnome-places` did). Use
`XDG_*_HOME` in a scratch directory, over the library of plan step 12. Window
actions are driven over D-Bus with `gdbus call --session --dest dev.beaw.Hoard
--object-path /dev/beaw/Hoard/window/1 --method org.gtk.Actions.Activate <name>
<params> {}`, and app actions on `/dev/beaw/Hoard`. Do not use Broadway: it crashes
when a page is replaced. Each observation marked "screenshot" is kept as one.

**The button and the popover**

- [ ] The content header has a `GtkMenuButton` at its end, `view-sort-descending-symbolic`,
  tooltip "View Options", whose `GtkPopover` holds, top to bottom: the heading "Sort" and
  the sort list, a separator, the direction (or Shuffle Again, or nothing), a separator,
  the heading "Tile Size" and the four size toggles. `win.show-view-options` pops it up.
  Screenshot in All, at 1200 × 760.
- [ ] The popover stays open after a sort, a direction, Shuffle Again or a size is chosen,
  until it is dismissed (Escape, a click outside). Observed: screenshots taken after each
  choice still show it.

**The sort**

- [ ] The sort list is one radio item (`GtkCheckButton`s in one group) per entry of
  `order::options(state)`. In order: "Collection Order" first where `state.own_order`;
  then each `state.sortable` field in the core's order (the 17 built-in keys, Title
  first, then the custom fields), with nothing left out or reordered; then "Random".
  The list scrolls inside the popover, at most 360 px high. The one checked is the order in force (`state.order`, else
  `state.default_order`), its key matched to a `sortable` key ignoring ASCII case. None
  is checked when neither is known or the key is not in `sortable`. Unit tests of
  `options` for All with `added:desc`, a regular collection on `collection`, a random
  order, an order whose key is not in `sortable`, a custom field, and no order known.
- [ ] A built-in key is named from the catalog (`sort_<key>`: "Title", "Date Created",
  "Date Added", "Length" and the rest). A custom field is named by its `name`. A key
  with neither is named by the key itself. Unit test over every key in
  `hoard_api::BUILT_IN_KEYS`: each has a name, and no two names are the same.
- [ ] Choosing a sort calls `GridModel::set_order` and scrolls the grid to its top. A
  field gets its starting direction (descending for `Date`, `Number` and `Size`,
  ascending for every other kind), Random a new seed, Collection Order
  `GridOrder::Collection`. Choosing the sort already in force does nothing: no
  `set_order`, no scroll. Unit tests of `order::choose` (the order for each target,
  `None` for the one in force, the starting direction per `SortKind`). Observed:
  `Activate sort [<'field:title'>] {}` in All scrolled down: the grid is at its top and
  "A to Z" is checked. Screenshot.
- [ ] In a regular collection "Collection Order" is first and checked on a first visit,
  and there is no direction section. Screenshot.
- [ ] The order chosen is kept for the place by the core. After `app.quit` and a restart
  the place opens in it, and `kept.json` holds it under `orders`. Observed for a field
  order in All and for Collection Order changed to Date Added in a collection.

**The direction**

- [ ] For a field order, two radio items worded for the field's `SortKind`: "Newest First"
  and "Oldest First" for `Date`; "A to Z" and "Z to A" for `Text`; "Highest First" and
  "Lowest First" for `Number`; "Largest First" and "Smallest First" for `Size`;
  "Descending" and "Ascending" for every other kind, a duration included (#221 stays
  open). The descending item comes first. The checked
  item is the order's `descending`. Unit test of `order::words` for every `SortKind`.
- [ ] Choosing the other direction calls `set_order` with the same key and the other
  `descending`, and scrolls to the top. Choosing the one in force does nothing. Observed:
  `Activate sort-direction [<'asc'>] {}` after Date Added gives "Oldest First" checked.
  Screenshot.

**Random and Shuffle Again**

- [ ] With a random order in force, one flat button "Shuffle Again" stands in the
  direction's place. It calls `set_order(GridOrder::Random { seed })` with a seed that
  differs from the one in force, and scrolls to the top. Unit test of `order::new_seed`:
  a draw equal to the old seed is drawn again. Observed: `Activate sort [<'random'>] {}`,
  then `Activate shuffle-again [] {}` twice. The three screenshots show the tiles in
  different orders, and `kept.json` holds a different `random:<seed>` after each.

**Tile size**

- [ ] Tile Size is an `AdwToggleGroup` of four `AdwToggle`s named `small`, `medium`,
  `large` and `extra-large`. Each holds `view-grid-symbolic` drawn at 10, 14, 18 and
  22 px, with the tooltips "Small", "Medium", "Large" and "Extra Large". The active one
  is the window's size. Choosing one re-lays the grid at once with that size's columns.
  Screenshots at 1200 × 760 with the sidebar shown: Small 7 columns, Extra Large 3
  (gnome-screens.md, Tiles).
- [ ] Ctrl+Plus (`<Control>plus`, `<Control>equal`, `<Control>KP_Add`) and Ctrl+Minus
  (`<Control>minus`, `<Control>KP_Subtract`) are `win.tile-larger` and
  `win.tile-smaller`. They step one size from anywhere in the window's library page, and
  each is disabled at its end. Unit tests of `TileSize::larger` and `smaller` at every
  size. Observed: `org.gtk.Actions.Describe tile-larger` answers disabled at Extra
  Large, and `tile-smaller` at Small.
- [ ] A change of size keeps the tile at the top of the view in view. Observed: scrolled
  to about position 300 at Medium, `tile-larger` twice then `tile-smaller` once. A
  screenshot after each shows the same picture in the top row. `last_shown` in
  `kept.json` after `app.quit` is within one row of where it was before.
- [ ] Every grid shown later uses the size: one made by going into a folder tile, and one
  rebuilt by Back. Observed: Small in All, into a collection and Back. Both are at
  Small. Screenshot.
- [ ] The size is kept in `settings.ini` as `[view] tile-size=` `small`, `medium`,
  `large` or `extra-large`. It is written at each change and read at start. A missing,
  unknown or garbled value gives Medium. Writing it keeps the window, background and
  sharing groups, and they keep it. Unit tests in `settings.rs` as its present tests do.
  Observed: Large survives `app.quit` and a restart.

**Where the sort shows**

- [ ] The Sort and direction sections show only while a grid of All, the Inbox, a
  collection or a tag is shown and has its order (`state.order` or
  `state.default_order` known). At Tags, before a grid has its order, and with no grid
  (the library starting, stopped or not started) the popover shows Tile Size alone
  (owner, 2026-12-11). Unit tests of `order::offers_orders(place)` and of `options`
  answering `None` with no order known.
- [ ] **#139.** `settings.ini` is written through `glib::KeyFile::save_to_file` (or an
  equivalent that writes a temporary file, syncs its data and renames it over the old
  one). A file over 64 KiB is not read and gives the defaults. A width or height over
  32768 is taken as the default, as one under the minimum is. Each write starts from the
  key file as loaded, so a group or key this build does not know is kept. Unit tests:
  an oversized file gives the defaults; `width=2147483647` gives the default size; an
  unknown group and key written by hand survive `set_window`, `set_background`,
  `set_sharing` and `set_tile_size`; no temporary file is left after a write.
- [ ] The sort list follows the grid's states while the popover is open. When a regular
  collection's kind is read, "Collection Order" appears. When custom fields are read,
  they appear. When the order in force changes, the checked item follows. Unit-tested
  through `options`. Observed: the popover opened at once on entering a regular
  collection.

**Keyboard Shortcuts and documents**

- [ ] Keyboard Shortcuts lists "Larger Tiles" (Ctrl+Plus) and "Smaller Tiles" (Ctrl+Minus)
  under Library. Screenshot of the dialog (`app.shortcuts`).
- [ ] gnome-screens.md (View options as built), gnome.md (Settings: the `view` group's
  row, the write of #139; Grid gains a View options paragraph) and the strings catalog
  change in this slice's diff.

## Out of scope

- A search's order, which lasts for the search and is not kept, and the view options
  during a search: `gnome-search`.
- The Trash and its "when trashed" order: the GNOME app of M2 never shows the Trash
  (`trashed_order` is left out of the list, `GridOrder::Trashed` gets the date wording if
  it is ever in force).
- Wording a duration "Longest First" and "Shortest First", and starting it descending:
  issue #221, a design call for both apps, left open (owner, 2026-12-11).
- A label beside the scrollbar showing the sort value: the owner left it out of M2
  (gnome-screens.md, Scrolling).
- Ctrl+0 to reset the size, and a pinch to zoom the grid: not in the design. File an
  issue if wanted.
- Digit grouping and the counts: #208.
- A toast when an order cannot be kept: a failed `set_order` is logged only
  (orchestrator, 2026-12-11).
- Items of kind Other showing the image icon: #206.

## Plan

1. **Pure order logic, `crates/hoard-gnome/src/grid/order.rs`** (new, no GTK; add `pub
   mod order;` to `grid/mod.rs` with a doc line, as the other modules have). It follows
   `layout.rs` and `navigation.rs`: plain functions over the core's records, unit-tested
   at the bottom of the file.
   - `pub enum Words { Date, Text, Number, Size, Other }` and `pub fn words(kind:
     SortKind) -> (&'static str, &'static str)`, the descending label then the ascending
     one. `Date`, `Text`, `Number` and `Size` map as the checks say. Every other kind
     is `Other`: "Descending" and "Ascending" (owner, 2026-12-11).
   - `pub fn first_descending(kind: SortKind) -> bool`: the starting direction when a
     field is chosen anew: true for `Date`, `Number` and `Size`, false for the rest
     (orchestrator, 2026-12-11).
   - `pub fn sort_name(field: &SortField) -> String`: `strings::sort_<key>()` for a
     built-in key (a `match` over the 17 keys of `BUILT_IN_KEYS`), else `field.name`,
     else `field.key`.
   - A sort's action target is a string. `"collection"`, `"random"` or
     `"field:<key>"` (the prefix keeps a custom key such as `random` apart). Use `pub
     fn target(order: &GridOrder) -> Option<String>` (`None` for `Trashed`) and `pub fn
     parse_target(text: &str) -> Option<Target>`, with `pub enum Target { Collection,
     Random, Field(String) }`.
   - `pub struct SortRow { pub target: String, pub name: String }` and `pub enum
     DirectionRow { None, Pair { descending: &'static str, ascending: &'static str,
     chosen_descending: bool }, ShuffleAgain }`, `pub struct Options { pub sorts:
     Vec<SortRow>, pub chosen: Option<String>, pub direction: DirectionRow }`.
     `pub fn options(state: &GridState) -> Option<Options>`: `None` (Tile Size alone)
     when `!offers_orders(state.place)` or neither `order` nor `default_order` is known.
     Otherwise Collection Order first where
     `own_order`, the `sortable` fields in order, then Random. `chosen` is the target of
     `state.order.or(default_order)`, the key replaced by the `sortable` key it matches
     ignoring ASCII case, and `None` when there is no match. `direction` is `Pair` for a
     field order (an unmatched key's kind is `Other`), `Trashed` with the date's words,
     `ShuffleAgain` for random, `None` for Collection.
   - `pub fn choose(state: &GridState, target: &Target, seed: impl FnOnce() -> u32) ->
     Option<GridOrder>`: `None` when the target is the order in force (a random order in
     force counts as Random); otherwise the order to set (a field with
     `first_descending` of its kind, Random with `seed()`). `pub fn with_direction(state:
     &GridState, descending: bool) -> Option<GridOrder>`: the field (or `Trashed`) order
     in force with `descending`, `None` when unchanged or not a field order.
   - `pub fn new_seed(old: Option<u32>, mut draw: impl FnMut() -> u32) -> u32`: draws
     until the value differs from `old`. The app passes `glib::random_int`. No new
     dependency.
   - `pub fn offers_orders(place: Place) -> bool`: true for All, Inbox, Collection and
     Tag.
2. **`TileSize`, `crates/hoard-gnome/src/grid/layout.rs`**. Remove the `dead_code`
   allowance and the "medium until" comment. Add `pub const ALL: [TileSize; 4]`, `pub fn
   larger(self) -> Option<TileSize>`, `pub fn smaller(self) -> Option<TileSize>`, `pub
   fn name(self) -> &'static str` (`small`, `medium`, `large`, `extra-large`: the
   settings value and the toggle's name) and `pub fn from_name(text: &str) ->
   Option<TileSize>`, `pub fn icon_pixels(self) -> i32` (10, 14, 18, 22). Unit tests for
   each.
3. **Settings, `crates/hoard-gnome/src/settings.rs`**. Add a group `const VIEW: &str =
   "view"` with key `tile-size`. Add `tile_size: TileSize` to `Settings`, read by a
   `read_tile_size(path)` that gives `TileSize::default()` for anything missing or
   unknown (as `read_sharing` does). Add `pub fn tile_size(&self) -> TileSize` and `pub
   fn set_tile_size(&mut self, size: TileSize) -> std::io::Result<()>`, written in
   `write()` beside the other groups. Tests follow
   `sharing_defaults_to_off_and_reads_back_beside_the_other_groups`.
4. **`GridPage`, `crates/hoard-gnome/src/grid/view.rs`**.
   - `GridPage::new` takes `size: TileSize` in place of `TileSize::default()`.
   - `pub fn set_size(self: &Rc<Self>, size: TileSize)`: when it differs, keep the top
     tile with `scroll_to.set(Some(self.first_shown()))` (unless a restore is already
     pending). Then set `size` and call `lay_out()`, which re-lays the columns, refills
     the thumbnails across 256 device pixels and runs the existing `queue_scroll`
     restore.
   - `pub fn state(&self) -> Option<GridState>`: the last state taken.
   - `pub fn set_order(&self, order: GridOrder) -> Result<(), GridError>`: calls
     `grid.set_order`. On `Ok` it drops a pending `scroll_to` and `focus_to`, sets the
     vertical adjustment to 0 and hides the pill with `changes.clicked()` (the new
     generation clears `may_have_changed`). On `Err` it returns the error, which the caller logs (step 6).
5. **The popover, `crates/hoard-gnome/src/grid/view_options.rs`** (new, GTK). `pub struct
   ViewOptions` builds the `gtk::MenuButton` (icon, tooltip `strings::view_options()`)
   and its `gtk::Popover`, holding a vertical `gtk::Box`:
   - a heading label (`heading` style) `strings::view_options_sort()`;
   - the sort list, a vertical box inside a `gtk::ScrolledWindow` (`hscrollbar-policy`
     never, `propagate-natural-height`, `max-content-height` 360, orchestrator, 2026-12-11). Each row is
     a `gtk::CheckButton` with `action-name` `win.sort` and `action-target` its target,
     which GTK draws and groups as radio items;
   - a separator, then the direction box. It holds two `gtk::CheckButton`s on
     `win.sort-direction` with targets `'desc'` and `'asc'`, or a flat `gtk::Button`
     (label start-aligned) on `win.shuffle-again`, or nothing;
   - a separator, the heading `strings::tile_size()`, and an `adw::ToggleGroup` of four
     `adw::Toggle`s (`name` from `TileSize::name`, `tooltip`, child a `gtk::Image` of
     `view-grid-symbolic` with `pixel-size` `icon_pixels`).
   - `pub fn show(&self, options: Option<&Options>)` rebuilds the sort rows only when
     their targets or names changed, and the direction box only when its kind or words
     changed. With `None` it hides the two sort sections and their separator. `pub fn
     set_size(&self, size)` sets the toggle group's `active-name` while a guard flag is
     up, so its `notify::active-name` handler (which activates `win.tile-size`) does
     not run for it. `pub fn popup(&self)`.
   - Pattern: `grid/place_row.rs` (a GTK part with a pure model fed in by `set`).
6. **Actions and wiring, `crates/hoard-gnome/src/window.rs`** (`Content` and
   `Window::new`).
   - `Content` gains `tile_size: Cell<TileSize>`, `view_options: ViewOptions` and the
     actions below. `show` passes `tile_size` to `GridPage::new`. `state_changed` (and
     `show`, for a grid with no state yet, and the library's page with no grid) calls
     `refresh_view_options()`. That function computes `order::options` from the shown
     page's `state()` (no grid gives `None`), gives it to `ViewOptions::show`, and sets
     the actions' states with `set_state`, which never activates them.
   - Stateful window actions, each a `gio::SimpleAction::new_stateful`:
     - `win.sort`, string parameter and state (the chosen target, `""` for none). On
       activate: `parse_target`, then `order::choose(state, target, || new_seed(..))`,
       then `GridPage::set_order`.
     - `win.sort-direction`, string `'desc'`/`'asc'`. On activate:
       `order::with_direction`, then `set_order`.
     - `win.shuffle-again`, no state. On activate: Random with
       `new_seed(current seed, glib::random_int)`.
     - `win.tile-size`, string state from `TileSize::name`. On activate: set
       `tile_size`, call `GridPage::set_size` on the page shown, `ViewOptions::set_size`,
       update `tile-larger`/`tile-smaller`'s enabled state, and call the
       `on_tile_size` callback.
     - `win.tile-larger` and `win.tile-smaller`, no state, enabled only when `larger()`
       or `smaller()` is `Some`, each activating `win.tile-size` with that name.
     - `win.show-view-options`, popping up the button (no accelerator; for D-Bus and
       later use).
     The sort actions are disabled while `options` is `None`. After a choice the action
     state is not set by hand: it follows the next `GridState` through
     `refresh_view_options`. A `set_order` that fails is logged with
     `eprintln!("hoard-gnome: could not set the order: {error}")` and
     `refresh_view_options` is called at once, so the radio returns to the order in
     force; there is no toast (orchestrator, 2026-12-11).
   - `Window::new` takes `tile_size: TileSize` and `on_tile_size: impl Fn(TileSize) +
     'static`, and packs the button with `content_header.pack_end`.
   - Pattern: `win.reload` and `win.go-to-path` in `Window::new` (a weak `Content` in
     each closure).
7. **The application, `crates/hoard-gnome/src/application.rs`**. Pass
   `settings.tile_size()` and a callback that calls `settings.borrow_mut().set_tile_size`
   and logs a failure with `eprintln!("hoard-gnome: could not keep the settings: …")`, as
   `set_background`'s caller does. Add the accelerators of the checks to the
   `set_accels_for_action` list.
8. **Keyboard Shortcuts, `crates/hoard-gnome/src/dialogs.rs`**. Under Library, after
   Reload: `(strings::shortcut_larger_tiles(), "<Control>plus")` and
   `(strings::shortcut_smaller_tiles(), "<Control>minus")`.
9. **Strings, `strings/catalog.toml`**, then `cargo xtask strings`. The keys PR #210
   (`track/android-library`) adds are added now under the same names and with exactly
   its texts, in one block after the grid's strings. Do not add `sort_by`, which GNOME
   does not use. Whichever track merges second resolves the catalog and regenerates
   (orchestrator, 2026-12-11). Every shared key carries `label = true`, so that GNOME
   raises it to header capitals ("Date Added", "Newest First", "Extra Large"). Android
   takes `text` as it is, so the flag changes nothing there. Its note begins "GNOME and
   Android view options,". The texts:
   - `view_options` "View options";
   - `sort_title` "Title", `sort_description` "Description", `sort_artist` "Artist",
     `sort_source` "Source", `sort_rating` "Rating", `sort_date` "Date created",
     `sort_added` "Date added", `sort_added_by` "Added by", `sort_changed` "Date
     changed", `sort_changed_by` "Changed by", `sort_kind` "Kind", `sort_type` "File
     type", `sort_size` "Size", `sort_width` "Width", `sort_height` "Height",
     `sort_duration` "Length", `sort_pages` "Pages", `sort_random` "Random",
     `sort_collection` "Collection order";
   - `direction_newest_first` "Newest first", `direction_oldest_first` "Oldest first",
     `direction_a_to_z` "A to Z", `direction_z_to_a` "Z to A",
     `direction_highest_first` "Highest first", `direction_lowest_first` "Lowest
     first", `direction_largest_first` "Largest first", `direction_smallest_first`
     "Smallest first", `direction_ascending` "Ascending", `direction_descending`
     "Descending";
   - `shuffle_again` "Shuffle again", `tile_size` "Tile size", `tile_size_small`
     "Small", `tile_size_medium` "Medium", `tile_size_large` "Large",
     `tile_size_extra_large` "Extra large".
   GNOME-only keys, each with `label = true`:
   - `view_options_sort` "Sort", the popover's heading;
   - `shortcut_larger_tiles` "Larger tiles" and `shortcut_smaller_tiles` "Smaller
     tiles", for Keyboard Shortcuts.
   After a merge with #210, the `GridState` literals in this crate's tests (`view.rs`,
   `model.rs`) need #210's new `refreshing` field.
10. **#139, `crates/hoard-gnome/src/settings.rs`**. `Settings` keeps the
    `glib::KeyFile` it loaded (a new one when the file is missing, too large or does not
    parse). Each setter sets its keys on that key file and writes it with
    `KeyFile::save_to_file`, which is `g_file_set_contents`: a temporary file, synced,
    renamed over the old one. The parent directory is made first, as now. `load` checks
    the file's length with `std::fs::metadata` before reading and takes a file over
    `MAX_FILE: u64 = 64 * 1024` as missing. `read_window` takes a width or height over
    `MAX_SIDE: i32 = 32768` as the default, as one under the minimum. The `read_*`
    functions read from the loaded key file instead of loading the file again. The
    tests are those of the #139 check.
11. **Tests to write**: the unit tests named in each check, in `order.rs`, `layout.rs` and
    `settings.rs`, and those of the #139 check. No test waits a fixed time (tooling.md, "Tests and time").
12. **Documents**: gnome-screens.md View options (anything found while building it;
    the decisions below are already written there). gnome.md Settings (the `view`
    group's row; the write of #139 is already written there) and Grid (a View options paragraph: `order.rs`, the actions, the size's
    restore of the top tile).
13. **The library for the observations** (written into State as run): `hoard-dev fill
    400`. A custom number field (`field-define mood Mood number`) with values on a few
    items (`item-fields`). A regular collection `Hands` with 30 items in a manual order
    (`collection-make`, `collection-items-change`), and a smart collection.

## Decisions made here

1. The sort list is the core's `sortable` as it is: the 17 built-in keys in the data
   model's order, Title first, then the custom fields, then Random; Collection Order
   first in a regular collection (owner, 2026-12-11, as on Android). gnome-screens.md,
   View options.
2. The direction for any kind other than a date, text, a number or a size reads
   "Descending" and "Ascending", a duration included; #221 stays open (owner,
   2026-12-11, as on Android). gnome-screens.md, View options.
3. A field chosen anew starts descending for a date, a number or a size, and ascending
   for the rest (orchestrator, 2026-12-11, as on Android). gnome-screens.md, View
   options.
4. At Tags, and before a grid has its order, the popover shows Tile Size alone (owner,
   2026-12-11). gnome-screens.md, View options.
5. The sort list scrolls inside the popover, at most 360 px high (owner for the
   scrolling; orchestrator for the height, 2026-12-11). gnome-screens.md, View options.
6. An order that cannot be set (it could not be kept) is logged to standard error, and
   the radio stays on the order in force; no toast (orchestrator, 2026-12-11).
   gnome-screens.md, View options.
7. The strings #210 adds for view options are added now under the same keys and with
   its texts, plus `label = true`, the GNOME notes and the GNOME-only keys; whichever
   track merges second resolves the catalog and regenerates (orchestrator, 2026-12-11).
   This file, plan step 9.
8. Issue #139 is taken (owner, 2026-12-11): the settings file is written through
   `KeyFile::save_to_file` with its data synced, bounded at 64 KiB and sides of 32768,
   and keeps keys it does not know (the bounds are the orchestrator's, 2026-12-11).
   gnome.md, Settings.

9. For text, the direction items list "A to Z" (ascending) first, as Android's
   `ViewOptions.kt` does; for the other kinds the descending item comes first
   (orchestrator, 2026-12-11, settling the plan's contradiction). gnome-screens.md, View
   options.

## State

Approved by the owner, 2026-12-11. Implemented: order.rs, TileSize helpers, settings.rs
(#139), view_options.rs, the actions in window.rs, strings, shortcuts, documents.
Observed under Weston (scratch in `~/.cache/hoard-gnome-view-options/`). Ready for the
orchestrator's check.

- Review (Opus, 2026-12-11) run once on `b5b721e^..2660be7`; its findings are below.
  Their fixes will not be reviewed again ("Not verified"). The toggle group calling
  `Content::set_tile_size` directly, not through `win.tile-size`, is accepted.

## Next step

Fix the review's findings, test-first where pure, in this slice's files:

1. **Choosing an order with the pill shown reloads twice** (`grid/view.rs` ~754-755):
   in `GridPage::set_order` call `changes.clicked()` before setting the scroll to 0, as
   the pill's own handler does. A unit test of `Changes` for the sequence if it can be
   made pure.
2. **`Content::set_order` works from a stale state** (`window.rs` ~428-431): read the
   order in force from `GridModel::state()` (through the page), not the last delivered
   state, so a sort then a direction at once, or two Shuffle Agains, act on what was just
   set.
3. **The settings file must be a regular file, read bounded** (`settings.rs` ~154):
   require `metadata().is_file()`, read at most `MAX_FILE + 1` bytes (`File::take`) and
   load with `load_from_data`; anything else gives the defaults. Unit tests: a FIFO or a
   symlink to `/dev/zero` gives the defaults without hanging (a test that a directory or
   a FIFO is refused is enough if `/dev/zero` is awkward in tests).
4. **The first write is not synced** (`g_file_set_contents` syncs only an existing file):
   say so in gnome.md's Settings ("its data synced, except the very first write, when no
   file existed").
5. **Tests**: a hand-written `# comment` survives `set_tile_size`; a failed write
   (an unwritable directory) keeps the value in memory and the next successful write
   carries it to disk.

Run `cargo test -p hoard-gnome`, `cargo clippy -p hoard-gnome --all-targets`, `cargo fmt
--check -p hoard-gnome`.
