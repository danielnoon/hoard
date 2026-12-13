# Slice: gnome-details

- Track: gnome-viewer, milestone M2
- Design areas: [gnome-screens.md, Details](../design/gnome-screens.md#details) and
  [The viewer in a narrow window](../design/gnome-screens.md#the-viewer-in-a-narrow-window),
  [interaction.md, Viewer and details](../design/interaction.md#viewer-and-details),
  [gnome.md, Settings and Navigation](../design/gnome.md#settings),
  [data-model.md, Fields](../design/data-model.md#fields) (the built-in keys; a date is
  shown in local time), [strings.md](../design/strings.md)
- Issues taken: none (#230, the Keyboard Shortcuts dialog's Viewer section, goes to
  `gnome-item-actions`, after the viewer's last keys exist)
- Model: medium (Sonnet). The hardest decision left to the implementer is returning to
  the item when the person goes Back from a place reached through a chip, which is an
  extension of the existing `History<Visit>` with a pure, tested part.

## Goal

The GNOME viewer shows the current item's details as a pane beside the media in a wide
window and as a bottom sheet in a narrow one. The pane stays open or closed from item to
item and from one session to the next. A tag or collection chip goes to that place, and
Back from there returns to the item.

## Acceptance checks

- [ ] The viewer page is an `AdwOverlaySplitView` with its sidebar at the end, 320 sp
      wide, holding an `AdwToolbarView` whose header bar is titled "Details". Its
      content is the media's toolbar view as built by `gnome-viewer`. While the pane is
      open beside the media, the window controls are in the pane's header and not in
      the media's. Fullscreen hides them in both and keeps the pane. Screenshot, wide.
- [ ] The header's Details button (`GtkToggleButton`, `sidebar-show-right-symbolic`,
      tooltip "Details") and F9 open and close the pane. Alt+Enter on an item tile
      opens the viewer with the pane shown. The state is remembered in the settings
      file (group `viewer`, key `details`, off in a new install, read at start and
      written at each change), and survives a step to another item and a restart.
      Unit tests in `settings.rs` follow the existing pattern: default, read back, kept
      beside the other groups.
- [ ] The pane's sections scroll as one, built from `ViewerState::details`:
  - no heading: the title, large, with the description under it;
  - Tags: an `AdwWrapBox` of chips, each with `tag-symbolic` and the name, and a
    tooltip giving the whole path;
  - Collections: the same, with `collection-symbolic`, the path written as
    "Reference › Anatomy", and the same in the tooltip;
  - Fields: an `AdwPreferencesGroup` of `AdwActionRow`s in the `property` style, one
    per `DetailsField`, the value selectable;
  - File.

  A section with nothing in it is left out, heading and all. An item with nothing but
  its file shows only Fields (Added, Changed) and File. The title, from the grid's item, shows at once. Screenshot
  of an item with tags, collections, custom fields and a source.
- [ ] Field names: a custom field's `name`. The built-in keys use the catalog's words,
      reusing the sort strings' keys where the words match: `artist` Artist, `source`
      Source, `rating` Rating, `date` Created, `added` Added, `changed` Changed.
- [ ] Values, each a pure function with unit tests:
  - Text and Choice as given.
  - Url as a link that opens with `gtk::UriLauncher`.
  - Number with no trailing ".0".
  - Rating as five stars filled to the value ("★★★★☆"), with an accessible label
    "4 of 5".
  - Date as "14 Mar 2026" in local time.
  - Moment as "2 Dec 2026, Daniel", or the date alone when `by` is `None`.
  - YesNo as Yes or No.
- [ ] File rows, each from `DetailsFiles`, with unit tests:
  - Kind: the kind's word and the type name ("Image, PNG"), or the word alone.
  - Size: "2480 × 3508, 2.4 MB" (`glib::format_size`), or the size alone without
    dimensions.
  - Length for a video or sound ("1:23", "1:02:03").
  - Pages, Versions and Attachments, each only when the count is above 1 (above 0
    for attachments).
- [ ] Loading: while `details` is `None` with the status `Loading`, the pane shows the
      title alone. After a second of waiting it shows an `AdwSpinner` beneath it. With
      the status `Failed` it shows "Couldn't load the details" with Try Again
      (`ItemViewer::retry`). With `Gone` nothing shows beneath the header. The choice
      is a pure function with tests.
- [ ] A chip is a button that goes to its tag or collection as a place. Going Back
      from there, whether by Alt+Left, the mouse's back button or the path bar's
      history, reopens the viewer over the place it was followed from, on that item,
      with the pane as it was. The grid scrolls there behind it. Going to the
      tag is a visit (`Content::go_to`). The leaving visit remembers the item's tile
      (`Visit::viewing: Option<u64>`). Coming back to a visit with `viewing` set opens
      the viewer on its kept model at that tile (`GridModel::open`). Tests on the pure
      part: a visit kept with `viewing` gives it back from `History::back`; a plain
      visit has none. Seen under Weston: chip, then the tag's grid, then Back, then the
      viewer on the same item.
- [ ] Narrow: under 700 sp the details are an `AdwBottomSheet` over the lower part of
      the viewer with the same contents, moved there by an `AdwMultiLayoutView`. The
      sheet is not modal: the media is not dimmed, and previous and next keep working
      and keep it open. The media is fitted into the room above the sheet. Dragging
      down, F9, Escape and the header's button close it. Escape's order is: leave
      fullscreen, close the sheet, go back. How the media was fitted above the sheet
      is written into gnome-screens.md, moved out of "Left to the slices". Screenshot
      at 600 px wide.
- [ ] The pane, its popover-free content and the sheet are dark on a light desktop, and
      what was seen is written into gnome-screens.md, where `gnome-viewer` left the
      bottom sheet to this slice. Screenshot with the desktop's style light.
- [ ] Every new string is in `strings/catalog.toml`, reusing existing keys; `cargo
      xtask strings` regenerated.
- [ ] gnome-screens.md (Details, narrow viewer, Left to the slices) and gnome.md
      (Settings table: `viewer` / `details`; Navigation: the visit that returns to the
      item) describe what was built.
- [ ] `cargo test -p hoard-gnome` and `cargo clippy -p hoard-gnome --all-targets` pass
      locally; CI passes on the slice's last code commit.

## Out of scope

- Editing anything in the details: M3.
- The tile's menu with its Details item, the item menu, and Copy: `gnome-item-actions`.
- Volume and Subtitles as sections of the playback menu under 500 sp: `gnome-playback`.
- The Keyboard Shortcuts dialog's Viewer section (#230): `gnome-item-actions`.
- A paged viewer for items of several pages: M3. Pages are only counted here.

## Plan

Read first: the mockups `viewer-details` and `viewer-narrow` in
`docs/design/mockups/gnome/`, then `viewer/mod.rs`, `viewer/shown.rs`, `window.rs`
(`Content`: `go_to`, `back`, `come_back`, `leaving`, `open_item`, `viewer_closed`),
`navigation.rs` (`History`), and `settings.rs`.

1. **Pure parts, test-first.**
   - `viewer/details.rs` (no GTK): `field_name(&DetailsField) -> String`,
     `field_value(&DetailsValue) -> Value`, where `Value` is `Text(String)`,
     `Link(String)` or `Stars { filled: u8 }`, and the stars' text and accessible
     label. Also `file_rows(&DetailsFiles) -> Vec<(String, String)>`,
     `duration_text(ms)`, `path_text(&[PathStep], name)` and
     `pane_state(&ViewerState, waited_a_second: bool)`, which gives `Title`,
     `Spinner`, `Failed`, `Gone` or `Ready`. Format dates with `glib::DateTime`
     in the local zone; the tests set the zone through a parameter, so they do not
     depend on the machine's.
   - `settings.rs`: `viewer_details() -> bool` and `set_viewer_details(bool)`, the
     `viewer` group, with tests in the existing style.
   - `navigation.rs` or `window.rs`'s `Visit`: `viewing: Option<u64>`, with a test
     that it survives `History::visit` and `back`.
2. **The pane.** `viewer/details_pane.rs`: a widget that takes a `ViewerState` and
   draws the sections, rebuilt only when `details` or the status change. Chips are
   flat pill buttons (the `pill`-less small style the design names, an icon and a
   label) that call a `go_to(shell::Place, name, path)` callback.
3. **The page.** `viewer/mod.rs`: wrap the media's toolbar view in an
   `AdwMultiLayoutView`:
   - Wide layout: an `AdwOverlaySplitView` (`sidebar-position` end, `collapsed`
     false, sidebar width 320 sp min and max) with the pane's toolbar view as its
     sidebar.
   - Narrow layout: an `AdwBottomSheet` (`modal` false) holding the same pane.

   The layout is switched by an `AdwBreakpoint` at `max-width: 700sp` on the window,
   like the library's, or on an `AdwBreakpointBin` around the page if a window
   breakpoint cannot reach it; write down which. The Details toggle is bound to
   `show-sidebar` or `open`. While the pane is shown wide, the media header's
   `show-end-title-buttons` is off and the pane's is on. F9 is the viewer's key; the
   window's F9 action stays off over the viewer, as built. Escape gains its middle
   step. Fit the media above an open sheet by giving the picture's room the height
   left above the sheet's sheet height, read from the sheet; write down what worked.
4. **Remembering.** The page reads `viewer_details` when it is made and writes it at
   each toggle, through the application's `Settings`, as the tile size is written.
   Alt+Enter on a tile (`grid/view.rs`) opens the item with details forced on, which
   is also written.
5. **Chips and Back.** `Content::follow_from_viewer(location)`:
   - Take the viewer's tile.
   - Pop the viewer without revealing a tile.
   - Visit the leaving place with `viewing = Some(tile)`.
   - `show` the chip's location.

   `come_back` opens the viewer on the visit's model at `viewing` after the grid is
   shown, through the same path as `open_item`. The grid scrolls to the tile behind
   it. Forward from the reopened viewer is not needed: going Back pops the viewer and
   leaves forward history as it is.
6. **Strings.** Details, the built-in field names, Couldn't load the details, Yes, No,
   the stars' accessible label, Pages, Versions, Attachments, Kind, Size, Length.
   Reuse existing keys where the words match. `cargo xtask strings`.
7. **Look at it.** Headless Weston, `--renderer=pixman`, a 1400 × 1150 output, a test
   library under the scratchpad (`hoard-dev add` with `--tag` and `--collection`,
   `hoard-dev item-fields` for custom fields and a source), light style. Take
   screenshots of: the pane wide; the sheet at 600 px; an item with nothing but its
   file; and the chip, Back, viewer sequence. Stop Weston and the app afterwards.
8. **Documents.** gnome-screens.md and gnome.md to what was built.

## Decisions made here

## State

Approved by the owner, 2026-12-13.

Built and seen under Weston (wide pane, sheet at 600 px, Escape order, chip then Back
then the viewer on the same item, light style, fullscreen). Pure parts and settings are
tested. Not yet pushed or run in CI.

Orchestrator's check (finish-slice), 2026-12-13:
- Step 2: CI passed on 9884716 (run 49168365795, every job).
- Step 3: every changed file is accounted for by the plan.
- Step 5: Opus review done; findings below, fixed in this round, not reviewed again.
- The acceptance line "An item with nothing but its file shows only File" was the
  plan's mistake: the design already lists Added among the built-in fields shown, and
  the core always gives Added and Changed, so Fields always has those rows. It reads
  now: such an item shows Fields (Added, Changed) and File only.

## Next step

The implementer fixes these, each in this slice's files, with a test where the rule can
be pure, then reports:

1. **The way back can reopen on the wrong item.** `window.rs` `follow_from_viewer` /
   `come_back` keep only the tile. Keep the item's id beside it (`viewing:
   Option<(u64, String)>`). On the way back, if the kept model's tile no longer holds
   that id (`GridModel::tiles(tile, 1)`), look for the id among the tiles within 100
   on either side; if it is found, open there; if not, open the one-item viewer by id
   (`HoardCore::viewer(id)`, with no previous or next). Put the choice of tile in a
   pure function with tests (same tile, moved by one, gone).
2. **The tick callback runs every frame.** `viewer/mod.rs:588-600`. Remove it. Follow
   the height another way: the window's `default-height`, `maximized` and
   `fullscreened` notifications, or a size-allocate override on a small wrapper
   widget, and only while the narrow layout is shown. Correct gnome-screens.md's "since
   GTK has no signal for it".
3. **Details bullets.** gnome-screens.md, Details: merge the two overlapping bullets
   ("An item with no title… still has its File section" and the new "Every item has
   Added and Changed…") into one: an item with no title, description, tags,
   collections or custom fields shows Fields with Added and Changed, and File.
4. **The grid behind the reopened viewer.** After a chip and Back, the grid behind the
   viewer is scrolled to the item's tile (reveal it, or restore the visit's kept
   scroll with the tile as its first shown) before or as the viewer is pushed.
5. **gnome.md, Navigation** says the viewer reopens "by Back or by Forward". Only Back
   can; correct it.
6. **The spinner after Try Again.** `details_pane.rs:118-123`: the one-second wait
   starts again whenever the pane goes back to Loading, not only on a new item.
7. **A link with leading or trailing whitespace.** `details.rs:106-109` and
   `details_pane.rs:329`: trim once, and use the trimmed value both to decide and to
   launch.
8. **`number_text` edge values.** `-0.0` reads "0"; a value at or above 1e15, or
   below 1e-6 but not zero, is written with an exponent (`{:e}`); the tests cover
   these. (NaN and infinity cannot come through JSON.)
9. **The Previous button lost its round background.** In the screenshots
   `shots-details/wide3.png` and `narrow3.png`, the Previous button over the media
   shows only its chevron while Next keeps its `osd` circle (in `gnome-viewer`'s
   `shots/v1.png` both had one). Find which change did it (probably the CSS scoping
   or the class moves) and restore it.
10. **Hardening and tests.**
    - Make stamping `viewing` on the leaving visit a pure helper with a test that
      `go_to_viewing` sets it and a plain `back()` leaves it `None`.
    - Reset the pane's vertical scroll when the item changes.
    - When a pane rebuild removes the widget that had focus, put the focus back on
      the media.
    - Add `pane_state` tests: `Failed` with details present gives Ready; `Ready`
      with details `None` gives Title or Spinner.
    - Add a `field_name` test for an unknown key with no name.
    - Pin the locale (or say why it is not needed) for the date tests' `%b`.
    - Add a `field_value` test that a rating above 5 is clamped.
    - Give the section heading "File" its own catalog key, not `viewer_kind_file`.

Then `cargo test -p hoard-gnome`, `cargo clippy -p hoard-gnome --all-targets`, `cargo
fmt --all`, `cargo xtask strings`; commit; report each item with what shows it fixed.
Run Weston only for item 9 and, if cheap, item 4; stop it afterwards.
