# Slice: gnome-grid

- Track: gnome-library, milestone M2
- Design areas: [gnome-screens.md](../design/gnome-screens.md#a-grid) (A grid: tiles,
  pointer, keyboard, scrolling, states; Starting), [gnome.md](../design/gnome.md#grid)
  (Grid, Async), [interaction.md](../design/interaction.md#a-grid) (Grids, A library that
  changes, Waiting), [core.md](../design/core.md#what-lives-in-the-core) (`GridModel`,
  the shell's `last_shown`), [strings.md](../design/strings.md)
- Issues taken: #18
- Model: large. The hardest decision left to the implementer: the list model's weak
  item table and the thumbnail queue, which cross the core's threads and the GLib main
  loop and must drop stale answers across generations, unbinds and place changes
  without leaking tiles or textures.

## Goal

All and the Inbox are grids of real tiles over the core's `GridModel`, with thumbnails
loaded on-screen first, badges, the keyboard, reloading, every state of the two places,
and the place and position last shown restored; and the real grid is measured under the
owner's input for issue #18.

## Acceptance checks

- [ ] Choosing All or the Inbox in the sidebar shows that place as a `GtkGridView` of
  square tiles over a `gtk::NoSelection`, made from `HoardCore::grid(place, ..)`; Tags
  and a collection still show the empty content (theirs is `gnome-places`). Seen in a
  headless-Weston screenshot of a library holding pictures, a video and a sound.
- [ ] Columns follow `⌈(W + 12) / (S + 12)⌉` with `max-columns` set to it, recomputed on
  resize: a unit test gives the four sizes' columns of gnome-screens.md's table for the
  360, 620 and 1200 sp rows (grid width after the sidebar and the margins of 12 or 18).
  The grid starts at medium (192); choosing a size is `gnome-view-options`.
- [ ] A tile is the thumbnail whole in a faint well with 9 sp corners, 12 sp gaps; the
  256 px thumbnail while the tile is at most 256 device pixels, the 512 px one above
  (unit test of the choice over size and scale); the kind's icon in the well when there
  is no thumbnail (`image-x-generic`, `video-x-generic`, `audio-x-generic`,
  `image-missing` when its request failed); the badge at the bottom start: video and
  sound with their icon and length, several pages with the pages glyph and count, an
  animation with `media-playlist-repeat-symbolic` alone (unit test of the badge for each
  kind and of the length's format); a tooltip with the title.
- [ ] Thumbnails are fetched with the app's own HTTP client over the library's socket on
  a core runtime and decoded with `gdk::Texture::from_bytes` off the main thread: newest
  request first, mapped tiles before bound ones, a request whose tile was unbound by the
  time it runs is dropped, at most 6 in flight, decoded textures cached by bytes (bound
  stated in gnome.md). Unit tests of the queue's order and dropping and of the cache's
  eviction, with no GTK.
- [ ] The list model is a `gio::ListModel` whose size is the grid's tile count, making a
  small tile object per position on demand and keeping only weak references, pruned
  when the table has doubled since the last prune (unit test that pruning is amortised).
  The model calls `GridModel::show` for the shown positions as the view scrolls and
  reads `tiles` again when `tiles_version` rises.
- [ ] Keyboard: arrows, Home, End, Page Up and Page Down move focus with the focus ring;
  F5 and Ctrl+R reload (`win.reload`, in Keyboard Shortcuts under its own heading);
  focus is in the grid when the window opens; Space does nothing. Checked under
  Broadway or Weston by key presses, with a screenshot of the focus ring.
- [ ] A grid at its top whose `may_have_changed` is set reloads at once; one scrolled down
  does nothing yet (the New Items pill is `gnome-places`).
- [ ] Every state of All and the Inbox in gnome-screens.md's States table: the spinner
  when counting takes over a second, empty wells while loading, the empty library
  ("Add Your First Files" with its body and no button until `gnome-add`; "Nothing Here
  Yet" for a role that cannot add), the empty Inbox, "Couldn't Load This Place" with the
  reason in a sentence and Try Again when the failure may be retried. A unit test maps
  each `GridStatus` to its page. Screenshots of the empty library, the empty Inbox and
  could-not-load.
- [ ] The library stopping with a grid on screen keeps the grid under an `AdwBanner`,
  "The library stopped. Starting it again…" while it restarts, "The library stopped"
  with Start Again after the third failure; with no grid on screen the pages of Starting
  stay as they are. A unit test maps (library state, grid shown) to page and banner.
  Screenshot of the banner, by killing the bundled server.
- [ ] The place and the first shown position are kept through the shell's
  `keep_last_shown` when the window closes or the app quits, and restored when the core
  is made: the sidebar chooses the place (a collection by its id once the collections
  are read, Tags for the tags' top level, All for anything else) and an All or Inbox
  grid scrolls to the position once its count is known. A unit test of the mapping
  between the core's `Place` and the sidebar's. Observed by quitting scrolled down and
  starting again.
- [ ] `HOARD_FRAME_STATS=1` makes the app print, once a second while frames are drawn,
  the frame count, the main thread's frame cost at the median and p95, the frames over
  16.7 ms, the longest interval between frames and the number of tile widgets. Without
  it nothing is measured.
- [ ] `hoard-dev fill <n> [--socket <path>]` adds `n` generated pictures, each different
  (512 × 384, a bitmap written by hand, no new dependency), uploaded and committed one
  at a time as `add` does, printing its progress and stopping at the first failure. A
  test of the generated picture's header and that two are different.
- [ ] Issue #18: the owner runs the CI Flatpak with the frame meter over a library
  filled to about 1,000 items (owner, 2026-12-11; was 10,000), by wheel, scrollbar drag and keyboard, at each tile size
  the build offers. What was observed goes into gnome.md's "Grid: measured on the
  owner's desktop" with its date; what the desktop cannot show (a touchpad, a screen
  reader, a scale above 1 if it cannot be set) moves to a new parked issue, and #18
  closes.
- [ ] Every string the slice shows is in `strings/catalog.toml` with the generated files
  regenerated (`cargo xtask strings`); `image-symbolic` and the pages glyph are bundled
  from the Icon Development Kit at the pinned commit.
- [ ] gnome.md's Grid section describes the grid as built (model, tiles, thumbnail path
  and its measured decode, the cache bound, the frame meter); gnome-screens.md's "Left to
  the slices" loses what this slice found; core.md or tooling.md names `hoard-dev fill`.
- [ ] `cargo test -p hoard-gnome`, `cargo clippy -p hoard-gnome --all-targets`, `cargo
  test -p hoard-dev` and `cargo xtask strings` pass locally; the full check passes in CI
  on the track's pull request.

## Out of scope

- Opening an item: a click, Enter and Alt+Enter do nothing until `gnome-viewer`, which
  builds the viewer and the focus on return from it.
- The tile's menu, Copy and Shift+F10 (`gnome-item-actions`).
- Collections, tags, folder tiles, the path bar, back, forward and up, and the New Items
  pill (`gnome-places`). The tiles are one space with the children first, but no place
  this slice shows has children.
- Choosing the sort and the tile size, Ctrl+Plus and Ctrl+Minus (`gnome-view-options`).
- Typing in the grid and Ctrl+F (`gnome-search`).
- The empty library's Add Files button, drop and paste (`gnome-add`).
- The connection lost banner for a library reached over the network: M2's GNOME app
  shows only its bundled library, whose stopping is the banner above.
- Selection and rubber band (M3, decision 0015).
- #136 (the starting page blanks on a restart) and #140 (a second quit saves again):
  offered with this plan and left with `gnome-supervisor` (owner, 2026-12-10).

## Plan

Follow the app's existing patterns: pure logic in modules with unit tests and no GTK
(`supervisor.rs`, `sidebar.rs`'s `rows` and `keep`); the core's listeners sending over a
`futures_channel::mpsc::unbounded` channel to a future on the main loop
(`ShellStates` in `application.rs`); core futures never on the GLib context
(gnome.md, Async). Local runs only as named in the last acceptance check: no `cargo
xtask check` and no workspace-wide build, lint or test on this machine (decision 0054).

1. **Strings and icons.** Add to `strings/catalog.toml`, in sentence case with `label =
   true` where GNOME raises it (decision 0055): the empty library's two pages, the empty
   Inbox, "Couldn't load this place" with Try Again (exists), a reason for each
   `GridFailure` to the pattern of gnome-screens.md's Reasons in words ("The library did
   not answer", "This library does not let you see this place", "This device is no
   longer allowed in this library", "The library refused: {detail}"-style only if the
   detail is worded for people; otherwise one general sentence), the two banner texts,
   "Reload" and its Keyboard Shortcuts heading ("Grid" or the place's word the dialog
   uses). Run `cargo xtask strings`. Copy `image-symbolic` and a pages glyph from the Icon
   Development Kit at commit `ec29596…` into `resources/icons/scalable/actions/` and the
   GResource, as `gnome-window` did; record the glyph's kit name in the icons README and
   in this file's State.
2. **`grid/layout.rs`** (pure): `TileSize { Small, Medium, Large, ExtraLarge }` with
   `side()` 128/192/256/384 and `Default` Medium; `columns(grid_width: i32, size) -> u32`
   (at least 1); `margin(window_width_sp) -> i32` (12 under 500 sp, 18 otherwise);
   `thumbnail_for(tile_side_px, scale) -> ThumbnailSize` (Small while side × scale ≤ 256);
   `badge(item: &GridItem) -> Option<Badge>` and the length's format (`m:ss`, `h:mm:ss`).
   Unit tests for each against gnome-screens.md's numbers.
3. **`grid/thumbnails.rs`**: a `Thumbnails` loader owned by the window, holding an
   `Arc<ReqwestHttpClient>` bound to the library's socket (as `wait_and_make` makes one)
   and a `hoard_core::runtime::Core` of its own. A main-thread queue (pure, testable)
   of requests keyed by the request's URL with the asking tile's bind token: `want(key,
   token, mapped)`, `cancel(token)`, `next() -> Option<Request>` newest-first with mapped
   before unmapped, at most 6 in flight. A request runs on the runtime (`send`, body
   read whole), then `gdk::Texture::from_bytes` on a blocking thread; the texture crosses
   back over a channel and goes to the tile only if its token is still bound. A
   byte-bounded cache (start at 192 MiB of decoded pixels, width × height × 4, evicting
   the least recently used) answers before any fetch. A failed request is remembered
   for the generation so the tile shows `image-missing`.
4. **`grid/model.rs`**: `TileObject` (a `glib::Object` subclass holding its position
   and, once loaded, the core's `Tile`) and `GridListModel` implementing
   `gio::ListModel`: `n_items` the tile count (children plus items; 0 while unknown),
   `item(position)` from a weak table pruned when it has doubled since the last prune,
   `items-changed` when the count changes. It holds the `Arc<GridModel>`, a
   `GridListener` sending `GridState`s to the main loop, and on each state compares
   `tiles_version` and re-reads `tiles(first, count)` for the bound range only.
5. **`grid/tile.rs`**: the `SignalListItemFactory`. Setup builds the tile once (an
   overlay of a `GtkPicture` in a well with the `card`-like style the app's CSS gives it,
   the kind icon, the badge, a `GtkGestureClick` that does nothing yet); bind fills from
   the `TileObject` and asks the loader, with `mapped` from the widget and a `map`
   handler that raises it; unbind clears the texture and cancels. The app's CSS (a small
   `style.css` in the GResource, loaded at start) gives the well, its 9 sp corners, the
   badge and the focus ring.
6. **`grid/view.rs`**: `GridPage`, the widget for one place: a `GtkScrolledWindow` with
   the `GtkGridView` (`max-columns` from `layout::columns` on each width change, margins
   by width, `enable-rubberband` off, `single-click-activate` off), an `AdwBanner` above
   it, and a `GtkStack` of the grid, the counting spinner and the status pages. On the
   vertical adjustment's change it computes the shown range and calls `show`. `reload()`
   for `win.reload` (F5, Ctrl+R). Reloads at once on `may_have_changed` when at its top.
   `scroll_to(position)` for restoring, applied once the count is known. A pure
   `page_for(status, counting_for_over_a_second) -> Page` with unit tests.
7. **`window.rs` and `application.rs`**: the content stack gains the grid page. When
   the core is made, the window gets what it needs to make grids (the `HoardCore`, the
   socket path) and the sidebar's choice of All or the Inbox makes a new `GridPage` with
   `HoardCore::grid(place, utc_offset_minutes, TextUnits::Chars)`; any other place shows
   the empty content as now. `utc_offset_minutes` is `glib::DateTime::now_local()`'s
   offset. `draw(LibraryState)` with a grid shown keeps the grid and sets the banner (a
   pure `library_view(state, grid_shown) -> (Page, Option<Banner>)`, tested). The
   window's open focuses the grid.
8. **Last shown.** A pure mapping between `hoard_core::shell::Place` and the sidebar's
   `Place` (tested). On close and on quit, where the window's size is kept, call
   `shell.keep_last_shown(place, first_shown_position)` on the core's thread (as the
   other core calls are made: never awaited on the GLib context unless only waiting).
   When the core is made, read `shell.last_shown()` and choose its place; a collection
   waits for the collections to be read and falls back to All when gone.
9. **Frame meter** (`grid/frames.rs`): with `HOARD_FRAME_STATS` set, the window's
   `GdkFrameClock` `before-paint`/`after-paint` (or `update`/`after-paint`) times each
   frame on the main thread; once a second it prints the line of the acceptance check to
   standard error. The statistics are a pure, tested function over a second's samples.
10. **`hoard-dev fill`** (`crates/hoard-dev/src/main.rs`): `fill <n>` with the same
    connection options as `add`. Each picture is a 512 × 384 24-bit BMP written by hand
    whose colours and a drawn number come from its index, so every blob differs; each is
    uploaded with the `Uploader` and committed as `add` does, printing `i/n` every 100.
11. **Docs.** gnome.md, Grid: as built, the decode path (gdk-pixbuf 2.44 → glycin's
    heif loader in GNOME 51; 2.6 ms per 256 px AVIF after a 167 ms first, measured
    2026-12-10 in the installed Flatpak; it fails from the bare SDK without an app id),
    the cache bound, the frame meter. gnome-screens.md: the pages glyph under Icons, and
    "Left to the slices" items this slice settles. core.md: `hoard-dev fill` beside
    `add`. `docs/design/dependencies.md` changes only if a new crate is used (none is
    planned).
12. **Issue #18.** After the CI Flatpak of the slice's head is built, the orchestrator
    asks the owner to run it (`flatpak run --env=HOARD_FRAME_STATS=1 dev.beaw.Hoard`)
    over a library filled by `hoard-dev fill 1000 --socket
    ~/.var/app/dev.beaw.Hoard/data/hoard/library/server.sock`, and writes what the owner
    saw and what the meter printed into gnome.md.

## Decisions made here

- Thumbnails become textures through `gdk::Texture::from_bytes` (GNOME 51's gdk-pixbuf
  hands AVIF to glycin's sandboxed loader), not the glycin crate or an in-process dav1d
  (owner, 2026-12-10). Written into gnome.md, Grid.
- Issue #18 is taken as an opt-in frame meter and `hoard-dev fill`, run by the owner
  over about 10,000 items before the slice closes; what the desktop cannot show moves
  to a parked issue (owner, 2026-12-10). The library is filled to about 1,000 items, not
  10,000 (owner, 2026-12-11).
- The empty library's page has no Add Files button until `gnome-add` (owner,
  2026-12-10). Written into gnome-screens.md, States.
- #136 and #140 were offered and not taken; they stay with `gnome-supervisor`.

## State

Approved by the owner, 2026-12-10. Implementing.

- Steps 1 to 11 are written, with their unit tests passing and clippy clean
  (`crates/hoard-gnome/src/grid/`: `layout`, `thumbnails`, `model`, `tile`, `view`,
  `frames`; the window's content, banner, `win.reload` and last shown in `window.rs`,
  `sidebar.rs` and `application.rs`; `hoard-dev fill`; gnome.md, gnome-screens.md and
  core.md). The pages glyph is `pages-symbolic`, the kit's `icons/view-paged.svg`;
  `image-symbolic` is the kit's `icons/image.svg`.
- Run by the implementer under headless Weston (pixman renderer, `weston-screenshooter`)
  with `XDG_*_HOME` in a scratch directory, over a library of 150 `fill` pictures, a
  video and a sound: the grid, badges, kind icons, decoded thumbnails, the frame meter's
  lines, quitting through `app.quit` over D-Bus keeping `last_shown`, a restart
  scrolled to the kept position, the "The library stopped" banner with Start Again after
  four kills of the server, and the empty library's page were seen. Weston needs
  `--renderer=pixman --idle-time=0` for `weston-screenshooter` to answer.

- Orchestrator's check (2026-12-10): built at 1fb757f; `cargo test -p hoard-gnome` 110
  passed, `cargo test -p hoard-dev` 17 passed, clippy on both clean, `cargo fmt --check`
  clean, `cargo xtask strings` unchanged. Scope: every changed file is in the plan. Under
  headless Weston over 300 `fill` pictures, a WebM, an OGG and a GIF: the grid, the
  animation, sound (1:23) and video (1:05) badges, the kind icons. Screenshots of the
  rest, the key presses and #18 still to come.
- Review (Fable, 2026-12-10) run once. Its findings (Next step at f6c356d), all
  inside this slice's files, went back to the implementer. These fixes are not reviewed
  again: they go under "Not verified".
- Plan step 8 as built: `keep_last_shown` runs on the main thread, synchronously,
  beside the settings file's write (a small file; a thread could be cut off by the
  quit). Accepted by the orchestrator.
- Choosing the sidebar's row already chosen rebuilds its grid (scroll and tiles lost).
  The design says it "goes to that place's top level"; settled in `gnome-places`, which
  builds the levels.

- Review findings fixed by the implementer (2026-12-10, a69b028), test-first where pure:
  the queue weighs the shown range (`Queue::show`), not mapping; failures last for a
  loader generation (`Failures`, `Held`, `needs_asking`) started by
  `GridPage::reload` and when the library is back (`window::came_back`); `set_tile`
  compares; a window built after the core gets `shell().state()`, and the empty
  library waits for the role (`can_add` is `Option<bool>`); `first_shown` gives the
  pending position and `view::restore` keeps it through a failure and drops it when the
  grid fits; `shown_range` is pure; a change of thumbnail size refills the bound tiles;
  `view::Changes` reloads once per backlog; focus after `draw`; `Meter::tick` on a GLib
  timeout; `Sidebar::restore` yields to a person's choice; no restart banner before
  the library was first Ready. `cargo test -p hoard-gnome` 125 passed, clippy clean.
  Seen under headless Weston: the restore to 130, F5, a quit before the first frame
  keeping 130, the frame meter's line after the last frame, and a `--background` start
  then an activation showing the Inbox's count and the restored position. Not seen: the
  on-screen order after a jump, a thumbnail's retry after the library's return, a size
  change across 256, the empty library's page waiting for the role.

- Orchestrator's check, continued (2026-12-11): `main` merged in (99917b4, decision 0056
  and the Flatpak volume). CI run 48701995634 on 1607593: every job passed. On a debug
  build under headless Weston (pixman), over 300 `fill` pictures, a GIF, a WebM and an
  OGG: thumbnails decoded and drawn whole in their wells, the three badges; the empty
  library ("Add Your First Files", no button); the empty Inbox; could-not-load ("The
  library did not answer", Try Again) with the server stopped by SIGSTOP and F5 past the
  30 s limit; "The library stopped" with Start Again over the grid after four kills.
  Under Broadway: focus in the grid at start, the ring, arrows, End, Home, Page Down by a
  screen, Space nothing; Keyboard Shortcuts lists Reload (F5 / Ctrl+R) under Library;
  quitting at the end kept (All, 288) and a restart opened there. Screenshots are kept
  outside the repository, in the track's notes folder (`gnome-library-shots/`).
- Not seen: the "Starting it again…" banner (a debug server restarts faster than a
  screenshot; covered by a unit test), F5 and Ctrl+R as keys (the browser takes them;
  `win.reload` over D-Bus and the accelerators in `application.rs` instead), the counting
  spinner, a resize across 256 device pixels, HiDPI, glycin in the Flatpak.
- The scratch library's server logged SQLite "disk I/O error" when the user's `/tmp`
  quota filled (other sessions' scratch folders, about 13 GB); the scratch work moved to
  `~/.cache/hoard-gnome-library-wl`. Not the slice's code.

- Parked 2026-12-11 for a pivot. In the owner's #18 run (1,000 `fill` pictures into the
  bundled library of the CI Flatpak) most tiles stayed blank until a restart: the
  thumbnails job announces the item, the grid re-reads it, but the grid item is the same
  before and after its thumbnail exists, and the app keeps its 404. The owner decided
  (decision 0057, branch `pivot/inline-thumbnails`): an item appears in no grid, search
  or count until its thumbnails are made or cannot be, shown in the upload progress; the
  grid knows nothing of thumbnail generation. The realtime audit that came with it is
  in the track's notes folder (`realtime-audit-2026-12-11.md`).
- The owner's library under `~/.var/app/dev.beaw.Hoard/data/hoard/library` holds the
  1,000 test pictures; the owner agreed to wipe it after the run.

- Resumed 2026-12-11 after `items-ready` (#196) merged: `main` taken in (`dc8b4f8`).
  Re-validated against decision 0057: one change, approved by the owner the same day
  (step 13 below).

## Next step

**Step 13 (replan, 2026-12-11): a 404 is final.** Under decision 0057 every item a grid
shows has its thumbnail made or has none, so `docs/design/gnome.md` (Thumbnails, Tiles)
now says a 404 shows the kind's icon and is never asked for again, not even at a reload
or a new generation; only another failure (`Missing::Failed`) is remembered per
generation and asked for again. In `crates/hoard-gnome/src/grid/thumbnails.rs`:
`Failures` keeps 404s (`Missing::None`) across `new_generation` and clears only
`Failed`; `needs_asking` never asks again for a URL held as missing with
`Missing::None`, whatever its generation (give `Held::Missing` the `Missing` kind, or
an equivalent); `retry_thumbnails` / the reload path in `grid/view.rs` refills tiles but
does not re-ask a 404. Update the module and item doc comments that say "none, or not
yet (a 404)" or that a reload picks up a thumbnail made after a 404. Tests: extend
`failures_are_kept_until_a_new_generation` and
`a_tile_asks_again_only_for_another_url_or_a_failure_of_an_earlier_generation` so a 404
survives a new generation and is not asked again, while `Failed` is. Run only
`cargo test -p hoard-gnome --lib grid` and `cargo clippy -p hoard-gnome`; no
workspace-wide build (decision 0054), no fixed waits (decision 0056).

Then: push; the CI Flatpak of that head is the build for the owner's #18 run over the
1,000 items already in the owner's library; then `finish-slice` step 4 and the close-out.
