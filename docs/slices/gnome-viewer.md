# Slice: gnome-viewer

- Track: gnome-viewer, milestone M2
- Design areas: [gnome-screens.md, The viewer](../design/gnome-screens.md#the-viewer),
  [interaction.md, Viewing](../design/interaction.md#viewing) and
  [Viewer and details](../design/interaction.md#viewer-and-details),
  [gnome.md, Images](../design/gnome.md#images), [strings.md](../design/strings.md)
- Issues taken: none (#204, #222 and #226 are the grid's and search's, not the viewer's)
- Model: medium (Sonnet). The hardest decision left to the implementer is the zoom
  and pan arithmetic (zoom at the pointer, clamped between fit and 2,000 %), which
  has a pure, tested core; the core's `ItemViewer` already does the state, so no
  concurrency or protocol state is decided here.

## Goal

Opening an item tile in the GNOME app pushes the viewer over the library: always dark,
the grid's thumbnail enlarged at once and the picture replacing it, zoom and pan,
previous and next, a header and controls that hide, fullscreen, and its states.

## Acceptance checks

- [ ] A click, a tap or Enter on an item tile pushes a viewer page, tag `viewer`, over
      the library page of the window's `AdwNavigationView`; it covers the sidebar too.
      Back (the header's button, Escape, Alt+Left, the mouse's back button, the
      navigation view's swipe) pops it and the library is as it was, with the focus on
      the tile of the item last shown, scrolled into view (`ViewerState::tile`).
      Observed under headless Weston, with a screenshot of the viewer.
- [ ] The viewer is dark on a light desktop: the page carries the app's own dark
      colours in CSS and the controls over the media use `osd`. What could and could
      not be made dark (popovers, tooltips) is written into gnome-screens.md's "Left to
      the slices that build it" as found. Screenshot with the desktop's style light.
- [ ] The grid's thumbnail is shown at once, scaled to fit, and the file replaces it
      once fetched and decoded; a wait of more than a second shows an `AdwSpinner` over
      the media. The file is fetched with the app's HTTP client over the library's
      socket from `ViewerFile::request` and decoded off the main thread.
- [ ] Header: back, an `AdwWindowTitle` with the title (or the file name, then the
      kind's word when neither is known) and "12 of 1204" under it (digits ungrouped,
      as the grid's count is); no second line for a viewer of one item.
- [ ] Previous and next: round `osd` buttons at the middle of the start and end edges,
      absent when there is nowhere to go; Page Up, Page Down, Left, Right, Home and End
      step through the grid's items by position across kinds (`ItemViewer::previous`,
      `next`, `go`).
- [ ] Zoom: the `osd` box at the bottom end with Zoom Out, the level as a "Best Fit"
      button, Zoom In and Fullscreen; Ctrl+wheel and a pinch zoom at the pointer;
      Ctrl+Plus, Ctrl+Minus, Ctrl+0; a double-click switches between fit and 100 %.
      Never below fit, never above 2,000 %; moving to another item starts it fitted.
      Zoomed in, a drag, a touch drag or a two-finger scroll pans, kept inside the
      picture's edges, and the page's `can-pop` is off so the back swipe is withheld
      until the picture fits again. The arithmetic is a pure module with unit tests:
      fit scale, zoom about a point, clamping of the level and of the pan, the steps of
      Zoom In and Zoom Out, and the label's percentage.
- [ ] Hiding: the header and the controls fade out after three seconds without the
      pointer moving and come back on any pointer movement or key; they stay while the
      pointer is over one of them and while keyboard focus is on one of them. The
      rule (shown or hidden from the last movement, hover and focus) is a pure function
      with unit tests; its timer is a GLib timeout, not a test wait.
- [ ] Fullscreen: F11, the box's button, and a second press or Escape leave it; the
      icon and tooltip switch to `view-restore-symbolic` "Leave Fullscreen"; the header's
      window controls are hidden while fullscreen. Not remembered.
- [ ] Escape, in order: leaves fullscreen; otherwise goes back to the grid (the
      details sheet and menus arrive in later slices). The viewer handles Escape
      itself; whether that works with `pop-on-escape` left on is written into
      gnome-screens.md as found.
- [ ] When the viewer opens, keyboard focus is on the media, so every key works at
      once; Tab reaches the header and the controls.
- [ ] States, each an `AdwStatusPage` where the media would be, the header and
      previous and next staying: Can't Show This Image (the picture's bytes would not
      decode; `image-x-generic-symbolic`); a file of no first-class kind (the system's
      symbolic icon for its media type, the file name, its type name and size);
      Couldn't Load This Item with the reason and Try Again (the core's `Failed`, and a
      failed fetch of the file, which Try Again fetches again); This Item Is Gone with
      Next Item, or Back to the Grid when there is none. Each seen under Weston (a
      gone item by deleting it with `hoard-dev` while it is open).
- [ ] A video or a sound shows its thumbnail fitted, or its kind's icon, with
      previous and next and no playback controls, until `gnome-playback`.
- [ ] Every new string is in `strings/catalog.toml`, reusing a key that already exists
      for the same words; `cargo xtask strings` regenerated; the design file's copy
      matches.
- [ ] gnome-screens.md and gnome.md describe what was built; the four "Left to the
      slices" points this slice answers (a page pushed over a split view; Escape with
      `pop-on-escape`; the dark page; the back gesture withheld) are moved from that
      list into the text as found.
- [ ] `cargo test -p hoard-gnome` and `cargo clippy -p hoard-gnome --all-targets` pass
      locally; CI passes on the slice's last code commit.

## Out of scope

- The details pane and sheet, the header's Details button, F9 and Alt+Enter:
  `gnome-details`.
- The item menu button, Copy (Ctrl+C), Open in Another App… (also the button on the
  Can't Show and no-first-class-kind pages): `gnome-item-actions`.
- Video and sound playback, the control bar, the playback menu, hiding the pointer:
  `gnome-playback`.
- Animated images play only their first frame: issue #227 (glycin).
- An item of several pages shows its first page; the paged viewer is M3's.
- A viewer of one item opened by id (Show on an upload): built by the core, opened by
  `gnome-add-progress`.
- Stepping through items by swiping: not in M2 (the swipe is Back).

## Plan

New module `crates/hoard-gnome/src/viewer/`, beside `grid/`, following its split
between pure, unit-tested files with no GTK and the widget code that uses them.
Read first: the mockups `viewer-image`, `viewer-states` and `viewer-more` in
`docs/design/mockups/gnome/`; `grid/view.rs` and `window.rs` (`Content`) for how a
page takes a core listener's states over an unbounded channel to the main loop
(gnome.md, Async); `grid/thumbnails.rs` for fetching with the app's HTTP client on
its own core runtime and decoding with `gio::spawn_blocking`.

1. **Pure parts, test-first.**
   - `viewer/zoom.rs`: `Zoom` holding the picture's size, the room's size, the
     level (`None` meaning fitted) and the pan; `fit_scale`, `zoom_by(factor,
     about: (f64, f64))`, `zoom_in`, `zoom_out` (steps of × 1.25 / ÷ 1.25, the
     step that would pass fit stopping at fit), `set_full_size`, `toggle_fit_full`,
     `pan_by(dx, dy)` clamped so the picture never leaves an edge it covers and
     stays centred on an axis it does not fill, `resize(room)` keeping the point at
     the room's centre, `percent()` for the label (rounded, of the picture's own
     pixels at the device scale), `fits()` for `can-pop`. Limits: fit ≤ level ≤
     20.0.
   - `viewer/chrome.rs`: whether the header and controls are shown, from the time
     of the last movement or key, whether the pointer is over a control, whether
     focus is in one, with `HIDE_AFTER = 3 s`; and when the next check is due.
   - `viewer/title.rs` (or inside `mod.rs`): the title text (title, file name, or
     the kind's word) and the position line ("12 of 1204", none without a
     position); which `ViewerStatus` and fetch result gives which state page.
2. **The file.** `viewer/file.rs`: fetches `ViewerFile::request` with the same
   `ReqwestHttpClient` over the library's socket the thumbnails use (share their
   runtime or make one the same way), no size limit beyond the core's timeouts,
   decodes on a blocking thread to a `gdk::Texture`, and answers `Decoded(texture)`,
   `CouldNotDecode` or `CouldNotFetch(reason)`. An answer for an item no longer
   shown is dropped (a counter, as the core's viewer does). The decoder is
   `gdk::Texture::from_bytes` on a `gio::spawn_blocking` thread, as the thumbnails
   decode (owner's choice below).
3. **The picture widget.** `viewer/picture.rs`: a custom `gtk::Widget` subclass
   that snapshots the texture at `Zoom`'s scale and offset (linear filtering
   zoomed out, nearest above 100 % is not required), with
   `GtkEventControllerScroll` (Ctrl+wheel zooms at the pointer; without Ctrl a
   two-finger scroll pans when zoomed), `GtkGestureZoom` (pinch at its centre),
   `GtkGestureDrag` (pan) and `GtkGestureClick` with two presses (fit ↔ 100 %).
   It is focusable, and is where focus goes when the viewer opens. It also shows
   the enlarged thumbnail before the file arrives (fitted, not zoomable).
4. **The page.** `viewer/mod.rs`: `ViewerPage` builds the tree gnome-screens.md
   names for a wide window, without the details split (that is `gnome-details`):
   `adw::NavigationPage` (tag `viewer`) → `AdwToolbarView` with
   `extend-content-to-top-edge` and the header as its top bar → `GtkOverlay` of a
   `GtkStack` (picture, spinner, state page) with the previous and next buttons
   and the zoom box over it. It holds the `Arc<ItemViewer>`, watches it with a
   `ViewerListener` that sends each `ViewerState` over an unbounded channel to a
   loop on the main loop, and drops the viewer (unwatching) when the page is
   popped. The page's CSS class `hoard-viewer` carries the dark colours from a
   stylesheet added to the app's GResource (`resources/style.css`, loaded with a
   `gtk::CssProvider` at start); the controls carry `osd`. Keys: a
   `GtkEventControllerKey` on the page in the capture phase for Escape, Page
   Up/Down, Left/Right, Home/End, F11 and Ctrl+Plus/Minus/0; the mouse's back
   button (8) as a `GtkGestureClick` like the library's. Fullscreen through the
   window's `fullscreened` property; while fullscreen the header bar's
   `show-start-title-buttons`/`show-end-title-buttons` are off. A motion controller
   and focus tracking feed `chrome.rs`; a GLib timeout re-checks it.
5. **Opening.** `grid/view.rs`: `GridPage::open` opens an item tile through
   `GridModel::open(position)` and hands the `Arc<ItemViewer>` to a new
   `PageEvents::open_item`; `window.rs` pushes the `ViewerPage` with the texture
   the thumbnail loader already holds for the tile (`Thumbnails::known`, the large
   request first, then the small). On the viewer page's `hidden` or the navigation
   view's `popped`, `Content` scrolls the grid to `ViewerState::tile` and puts the
   focus on it (the grid page already has scroll-and-focus for Back; reuse it).
6. **Strings.** Each string the page shows in `strings/catalog.toml` under a new
   `# The viewer (GNOME; docs/design/gnome-screens.md, The viewer).` heading, notes
   saying where each appears; reuse an existing key with the same words (the grid's
   kind words, Try Again, a reason sentence). `cargo xtask strings`.
7. **Look at it.** Run the app under headless Weston (`--renderer=pixman`) with a
   library holding a few pictures of different sizes, a video, a sound and a file
   of another kind (`hoard-dev add`), light style; screenshot the viewer fitted,
   zoomed, fullscreen and each state into this session's scratchpad. Stop Weston and
   the app afterwards.
8. **Documents.** gnome-screens.md "The viewer" and "Left to the slices", gnome.md
   "Images" (the decoder as built), to what the code does.

## Decisions made here

- Full-size pictures decode with `gdk::Texture::from_bytes`, not the glycin crate;
  animations show their first frame until issue #227 (owner, 2026-12-13). Written
  into gnome.md, Images, and dependencies.md, GNOME.
- Until `gnome-playback`, a video or a sound shows its thumbnail fitted, or its kind's
  icon, with previous and next and no controls (owner, 2026-12-13).
- The header has no Details button or item menu until the slices that fill them
  (`gnome-details`, `gnome-item-actions`); the Can't Show and other-kind pages have no
  Open in Another App… button until `gnome-item-actions` (owner approved with the
  plan, 2026-12-13).

- Best Fit fills the room with every picture, enlarging one smaller than the room;
  the double-click switches between that fit and 100 % (owner, 2026-12-13, over the
  first build's fit that never enlarged). Written into gnome-screens.md, The viewer,
  by the implementer with the change.

## State

Approved by the owner, 2026-12-13.

Built: every plan step. Seen under Weston (light desktop) with temporary debug actions
(removed): the viewer over the library, dark, the thumbnail and picture, zoom steps,
hiding, fullscreen, Escape order, back with the focus put back, Can't Show, other kind,
sound icon, Gone. Documents updated. Not seen: Couldn't Load, the spinner, the Next Item
variant, pan and double-click gestures, real key events.

Orchestrator's check (finish-slice), 2026-12-13:
- Step 2: CI passed on 3b775a6 (run 49157364484, every job).
- Step 3: every changed file is accounted for by the plan (the Android strings file is
  regenerated from the catalog).
- Step 5: Opus review done; findings below, all to be fixed in this round. Their fixes
  are not reviewed again (for "Not verified").
- Step 1 and step 4 are rechecked after the fixes.

## Next step

Review findings 1–13 are fixed in cf411fe. One change remains, the owner's decision
above: `zoom.rs`'s fit is `min(room_w / pic_w, room_h / pic_h)` in device pixels
without the cap at the picture's own pixels, so a 120 × 80 picture is enlarged to fill
the room; the level's floor is that fit (if fit is above 2,000 % the cap is the fit);
Zoom Out stops at fit; the double-click switches between fit and 100 %, and between
them in either direction when 100 % is below fit. Update the zoom tests that assumed
the cap, and replace gnome-screens.md's paragraph "A picture's fit is the room, but
never above the picture's own pixels…" with the new rule and the owner's date.
Then test, clippy, fmt, commit, report.
