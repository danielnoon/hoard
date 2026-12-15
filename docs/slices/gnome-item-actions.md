# Slice: gnome-item-actions

- Track: gnome-viewer, milestone M2
- Design areas: [gnome-screens.md, The tile's menu](../design/gnome-screens.md#the-tiles-menu),
  [The two menus](../design/gnome-screens.md#the-two-menus) (the item menu),
  [Header](../design/gnome-screens.md#header), [States](../design/gnome-screens.md#states),
  [Keyboard](../design/gnome-screens.md#keyboard),
  [Keyboard Shortcuts and About](../design/gnome-screens.md#keyboard-shortcuts-and-about),
  [Icons](../design/gnome-screens.md#icons), [interaction.md, Viewing](../design/interaction.md#viewing),
  [gnome.md](../design/gnome.md) (Packaging, for the portals; Grid), [strings.md](../design/strings.md)
- Issues taken: #230 (the Keyboard Shortcuts dialog's Viewer, Video and Sound
  sections), #206 (an item of kind Other shows the image icon; proposed:
  `text-x-generic-symbolic`)
- Model: medium (Sonnet). The hardest decision left to the implementer is getting the
  original into the cache: streamed to disk, cancellable, fetched once per item a
  session, and the toast that follows it. It uses the core's HTTP client and a one-item
  `ItemViewer` as they are.

## Goal

The GNOME app's item tiles have their menu (Open, Details, Copy, Open in Another App…),
and the viewer has its item menu (Copy, Open in Another App…, Fullscreen). Both fetch
the original into the app's cache first. The viewer's Can't Show, Can't Play and
other-kind pages offer Open in Another App…, and the Keyboard Shortcuts dialog lists the
viewer's keys.

## Acceptance checks

- [ ] **The tile's menu.** A `GtkPopoverMenu` at the pointer, or at the tile when opened
      from the keyboard:
  - It opens with a right-click, a long press on a touch screen, Shift+F10 or the
    Menu key.
  - An item tile's menu: Open (as a click), Details (Alt+Enter; opens the viewer with
    the details shown, as Alt+Enter does), Copy (Ctrl+C) and Open in Another App….
  - A folder tile's menu has Open alone.
  - Ctrl+C on a focused item tile copies it.

  Seen under Weston with screenshots of both menus.
- [ ] **The viewer's item menu.** A `GtkMenuButton` in the header (`view-more-symbolic`,
      tooltip "Item Menu") with Copy (Ctrl+C), Open in Another App… and Fullscreen
      (F11). Fullscreen reads Leave Fullscreen while fullscreen. Ctrl+C in the viewer
      copies the current item. While the menu is open, the viewer's keys are the
      menu's, as for the bar's menus (`playback::left_to_menu` or its like). Screenshot.
- [ ] **The original, fetched first.** `item_actions.rs`, or a module beside
      `viewer/file.rs`, fetches an item's original into
      `<user cache dir>/hoard/originals/<item id>/<file name>`:
  - The file name is `ViewerFile::file_name`, made safe for a path (no separators,
    not empty, not `.` or `..`), or the item's id when there is none.
  - It is found through a one-item `ItemViewer` (`HoardCore::viewer(id)`) for a tile,
    and from the viewer's own state in the viewer.
  - It streams to disk through `HttpClient::open` on the thumbnails' client and
    runtime, never whole in memory, into a temporary name that is renamed once
    complete.
  - It is fetched once per item a session; a second Copy uses the file already there.
  - Cancelling stops the stream and removes the partial file.
  - The `originals` directory is removed when Hoard quits and at start, in case a
    crash left one.

  The path rule and the "already there" rule are pure functions with tests. The
  streaming is tested against the core's in-memory HTTP client: a complete fetch, a
  failed one leaves no file, and a cancelled one leaves no file.
- [ ] **Toasts.**
  - A fetch that takes more than a second shows a toast that stays, "Getting
    “hands-ref-07.png”…", with Cancel. It is dismissed when the fetch ends.
  - Copy then says "Copied to clipboard".
  - A failed fetch says "Couldn't get the file".
- [ ] **Copy.** An image goes on the clipboard as a picture (`gdk::Texture`, decoded
      off the main thread) and as a file (`gdk::FileList`). Anything else goes on as a
      file. Whether a file on the clipboard reaches another app from inside the
      Flatpak (GTK's file-transfer portal) is written into gnome-screens.md as found,
      or as not seen, and moved out of "Left to the slices".
- [ ] **Open in Another App….** Hands the cached original to `gtk::FileLauncher` with
      `always-ask` on, which inside the Flatpak is the OpenURI portal's app chooser.
      What was seen is written into gnome-screens.md and moved out of "Left to the
      slices".
- [ ] **The states' button.** Can't Show This Image, Can't Play This Video, Can't Play
      This Sound and the page of a file of no first-class kind have an Open in Another
      App… button doing the same.
- [ ] **Keyboard Shortcuts (#230).** The dialog gains these sections, each from the
      strings catalog:
  - Viewer: previous and next, first and last, zoom in, out and best fit, fullscreen,
    details (F9), copy (Ctrl+C), back (Escape);
  - Video and Sound: play or pause (Space), seek back and forward (Left, Right),
    volume (Up, Down), mute (M), fullscreen (F);
  - Library: copy (Ctrl+C), Open With Details (Alt+Enter) and the tile's menu
    (Shift+F10).

  Every key in gnome-screens.md's and interaction.md's tables that the app now has is
  listed. Screenshot.
- [ ] **#206.** An item tile of kind Other with no thumbnail shows
      `text-x-generic-symbolic`, not `image-x-generic-symbolic`. The rule
      (`grid/layout.rs`) is tested, and gnome-screens.md's Tiles bullet names it.
- [ ] **Strings and documents.** Every new string is in `strings/catalog.toml`,
      reusing existing keys. `cargo xtask strings` is regenerated. gnome-screens.md
      and gnome.md describe what was built.
- [ ] **Tests and CI.** `cargo test -p hoard-gnome` and `cargo clippy -p hoard-gnome
      --all-targets` pass locally, and CI passes on the slice's last code commit.

## Out of scope

- M3's actions in either menu (tagging, adding to a collection, trashing, selection).
- A folder tile's actions beyond Open: M3.
- Dragging an item out of the app.
- Keeping originals between sessions.

## Plan

Read first:
- `grid/tile.rs` (its gestures; the secondary button is left for this menu);
- `grid/view.rs` (`PageEvents`, the key handler);
- `viewer/mod.rs` (header, keys, `left_to_menu`, the state pages);
- `viewer/file.rs` and `grid/thumbnails.rs` (`Thumbnails::fetch`, the client and
  runtime);
- `dialogs.rs` (the shortcuts dialog);
- `application.rs` (quit, start);
- `window.rs` (`Content`, the toast overlay).

Check that the mockups `tile-menu` and `viewer-menus` match.

1. **Pure parts, test-first.** The cache path from an item id and a file name. The
   "already fetched" check. The toast's text. The icon for a kind (#206).
2. **The fetch.** A `Originals` value owned by the window's `Content`, keyed by item
   id. It runs one fetch per item at a time and shares it when asked again while it
   runs. It streams to a temporary file, renames it, and can be cancelled. Quit and
   start remove the directory. Tests against the in-memory HTTP client.
3. **Actions.** `win.item-copy`, `win.item-open-with` and `win.item-details`, each with
   the item: a tile's position, or the viewer's current item. They are wired to both
   menus, Ctrl+C and the states' buttons.
4. **The tile's menu** in `grid/view.rs` or `grid/tile.rs`: right-click, long press,
   Shift+F10 and Menu. The popover is placed at the pointer or the tile.
5. **The viewer's item menu** in the header, with the Fullscreen item following the
   state, and the keys left to the menu while it is open.
6. **Copy and Open in Another App**, with the toasts.
7. **The shortcuts dialog's sections**, #206, the strings, `cargo xtask strings`.
8. **Look at it.** Headless Weston, `--renderer=pixman`, a 1400 × 1150 output, the
   scratchpad's library. Take screenshots of: both menus, the toast of a slow fetch
   (the server SIGSTOPped), "Copied to clipboard", "Couldn't get the file", Can't Show
   with its button, and the shortcuts dialog. Check the clipboard's contents with
   `wl-paste --list-types` if the container has it. Stop everything afterwards.
9. **Documents.**

## Decisions made here

## State

Approved by the owner, 2026-12-15. Built and looked at under Weston; reported to the
orchestrator. Departures from the plan: no `win.item-*` actions (the tile's menu has a
`tile` action group on the grid view, the viewer's a `viewer` group on its page, and
Ctrl+C is a key handler in each); the fetch lives in `originals.rs`, the actions in
`item_actions.rs`.

Orchestrator's check (finish-slice), 2026-12-15:
- CI passed on 6a77b98 (run 49666710940, every job).
- Every changed file is accounted for; `android/.../strings.xml` is the generator's
  output from the catalog.
- Opus review done; findings below, to be fixed in this round.

## Next step

The orchestrator checks the review fixes (all 11 findings, one commit), pushes, and reads
CI on the head commit. Not seen, for want of input injection under Weston: a key typed in
the tile's open menu (item 6) and Cancel pressed while the item is read (item 5); both
are covered by pure rules and tests, and the second by the code's shape. The shortcuts
dialog's Library section was seen (2026-12-15); its Search section's subtitle was not.
`AdwShortcutLabel` draws Page Up and Page Down as `Page_Up` and `Page_Down` whatever the
spelling: left as is, and noted in gnome-screens.md.
