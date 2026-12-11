# Slice: gnome-places

- Track: gnome-library, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md#a-grid) (The sidebar; A
  grid: Tiles, The row above the grid, Pointer, Keyboard, New items, States; Keyboard
  Shortcuts; Left to the slices that build it), [gnome.md](../design/gnome.md#grid)
  (Grid, Async), [interaction.md](../design/interaction.md#places) (Places, Grids, A
  library that changes, Browsing a grid, What each screen needs from the core),
  [core.md](../design/core.md#what-lives-in-the-core) (`GridModel`, its tiles and
  children, the shell's `Place` and `last_shown`), [strings.md](../design/strings.md)
- Issues taken: #205
- Model: medium. The hardest decision left to the implementer: the list model's filler
  tiles that start the items on a new row, whose positions shift with the columns and
  must be mapped both ways between the list and the core's one space (the weak table's
  keys, `show`, the thumbnails' range, the kept position). It is pure, testable
  arithmetic over the patterns `gnome-grid` set, not concurrency or protocol state.

## Goal

Collections, tags and the Tags top level are places in the GNOME app: folder tiles before
the items, the path bar and the count above the grid, back, forward and up, the sidebar's
row following the place shown, and the New Items pill over a grid scrolled down.

## Acceptance checks

Pure logic is tested with no GTK in `cargo test -p hoard-gnome`. Observations are made
under headless Weston (`--renderer=pixman --idle-time=0`, `weston-screenshooter`, as
`gnome-grid` did) or Broadway, with `XDG_*_HOME` in a scratch directory, over a library
made with `hoard-dev` (plan step 13), and a screenshot of each one named "screenshot".

**Places and folder tiles**

- [ ] Choosing Tags, a collection in the sidebar, or a folder tile shows that place as a
  grid over `HoardCore::grid(place, ..)`: Tags is `Place::Tags`, a collection
  `Place::Collection { id }`, a tag `Place::Tag { id }`. Screenshot of a collection
  holding three child collections (one smart) and items, at 1200 × 760.
- [ ] A folder tile is the same square as an item's: in the well, the child's icon
  (`folder-symbolic` for a regular collection and for `ChildKind::Other`,
  `folder-loupe-symbolic` for a smart one, `tag-symbolic` for a tag), its name on
  one line cut with an ellipsis, and "86 items" beneath, dimmed; no count line when the
  child's `item_count` is `None`; the tooltip is the name. Unit tests of the icon per
  `ChildKind` and of the count line (`None`, 0, 1, many).
- [ ] The items begin on a new row after the folder tiles: the list model puts filler
  positions after the children up to the end of their row (`pad = (k − C mod k) mod k`
  for `C` children in `k` columns, 0 with no children). Unit tests of `Spaced`: the
  count, list position to core position (a tile or a filler) and back, a list range to
  the core's range, and the pad for each `C mod k`. Screenshot at two widths where the
  pad differs.
- [ ] A filler draws nothing, takes no pointer and is skipped by the keyboard: from the
  last folder tile, Right and Down reach an item, never empty space. Observed under
  Broadway by key presses with a screenshot of the focus ring on the item. If GTK 4.24
  puts focus on a non-focusable `GtkListItem`, the implementer stops and reports
  (Harder than sized for), with what was seen.
- [ ] Resizing the window across a change of columns keeps the items on a new row and the
  tile at the top of the view in view; the filler positions change by
  `items-changed(C, old_pad, new_pad)` alone, the weak table's keys past them shifting
  by the difference (unit test of the shift with no GTK).
- [ ] A click (on release, one press) or Enter on a folder tile opens that place; on an
  item tile both still do nothing (`gnome-viewer`). A double-click on a folder tile goes
  one level deeper, not two (plan step 7's guard; observed under Broadway).

**The row above the grid**

- [ ] In a collection, a tag and at the Tags top level a row 44 sp high sits between the
  header and the grid, holding the path bar at its start and the count at its end; All
  and the Inbox have none. The row stays above the place's status pages once the place
  is read (owner, 2026-12-11).
- [ ] The path bar holds one part per place from the top-level place to this one: for a
  collection, its ancestors from the top-level collection, then itself; for a tag,
  "Tags", its ancestors, then itself; at the Tags top level, "Tags" alone. Parts are flat
  buttons with `go-next-symbolic` between them; the last is the place shown, a bold label
  that does nothing. A click on a part goes to that place. Unit test of `path_parts` for
  each place.
- [ ] When the path is wider than its room, its first parts fold into a "…" menu button,
  tooltip "Parent Places", whose menu lists them in order with their icons and goes to
  the one chosen; the place shown and its parent always stay. Unit test of `fold` (how
  many leading parts fold, for widths that fit, need one fold, need all but two, and
  less room than the last two). Screenshot of a path four deep in a 360 px window with
  the menu open.
- [ ] The count reads "3 collections, 214 items" in a collection, "3 tags, 214 items" in
  a tag, "1240 tags" at the Tags top level (digits not grouped, owner, 2026-12-11); a part
  that is zero is left out; under 700 sp it gives the items alone (at the Tags top
  level, the tags). It is hidden when the path and it do not both fit. Unit tests of
  `count_text` and of `fits`. Screenshot of each of the three, and of the narrow form.

**Navigation**

- [ ] Back (Alt+Left, the mouse's back button) and forward (Alt+Right, the mouse's
  forward button) walk the places visited; each returns with its scroll position and,
  when the keyboard was in the grid, focus on the tile it was on. Going somewhere new
  clears forward. Unit tests of `History` (visit, back, forward, forward cleared, the
  limit drops the oldest). Observed under Broadway: three levels down, scrolled in the
  middle one, Alt+Left twice and Alt+Right once, screenshots of each.
- [ ] Up (Alt+Up) goes to the parent place: a nested collection's or tag's parent, a
  top-level tag's is Tags; a top-level collection, Tags, All and the Inbox have none and
  the action is unavailable. Up and the path bar are visits, as a folder tile is. Unit
  test of `parent`.
- [ ] `win.go-back`, `win.go-forward` and `win.go-up` are enabled only when they can act.
- [ ] Keyboard Shortcuts lists, under Library, Open (Enter), Back (Alt+Left), Forward
  (Alt+Right) and Up to the Parent Place (Alt+Up), beside Reload.

**The sidebar's row**

- [ ] The row of the top-level place stays selected while the content goes deeper, and
  follows back and forward to the row of the place returned to, without telling the
  content (no grid is rebuilt). The top is All, the Inbox, Tags for any tag, or the
  top-level collection (`path[0]`, or the collection itself when its path is empty once
  read). Unit test of `top_of`.
- [ ] Choosing the row already selected goes to that place's top level, as a visit, when
  the content is deeper; at its top level it does nothing: the grid, its scroll and its
  tiles stay (owner, 2026-12-11). Observed under Broadway.
- [ ] A collection renamed by the shell's update keeps the content where it is; a
  top-level collection that is gone moves the content to All, as now. Unit test of the
  content's rule for an unprompted change (`follows_unprompted`).

**Last shown**

- [ ] Quitting inside a nested collection or a tag, scrolled down, and starting again
  opens that place at that position, with the sidebar's row following once the path is
  read. The position kept and restored is the core's (children and items), not the
  list's with fillers. Unit test of the restore mapping through `Spaced`. Observed under
  Weston by quitting through `app.quit` over D-Bus and starting again.
- [ ] A kept place that answers `Gone` or `NotAllowed` at start is replaced by All
  (owner, 2026-12-11).

**New Items**

- [ ] A grid scrolled down whose state says `may_have_changed` shows a suggested pill
  button "New Items" over the top of the grid, centred; a click reloads the place,
  scrolls to its top and hides the pill. It leaves when a state without the flag comes
  (the grid was reloaded) or the place is left. At its top the grid reloads quietly, as
  now; a grid whose kept position is still to be restored counts as scrolled down. Unit
  tests of `Changes` returning `Reload`, `Pill` or `Clear`, and of the scroll to the top
  with the pill shown (it reloads quietly, owner, 2026-12-11). Screenshot, the change made by another device
  (plan step 13).

**States**

- [ ] The pages of gnome-screens.md's States for these places: an empty regular
  collection ("Empty Collection", `folder-symbolic`, "Drop files here, or add them, to
  put them in Hands" with its name; for a role that cannot add, the same title with
  no body), an empty smart
  collection ("Empty Collection", `folder-loupe-symbolic`, "Nothing matches this
  collection's search"), a tag nothing carries ("No Items", `tag-symbolic`, "Nothing is
  tagged sketch yet"), no tags at all ("No Tags", `tag-symbolic`, "Tags appear here once
  items have them"). Unit test of `page_for` for each `(status, PageKind)`. Screenshots
  of the four.

**Issue #205**

- [ ] The grid's 500 sp margin breakpoint scales with the text scale factor: `margin`
  takes the width and the scale (`gtk-xft-dpi` / 98304, as libadwaita reads it) and
  switches at 500 × scale px. Unit test of `margin` at scales 1 and 1.5 on either side
  of the breakpoint.

**Strings, docs, checks**

- [ ] Every string the slice shows is in `strings/catalog.toml` with the generated files
  regenerated (`cargo xtask strings`).
- [ ] gnome.md's Grid says how places, folder tiles and fillers are built, and a new
  "Navigation" section says how history, up and the sidebar's following are built;
  gnome-screens.md's "Left to the slices" loses the fillers' focus line, its finding
  written where it belongs; core.md changes only if a core API changed (none planned).
- [ ] `cargo test -p hoard-gnome`, `cargo clippy -p hoard-gnome --all-targets`, `cargo fmt
  --check -p hoard-gnome` and `cargo xtask strings` pass locally; the full check passes in
  CI on the track's pull request.

## Out of scope

- Opening an item, the viewer and focus on return from it (`gnome-viewer`); Alt+Enter
  and the tile's menu (`gnome-details`, `gnome-item-actions`).
- The sort and the tile size, and choosing an order (`gnome-view-options`).
- Search, its result line in the row above the grid, and searches in the history
  (`gnome-search`, which adds a search entry to `History`).
- Making a collection, the sidebar's plus, issue #142 (`gnome-new-collection`, which will
  call `Window::go_to`).
- Add Files on an empty collection, drop and paste (`gnome-add`).
- The Trash and the collections' top level as places shown (M3; `Place::Collections` is
  never shown by GNOME and restores as All).
- Collections' and the tag tree's changes by another device, which the core does not
  announce (issues #75, #68): folder tiles change at the next reload.
- Digits grouped in counts ("1,240"): issue #208, for the strings
  generator, both platforms (owner, 2026-12-11).
- #206 (Other's icon) is `gnome-grid`'s follow-up, not this slice's.

## Plan

Follow `gnome-grid`'s patterns: pure logic in modules with unit tests and no GTK
(`grid/layout.rs`, `view::page_for`, `view::restore`, `sidebar::keep`); GObject
subclasses only where GTK needs one (`TileWidget`); core listeners over an unbounded
channel to a future on the main loop (`grid/model.rs`'s `watch`); core futures never on
the GLib context (gnome.md, Async). Nothing in `hoard-core` changes: it already gives the
place's `name`, `path` (ancestors, nearest last), `collection_kind`, `children_count`,
`item_count`, `Tile::Child { GridChild { id, name, kind, item_count } }` by position,
`may_have_changed` and `reload`; history is the app's (interaction.md, What each screen
needs from the core). Local runs only as the last acceptance check names (decision 0054).

1. **Strings** (`strings/catalog.toml`, a new block after the grid's, sentence case,
   `label = true` where GNOME raises it). Plurals with `count = "number"`:
   `count_collections` ("1 collection" / "{count} collections"), `count_tags`,
   `count_items` (also the folder tile's line). `count_both` with `args = { children =
   "text", items = "text" }`, text "{children}, {items}". `path_parent_places` "Parent
   places" (label, tooltip). `new_items` "New items" (label; Android's pill uses the same
   key). `grid_empty_collection` "Empty collection" (label);
   `grid_empty_collection_body` with `args = { collection = "text" }`, "Drop files here,
   or add them, to put them in {collection}"; `grid_empty_smart_collection_body`
   "Nothing matches this collection's search"; `grid_no_items` "No items" (label);
   `grid_no_items_body` with `{tag}`, "Nothing is tagged {tag} yet"; `grid_no_tags` "No
   tags" (label); `grid_no_tags_body` "Tags appear here once items have them".
   Shortcuts (label): `shortcut_open` "Open", `shortcut_back` "Back", `shortcut_forward`
   "Forward", `shortcut_up` "Up to the parent place". Run `cargo xtask strings`.
2. **`src/navigation.rs`** (new, pure, no GTK):
   - `pub enum Top { All, Inbox, Tags, Collection(i64) }`: the sidebar's row.
   - `pub struct Location { pub place: shell::Place, pub name: Option<String>, pub path:
     Vec<PathStep>, pub top: Option<Top> }`: `name` and `path` are provisional until the
     grid's state gives them (a folder tile gives the child's name and the current
     path with the current place appended; the sidebar gives the row's name and an empty
     path); `top` is `None` only for a collection restored at start whose path is unread.
   - `pub fn top_of(place: shell::Place, read: bool, path: &[PathStep]) -> Option<Top>`:
     `read` is whether the place's info is read (`GridState::name.is_some()` for a
     collection or tag).
   - `pub fn parent(place: shell::Place, read: bool, path: &[PathStep]) ->
     Option<shell::Place>`: a tag's or collection's nearest ancestor; a top-level tag's
     is `Tags`; otherwise `None` (and `None` while unread).
   - `pub fn child_place(child: &GridChild) -> shell::Place` (`Tag` for
     `ChildKind::Tag`, `Collection` otherwise).
   - `pub struct PathPart { pub place: shell::Place, pub name: String, pub icon: &'static
     str }` and `pub fn path_parts(place: shell::Place, name: Option<&str>, path:
     &[PathStep]) -> Vec<PathPart>` (empty for All and the Inbox; "Tags" first for a tag
     and at the Tags top level; icons `folder-symbolic` or `tag-symbolic`, the current
     part as well).
   - `pub fn fold(widths: &[i32], ellipsis: i32, separator: i32, room: i32) -> usize`:
     how many leading parts fold into "…", never the last two.
   - `pub fn fits(path: i32, count: i32, spacing: i32, room: i32) -> bool`.
   - `pub fn count_text(place: shell::Place, children: Option<u64>, items: Option<u64>,
     narrow: bool) -> Option<String>` over the strings of step 1.
   - `pub struct History<E> { back: Vec<E>, forward: Vec<E> }` with `pub const LIMIT:
     usize = 20` (owner, 2026-12-11): `visit(&mut self, leaving: E)` (pushes, clears forward,
     drops the oldest past the limit), `back(&mut self, current: E) -> Result<E, E>`,
     `forward(&mut self, current: E) -> Result<E, E>` (`Err(current)` when there is
     none), `can_back()`, `can_forward()`.
   - `pub fn follows_unprompted(location_top: Option<Top>, row: Top) -> bool`: an
     unprompted sidebar change moves the content only when the row is another top by id
     (a gone collection gives All); a rename does not.
   Unit tests for each.
3. **`grid/model.rs`: fillers.** A pure `pub struct Spaced { pub children: u32, pub pad:
   u32, pub items: u32 }` with `pub fn new(children: u32, items: u32, columns: u32) ->
   Spaced`, `n_items()`, `pub fn slot(&self, list: u32) -> Slot` (`pub enum Slot {
   Tile(u64), Filler }`), `pub fn to_list(&self, core: u64) -> u32`, `pub fn core_range(&
   self, first: u32, count: u32) -> Option<(u64, u64)>`. `GridListModel` keeps a
   `Spaced` instead of the bare count; `set_columns(columns: u32)` changes only the pad
   (`items-changed(children, old_pad, new_pad)`, the weak table's keys at or past
   `children + old_pad` moved by the difference: a `WeakTable::shift(from, by: i64)`,
   tested); a change of the children's count from a state is told as one
   `items-changed(0, old_n, new_n)` and the table cleared; a change of the items' count
   alone stays as now, at the end. `TileObject` keeps the core position (the loader and
   `tiles()` use it) and gains `filler: bool`. `show`, `refresh` and the loader's range
   take core positions through `core_range` and `slot`. `count()` becomes `n_items()`;
   add `spaced() -> Spaced` for the page.
4. **`grid/tile.rs`: folder tiles and fillers.** The tile gains, in the well, a vertical
   box (icon at 48 px, the name as a single-line label with the `heading` class
   ellipsized at the end, the count with `dim-label` and `caption`), shown for a
   `Tile::Child`, replacing today's bare `folder-symbolic`. Pure `pub fn
   folder_icon(kind: ChildKind) -> &'static str` and `pub fn folder_count(count:
   Option<u64>) -> Option<String>` in `grid/layout.rs`, tested. A filler hides the well
   (CSS class `hoard-tile-filler`, no background, `can-target` off); in the factory's bind
   the `GtkListItem` is set `focusable`, `activatable` and `selectable` false for a filler
   and true otherwise. The tile gets a `GtkGestureClick` (button 1, on `released` with
   `n_press == 1`) calling the factory's `open(position: u64)` callback with the core
   position; `factory` gains that parameter.
5. **`grid/place_row.rs`** (new): `PlaceRow`, a `gtk::Widget` subclass 44 px high with
   the path bar and the count label; `measure` and `size_allocate` place the path at
   `min(natural, width)` and show the count (`set_child_visible`) only when `fits`. The
   path bar is a `gtk::Widget` subclass holding a "…" `GtkMenuButton` (tooltip
   `path_parent_places`, a `gio::Menu` of the folded parts with their icons, each item
   `win.go-to-path` with the part's index as a `u32` target), a flat `GtkButton` per
   part, a `go-next-symbolic` image between parts, and the last part as a label with the
   `heading` class; its `size_allocate` uses `fold` over the parts' natural widths and
   shows or hides the children with `set_child_visible`; minimum width is "…", the parent
   and the current part. `set(parts: Vec<PathPart>, count: Option<String>)` rebuilds the
   parts only when they differ. Margins as the grid's (CSS in `resources/style.css`,
   `.hoard-place-row`).
6. **`grid/view.rs`.** `GridPage::new(grid: Arc<GridModel>, place: shell::Place, loader:
   Rc<Thumbnails>, can_add: Option<bool>, restore: Option<Kept>, events: PageEvents)`
   where `pub struct Kept { pub first_shown: u64, pub focused: Option<u64> }` (core
   positions) and `pub struct PageEvents { pub open_child: Box<dyn Fn(GridChild)>, pub
   go: Box<dyn Fn(shell::Place)>, pub state: Box<dyn Fn(&GridState)> }`; the window makes
   the `GridModel` (`core.grid(place, utc_offset_minutes(), TextUnits::Chars)`, the
   function made public). The page's widget becomes a vertical box: the `PlaceRow`
   (absent for All and the Inbox, shown once the place is read), then a `GtkOverlay` over
   the existing stack holding the pill (`GtkButton`, classes `pill` and
   `suggested-action`, `halign` centre, `valign` start, a top margin of 12). It calls
   `list.set_columns` from `lay_out`. The view's `activate` signal and the tile's click
   both go through `open(list_position)`: a child calls `open_child`; an item does
   nothing; both ignored for `gtk-double-click-time` after the page was made (owner, 2026-12-11).
   `page_for(status, kind: PageKind, can_add, counting_long)` with `pub enum PageKind {
   All, Inbox, Tags, Collection { smart: bool, name: String }, Tag { name: String } }`,
   and new `Page` variants `EmptyCollection { name }`, `EmptySmartCollection`, `NoItems {
   tag }`, `NoTags`, each a status page. `Changes::take(may_have_changed, at_top) ->
   Change` (`Reload`, `Pill`, `Clear`, `Nothing`) and `Changes::reached_top() -> bool`
   (reaching the top with the pill shown reloads); `at_top` is false while a kept position waits. `first_shown()` and
   `focused() -> Option<u64>` (the focus widget's `TileWidget` ancestor's object,
   through the root's focus) answer core positions; restoring scrolls with
   `view::restore` (positions mapped through `Spaced::to_list`), then in an idle
   `view.scroll_to(list, ListScrollFlags::FOCUS, None)` for the kept focus. `model() ->
   Arc<GridModel>`.
7. **`window.rs`: the content navigates.** `Content` holds `location: RefCell<Location>`
   and `history: RefCell<History<Visit>>` where `struct Visit { location: Location,
   grid: Arc<GridModel>, kept: Kept }`. One private `show(&self, location, grid:
   Arc<GridModel>, kept: Option<Kept>, focus: bool)` builds the `GridPage` for any place.
   `pub fn go_to(&self, place: shell::Place, name: Option<String>, path: Vec<PathStep>)`
   (the visit other slices call, through `Window::go_to`), `back()`, `forward()`, `up()`
   and `go_to_path(index)`; each visit records the page leaving as a `Visit` (its
   `Location` with the read name and path, its model, `first_shown` and `focused`). The
   page's `state` event replaces the location's name and path, sets the header's title
   (`AdwWindowTitle`) to the place's name, resolves `top` with `top_of` and has the
   sidebar follow it, and updates the actions' enabled state. Window actions
   `go-back`, `go-forward`, `go-up`, and `go-to-path` (parameter `u`), with accelerators
   in `application.rs` (`<Alt>Left`, `<Alt>Right`, `<Alt>Up`). A `GtkGestureClick` with
   button 0 in the capture phase on the library page's split view calls back for button 8
   and forward for button 9. Remove `grid_place` (every sidebar place now has a grid).
8. **`sidebar.rs`.** `Place` keeps its four rows; add `pub fn top(&self) -> Top`, and
   `Sidebar::follow(&self, top: Top)`: selects that row without telling, a collection
   waiting as `pending` until the collections are read, and changes `chosen`. The
   `chosen_changed(place, true)` of a row already selected still reaches the window,
   which goes to the row's top level as a visit when the location is deeper and does
   nothing at it. An unprompted change (`false`) moves the content only when
   `follows_unprompted` says so. `restore` changes: `Tag` restores the place itself
   with the Tags row; a `Collection` restores the place itself and leaves the row to
   `follow` once its path is read; `Trash` and `Collections` give All.
9. **Last shown** (`window.rs`, `application.rs`). `Window::last_shown` answers the
   location's place and the page's `first_shown()` (core). `set_core` opens the kept place
   at its position whatever it is; a restored page whose state fails `Gone` or
   `NotAllowed` before the person has moved is replaced by All, not as a visit.
10. **Keyboard Shortcuts** (`dialogs.rs`): under Library, Open (`Return`), Back
    (`<Alt>Left`), Forward (`<Alt>Right`), Up to the Parent Place (`<Alt>Up`), then Reload.
11. **Issue #205** (`grid/layout.rs`, `grid/view.rs`): `pub fn margin(width: i32,
    text_scale: f64) -> i32` compares `width` with `500.0 * text_scale`; `pub fn
    text_scale(settings: &gtk::Settings) -> f64` in `view.rs` is `gtk-xft-dpi / 98304`
    (1.0 when unset). `lay_out` passes it, and the page lays out again on
    `connect_gtk_xft_dpi_notify`. The count's narrow form comes from the window's 700 sp
    breakpoint (its `apply` and `unapply` set the page's `narrow`), which already scales.
    Unit tests at scales 1 and 1.5. gnome.md's Grid line on the margin says so.
12. **Docs.** gnome.md, Grid: places other than All and the Inbox, folder tiles, the
    fillers and the mapping, the pill; a new "Navigation" section after Grid: the
    history (its limit, a visit's model kept), up, the path bar's fold, the sidebar's
    following, the double-click guard, the restore of a deep place. gnome-screens.md:
    remove the line on whether the grid view skips the fillers from "Left to the slices",
    with the finding (fillers, and whether GTK skips a non-focusable item) written under
    Tiles; anything the owner settles below goes into its section.
13. **The library for the observations** (written into this file's State as run):
    `hoard-dev fill 40`; collections `Reference` › `Anatomy` › `Hands` › `Gesture
    Studies` (`collection-make --parent`), a smart child `Unrated` (`--query`), an empty
    regular and an empty smart collection; tags `sketch` (with no items), `figure` ›
    `pose`; items put in with `collection-items-change` and `item-tags`. For the pill, a
    change by another device: `hoard-dev` paired through Share With Other Devices with a
    store of its own, adding a file to the place shown.

## Decisions made here

1. An empty collection for a role that cannot add shows "Empty Collection" with no body
   (owner, 2026-12-11). gnome-screens.md, States.
2. Choosing the sidebar's row already selected at that place's top level does nothing:
   the grid, its scroll and its tiles stay (owner, 2026-12-11). gnome-screens.md, The
   sidebar.
3. Scrolling back to the top while the New Items pill shows reloads quietly and the pill
   goes (owner, 2026-12-11). gnome-screens.md, New items.
4. A place kept from the last run that is gone or not allowed at start opens All
   (owner, 2026-12-11). gnome.md, Navigation.
5. The row above the grid stays over the place's status pages once the place is read
   (owner, 2026-12-11). gnome-screens.md, The row above the grid.
6. Counts are written with digits ungrouped for now ("1240 tags"); the orchestrator
   files an issue for grouping in the strings generator (owner, 2026-12-11).
   gnome-screens.md, The row above the grid.
7. History keeps up to 20 places, each with its live `GridModel`, so that a return is
   immediate at its scroll position (owner, 2026-12-11). gnome.md, Navigation.
8. A page opened from a folder tile ignores presses for the desktop's double-click time
   (owner, 2026-12-11). gnome-screens.md, Pointer.
9. Up is unavailable at a top-level collection, as at All, the Inbox and Tags (owner,
   2026-12-11). gnome-screens.md, Keyboard; gnome.md, Navigation.
10. The items begin on a new row through filler positions after the folder tiles; if
    GTK puts keyboard focus on a filler, the implementer stops and reports (owner,
    2026-12-11). gnome-screens.md, Tiles and Left to the slices that build it.
11. Issue #205 is taken: the 500 sp margin breakpoint scales with the text scale
    (owner, 2026-12-11). gnome-screens.md, What changes with width.

## State

Approved by the owner, 2026-12-11. Implemented and observed under headless Weston
(screenshots in `~/.cache/hoard-gnome-places/shots/`); with the orchestrator for review.
Departures: `PageEvents` has no `go` (the path bar's buttons and menu use `win.go-to-path`);
`PathPart` carries its `path`; no `Window::go_to` wrapper (no caller yet); the view's key
controller takes Right and Left over the fillers (GTK stays put there). Not observed:
clicks, Enter, double-click, mouse back and forward, the "…" menu open, the "No Tags" page.

- Review (Opus, 2026-12-11) run once on `3d78a3d^..2e9f4fd`. Its findings are below
  under Next step; their fixes will not be reviewed again ("Not verified").
- Review fixes: `Spaced::across_filler(from, step, columns)` for every arrow and page;
  no pad without items; `model::Positions` holds the list's positions with the weak table
  and tells each `items-changed` (tested as a sequence); a restore ending at the top
  reloads a pill put up meanwhile; `navigation::restored_by` keeps a restored place
  waiting through `NoAnswer`; `child_location`, `up_location` and `Location::new` are
  pure (a child of an unread place has no top); `sidebar::follow_row` drops the wait
  once the collections are read; the "…" has a label child, its menu is made by the
  create-popup function, and the row is laid out by text direction (`start_at`); a middle
  click opens a folder tile; gnome-screens.md and gnome.md corrected (owner's decisions
  of 2026-12-11: middle click opens; the double-click guard is for every new page).
- `main` merged in (`efecad6`): the catalog's `try_again` note joined from both sides,
  the generated files regenerated, `cargo test -p hoard-gnome` 151 passed.

- The owner's run of the CI Flatpak of `54a5da8` (2026-12-11): a flash on every new grid,
  the first tile filling the whole view before the columns are set. Cause: the view is
  built with `max_columns(1)` and `lay_out` runs on an idle after the width is known, so a
  frame can be drawn with one column. The sidebar not showing collections made meanwhile
  is issue #75 (no change notices for collections); the owner keeps it in the backlog.

- The smart collection's icon is the Icon Development Kit's `icons/folder-loupe.svg`,
  bundled as `folder-loupe-symbolic` in place of `folder-loupe-symbolic` (owner,
  2026-12-11, chosen from the kit's folder-loupe, filter and magic-wand and the current one).

- The owner's run of `627f148` (2026-12-11): the one-column flash is gone; a brief blank
  frame remains when a new grid replaces another. The owner chose (2026-12-11) to lay the
  new grid out from the width of the one it replaces, with no transition (Files swaps a
  folder's content the same way), over a crossfade or `AdwNavigationView`'s slide.

- The owner's run of `18f3da1` (2026-12-11): everything on the checklist as expected
  (folder tiles by click, middle click, double-click and Enter; keys over the fillers;
  back, forward and up by keys and mouse buttons; the path bar and its menu; the sidebar's
  row; tags; reopening where it quit). Choosing a collection's row always goes to its
  top level, as designed. The kit's loupe icon is drawn with thinner strokes than the
  theme's `folder-symbolic`: the owner chose (2026-12-11) the kit's `icons/folder.svg` for
  regular collections so the two match (a funnel like Android's is not in the kit).

## Next step

**The regular collection's icon from the kit.** The kit's `icons/folder.svg` at the pinned
commit `ec29596a6ed363cbad1f6b36ac64f76f30d41ea0` is already fetched, unchanged, at
`/tmp/claude-1000/s/669776790757/scratchpad/icons/folder.svg` (copy it; check it with
`cmp` against nothing else). Bundle it as
`crates/hoard-gnome/resources/icons/scalable/actions/collection-symbolic.svg` (a name of
its own, because the theme's `folder-symbolic` would win a lookup by the same name), add it
to the GResource XML and the folder's README, and use `collection-symbolic` wherever
`folder-symbolic` stands for a regular collection or `ChildKind::Other` (sidebar rows,
folder tiles, the path bar's menu, the empty collection's page, `navigation.rs`'s
`FOLDER`), updating the tests that name it and gnome-screens.md's icons. Check it draws
beside the loupe in a Weston screenshot of the sidebar and Hands' folder tiles.
