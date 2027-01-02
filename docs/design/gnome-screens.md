# GNOME app: screens

Every screen of the GNOME app that M2 builds, at the level a slice builds from: the
widget of each part, the layout from the narrowest window to the widest, pointer and
keyboard, focus, every state, the icons and the starting copy.

- What the screens are for, and how a person moves between them, is in
  [interaction.md](interaction.md). This file does not repeat it; it settles what that
  file leaves to the app.
- Packaging, the bundled server, the grid's model and what was measured are in
  [gnome.md](gnome.md).
- Mockups are in [`mockups/gnome/`](mockups/README.md). A reference such as
  [library](mockups/gnome/library.png) (4) means callout 4 on that picture. A mockup
  shows the layout, the copy and what each icon stands for. Its pixels are not a
  specification: the widgets named here are.
- M3's areas arrive here as their design slices are approved. The first is
  [Selecting](#selecting), with marking items sensitive, the second
  [Collections](#collections), the third [Tags](#tags), and the fourth what M3 adds
  to [Search](#suggested-values); then items of several pages
  ([Pages](#pages) in the viewer, [An item's pages](#an-items-pages),
  [Add as One Item](#add-as-one-item) and [Combining](#combining)),
  [Versions](#versions), [Attachments](#attachments) and
  [Editing a picture](#editing-a-picture), [slideshows](#a-slideshow) and
  [Library Settings](#library-settings), [Libraries](#libraries),
  [Add From an Address](#add-from-an-address) and
  [Export and Import](#export-and-import): designed, and not built. For
  the others the screens leave room as
  [interaction.md](interaction.md#every-area-of-v1) lays them out.

## Reading this file

- **Widgets** are libadwaita 1.10 and GTK 4.24, in the GNOME 51 runtime. A part with no
  stock widget is called **custom**, with what it is made of.
- **Sizes** are written in `sp`. For the two breakpoints and the widths of the sidebar
  and the details pane that is libadwaita's unit: a pixel at the default text size,
  growing with the desktop's Large Text setting. Everything else (the window's default
  and smallest size, tiles, gaps, margins, dialogs, popovers) is given to GTK as plain
  application pixels, the same number, and does not grow with the text size.
- **Copy** is starting copy. Each string is in the strings catalog
  ([strings.md](strings.md)). It follows the
  HIG: header capitalisation for headings, buttons, menu items, tooltips and switch
  labels; sentence capitalisation for body text; no full stop at the end of a label or
  of a body that is one sentence; an ellipsis on a menu item or button only when it
  needs more input before it acts; a button outside a header bar has an icon or a
  label, not both. A chip and the upload line at the sidebar's foot carry both: they
  are a row's worth of content that can be clicked, not a button's label.
- **Icons** are named as the app will ask for them. [Icons](#icons) says which come
  from the system's theme and which the app bundles.
- Every control in a header bar that shows only an icon has a tooltip, given with it.

## The window

One `AdwApplicationWindow` holding an `AdwToastOverlay`, and in it an
`AdwNavigationView` with two pages: the **library** and the **viewer**. The viewer is
pushed over the library, so it covers the sidebar as well as the grid, and popping it
returns to the library as it was. M3 adds a third, [an item's pages](#an-items-pages),
pushed over the viewer, and a fourth, [a slideshow](#the-slideshows-page), pushed over
the library or the viewer (designed, not built). Pictures: [library](mockups/gnome/library.png),
[narrow](mockups/gnome/narrow.png), [wide](mockups/gnome/wide.png).

The library page is an `AdwOverlaySplitView`: the sidebar, and the content, each an
`AdwToolbarView` with its own `AdwHeaderBar`.

### Size

| | |
|---|---|
| A new install opens at | 1200 × 760 px |
| Smallest | 360 × 294 px (`width-request`, `height-request`), which is Files' minimum |
| Remembered | Width, height and whether it was maximised, in the app's settings file ([gnome.md](gnome.md#settings)); fullscreen is not remembered |
| Sidebar | A quarter of the window, never under 180 sp or over 280 sp (`AdwOverlaySplitView`'s defaults) |

### What changes with width

Two breakpoints (`AdwBreakpoint` on the window), and nothing else moves. M3 adds a third, at 1000 sp, for [the details of a selection](#the-details-of-a-selection) alone.

| Window | Sidebar | Search | Scope switch | Upload progress |
|---|---|---|---|---|
| Over 700 sp | Beside the content | Entry in the header, 440 sp wide at most, centred | At the header's start, after the add button | Foot of the sidebar |
| 500 to 700 sp | Hidden; a header button and F9 slide it over the grid ([narrow](mockups/gnome/narrow.png) (1, 2)) | Entry in the header, as wide as there is room | Start of the line above the grid ([search-narrow](mockups/gnome/search-narrow.png) (1)) | A button in the header ([add-progress-narrow](mockups/gnome/add-progress-narrow.png)) |
| Under 500 sp | The same | A search button; the header shows the place's name ([narrow](mockups/gnome/narrow.png) (3, 4)); searching opens a bar under the header ([search-narrow](mockups/gnome/search-narrow.png) (2 to 4)) | In the search bar, under the entry | The same button |

- The sidebar over the grid is `AdwOverlaySplitView` collapsed. Choosing a place, a
  click on the grid or Escape puts it away. Above 700 sp the sidebar cannot be hidden:
  F9 does nothing there.
- Under 500 sp the header's title is what gives way: it is cut with an ellipsis, and
  left out while the upload button needs its room.
- A maximised window on a 3440 px monitor is the same layout with more columns
  ([wide](mockups/gnome/wide.png)). The grid fills the window. The entry stays 440 sp
  and centred.
- The grid's margin is 18 sp, and 12 sp under 500 sp. The grid reads its own width,
  which is the window's under 700 sp, and compares it in sp: the 500 sp breakpoint
  grows with the desktop's Large Text as the window's own do (issue #205, owner,
  2026-12-11).
- The viewer has the same two widths: [the viewer in a narrow window](#the-viewer-in-a-narrow-window).

### The sidebar

An `AdwSidebar` ([library](mockups/gnome/library.png)).

- **Header:** the title "Hoard"; from M3 [the library button](#the-library-button)
  in its place (designed, not built). At its end the main menu, a `GtkMenuButton` with
  `open-menu-symbolic`, tooltip "Main Menu", F10 ([Main menu](#the-main-menu)).
- **First section, no heading** (1): All (`view-grid-symbolic`), Inbox
  (`inbox-symbolic`), Tags (`tag-symbolic`) and, for someone who may see it, Trash
  (`user-trash-symbolic`; [The Trash](#the-trash), [trash](mockups/gnome/trash.png)
  (1)). The Inbox's count is a label in the row's
  suffix, shown while it is above zero: `AdwSidebar` has no count of its own. The Trash
  has no count. Of the pictures, [library](mockups/gnome/library.png) and
  [trash](mockups/gnome/trash.png) draw its row; the others leave it out.
- **Second section, "Collections"** (2): the top-level collections in the library's
  order, a regular one with `collection-symbolic` and a smart one with
  `folder-loupe-symbolic`. The heading's suffix (`AdwSidebarSection:suffix`) is a
  flat button, `list-add-symbolic`, tooltip "New Collection" (9), absent for a role that
  cannot make one. The section and its heading stay when there are no collections, so
  the plus is always reachable.
  `AdwSidebar` draws no heading for a section with no items (seen in `gnome-window`,
  2026-12-10). So while a library has no collections and the role can make one, the
  section holds one item, "New Collection" with `list-add-symbolic`, which opens the
  same dialog as the plus and is not a place; with it the heading and its plus draw
  too, and it goes when the first collection exists (owner, 2026-12-16, issue #142).
  From M3 the heading leads to [the Collections page](#the-collections-page), and a
  collection's row has [a menu](#a-collections-menu) and takes
  [what is dragged onto it](#dragging), as the Trash's row does.
- **Third section, "Slideshows"** (M3; designed, not built): the saved slideshows by
  name, while there are any ([The sidebar's Slideshows](#the-sidebars-slideshows)).
- Choosing the place a search is in goes to that place's top level as a visit, leaving
  the search in Back (owner, 2026-12-11).
- The sidebar scrolls as a whole when the collections outgrow it. A name too long for
  its row is cut with an ellipsis and shown whole in a tooltip.
- A row is chosen with a click, or with the arrow keys and Enter. The row of the
  top-level place stays selected while the content goes deeper, and during a search
  started there. Choosing the row already selected goes to that place's top level;
  at that top level it does nothing, and the grid, its scroll and its tiles stay
  (owner, 2026-12-11).
- When the collections change, the chosen collection stays chosen under its present
  name. When another device deletes it, or the collections are not known after the
  active library changes, All is chosen; deleted in this window, the app goes where
  [Delete…](#rename-move-to-and-delete) says. The Trash's row goes when the user's role no longer lets
  them see it, and All is chosen if the Trash was.
- `drag-motion-activate` is off: a drag held over a row does not change place, because
  in M2 the whole window is one drop target. M3 turns it on
  ([Dragging](#dragging)).
- **Foot:** upload progress, only while there is any, in the bottom bar of the
  sidebar's `AdwToolbarView`, as Files does ([Progress](#progress)).

### The content header

In order ([library](mockups/gnome/library.png) (4 to 6)):

| Part | Widget | Icon, tooltip |
|---|---|---|
| Sidebar button, only under 700 sp | `GtkToggleButton` | `sidebar-show-symbolic`, "Show Sidebar" |
| Add | `AdwSplitButton` | `list-add-symbolic`, "Add Files"; the arrow, "More Ways to Add" |
| Scope switch, over 700 sp while a search in a place is shown | `AdwToggleGroup` ([Scope](#scope)), at the start to balance View Options at the end (owner, 2026-12-12) | |
| Upload progress, only under 700 sp and while files are added | `GtkMenuButton` holding a ring the app draws (`progress_widgets.rs`) | "Adding Files" |
| Search, as the header's title widget | Custom entry ([Search](#search)); under 500 sp, and in M2 in the Trash at any width, an `AdwWindowTitle` with the place's name | |
| Search button, only under 500 sp | `GtkToggleButton` | `system-search-symbolic`, "Search" |
| Play Slideshow, at 500 sp and wider, where there are items to play (M3, [Starting one](#starting-one)) | `GtkButton` | `media-playback-start-symbolic`, "Play Slideshow (F5)" |
| Select Items, at 500 sp and wider, for someone who may act on a selection; not in the top level of Tags; unavailable in a grid with no items ([Selecting](#selecting)) | `GtkButton` | `selection-mode-symbolic`, "Select Items" |
| View options | `GtkMenuButton` | `view-sort-descending-symbolic`, "View Options" |
| Window controls | The header bar's own | |

While items are being selected the header is another one
([The header while selecting](#the-header-while-selecting)).

There are no back and forward buttons. Alt+Left and Alt+Right, the mouse's back and
forward buttons and the path bar do that work, and the header keeps its room for
search.

### Colours

The library follows the desktop's light or dark style. The viewer is always dark
([The viewer](#the-viewer)).

### Keys that work everywhere in the window

| Do this | With |
|---|---|
| Main menu | F10 |
| Show or hide the sidebar (narrow window), or the details (viewer; from M3 the details of a selection while items are selected) | F9 |
| Keyboard Shortcuts | Ctrl+? |
| Preferences | Ctrl+comma |
| Close the open dialog, or the window when there is none | Ctrl+W |
| Quit Hoard | Ctrl+Q |
| Undo, while a toast offers it (M3, [What follows a selection's action](#what-follows-a-selections-action)) | Ctrl+Z |

Ctrl+W closes a dialog as its close button does (owner, 2026-12-22, issue #141); on "Stop
Adding Files?" that is Keep Open. Unlike Escape, it does not first leave a subpage or a
list of suggestions. A dialog that is open already is not opened again.

F10 with the sidebar over the grid and hidden slides the sidebar in first, then opens
the menu.

When the window opens, focus is in the grid.

## Starting

Pictures: [start-states](mockups/gnome/start-states.png). Opening the app makes sure
the bundled server runs ([gnome.md](gnome.md#the-bundled-servers-lifetime)) and shows
the place and scroll position last open. Nothing is asked and nothing is set up.

| State | The content shows |
|---|---|
| The server is starting | Nothing for the first second. After that an `AdwStatusPage` with an `AdwSpinnerPaintable` as its paintable and "Starting the Library…" (1). The sidebar and header are there from the start; add, search and view options are unavailable until the library answers |
| A new, empty library | `AdwStatusPage`, `image-symbolic`: "Add Your First Files", "Drop files or folders here, paste them, or choose them", a suggested pill button "Add Files…" (2) |
| The server could not be started | `AdwStatusPage`, `dialog-warning-symbolic`: "The Library Could Not Start", the reason in a sentence, a suggested pill "Try Again" and "Copy Details" (3) |
| The server stopped while the app ran | The app starts it again by itself, up to three times in a row. With a grid on screen, the grid stays under an `AdwBanner`: "The library stopped. Starting it again…" ([grid-states-more](mockups/gnome/grid-states-more.png) (2)). After the third failure the banner reads "The library stopped" with the button "Start Again"; with nothing on screen, the page (`AdwStatusPage`, `dialog-warning-symbolic`) "The Library Stopped", "Hoard's server closed unexpectedly", "Start Again" and "Copy Details" (4) |

- A server that has not answered five minutes after it was started is stopped, and the
  library could not start, with the reason "Hoard's server could not start" (owner,
  2026-12-22, issue #132). While the server is upgrading the library's database after an
  update, no time limit runs, and the five minutes run anew once it has finished (owner,
  2026-12-29): an upgrade that is stopped begins again, and the person can quit.
- The starting page, once shown, stays while the server is started again.
- Copy Details copies the versions of the app and the server and the server's last
  lines of output, and a toast says "Details copied to clipboard".
- While the library cannot be reached, tiles already loaded stay; the viewer says
  "Couldn't Load This Item" for anything it cannot fetch.
- A second launch while Hoard runs without a window brings the window back
  ([gnome.md](gnome.md#the-bundled-servers-lifetime)).

## A grid

Pictures: [library](mockups/gnome/library.png),
[collection](mockups/gnome/collection.png),
[tile-sizes](mockups/gnome/tile-sizes.png), [tile-menu](mockups/gnome/tile-menu.png),
[view-options](mockups/gnome/view-options.png),
[path-and-order](mockups/gnome/path-and-order.png),
[grid-states](mockups/gnome/grid-states.png),
[grid-states-more](mockups/gnome/grid-states-more.png).

A `GtkGridView` in a `GtkScrolledWindow`, built as [gnome.md](gnome.md#grid) says.

### Tiles

- A tile is a square holding the thumbnail whole
  ([interaction.md](interaction.md#grids)), on a faint well with 9 sp corners.
- **Four sizes**, each the most a tile's side may measure: small 128 sp, medium 192,
  large 256, extra large 384. A new install starts at medium. The gap between tiles is
  12 sp at every size.
- **Columns:** as few as keep a tile at or under its size. With `W` the grid's width
  inside its margins and `S` the size, columns = ⌈(W + 12) / (S + 12)⌉, and the tiles
  share the width evenly. So tiles grow with the window until they reach their size;
  then a column is added and they are a little smaller again. They never grow past
  their size ([tile-sizes](mockups/gnome/tile-sizes.png) (1)). `max-columns` is set to that count.
  Beside [the details of a selection](#the-details-of-a-selection) `W` is the width the
  grid would have without them, and the tiles share the width that is left.

| Window | Small | Medium | Large | Extra large |
|---|---|---|---|---|
| 360 sp | 3 | 2 | 2 | 1 |
| 620 sp | 5 | 3 | 3 | 2 |
| 1200 sp, sidebar shown | 7 | 5 | 4 | 3 |
| 3440 sp, sidebar shown | 23 | 16 | 12 | 8 |

- **Thumbnails:** a 256 px texture while the tile is at most 256 device pixels, a
  512 px one above that, by its size without the details of a selection beside it: extra large tiles, and every size but small on a display
  scaled to 200% ([gnome.md](gnome.md#grid), [tile-sizes](mockups/gnome/tile-sizes.png)
  (2)). A resize or a change of scale that crosses 256 device pixels has the tiles on
  screen change to the other size.
- **Badge**, bottom start, for what is not a still image
  ([library](mockups/gnome/library.png) (7)): `media-playback-start-symbolic` and the
  length for a video; `audio-x-generic-symbolic` and the length for a sound; a pages
  glyph and the count for several pages; `media-playlist-repeat-symbolic` alone for an
  animated image (the mockups write "GIF" there).
- **A sensitive item**, for someone who sees sensitive items, carries a second badge at
  the top end: `view-conceal-symbolic` alone
  ([selection-sensitive](mockups/gnome/selection-sensitive.png) (1);
  [Marking sensitive](#marking-sensitive)).
- **Folder tiles** ([collection](mockups/gnome/collection.png) (3)): the same square,
  with the collection's or tag's icon, its name on one line and "86 items" beneath. In a
  tile too small for all three, as small tiles are beside the details of a selection,
  the icon is smaller and the count is left out (owner, 2027-01-02).
  They come first, and the items begin on a new row: the grid's list holds empty
  filler positions after the folder tiles to the end of their row, which draw
  nothing, take no pointer and are not focusable, and change with the columns (owner,
  2026-12-11).
  Found with GTK 4.24.1 on 2026-12-11: `GtkGridView` has no sections, so the fillers
  are list positions whose `GtkListItem` has `focusable`, `activatable` and
  `selectable` off. The focus never lands on one, but it does not skip them either:
  a key whose step lands on one leaves the focus where it is. The grid's own key
  handler, in the capture phase, takes those steps over the fillers: Right and Left go
  to the first item or the last folder; Down, Up, Page Down and Page Up go on by the
  same step, to the tile below or above the fillers (to the last item or folder when
  there is none). With no items there are no fillers.
- **A tile whose thumbnail is loading** is the empty well. Every item a grid shows has
  its thumbnail made, or has none ([server.md](server.md#media)), so a thumbnail the
  library does not have (a 404) is never asked for again: the tile shows its kind's
  icon in the well (`image-x-generic-symbolic`, `video-x-generic-symbolic` or
  `audio-x-generic-symbolic`: `layout::kind_icon`), or `image-missing-symbolic` when the
  thumbnail could not be loaded (any other failure, asked for again at a reload).

### The row above the grid

A row 44 sp high between the header and the grid, in a collection or a tag, on
[the Collections page](#the-collections-page), at the top level of Tags and in the Trash. All and the Inbox have none. The Trash has no path: its
count is at the row's start ([The Trash](#its-grid)).

- **Path bar**, at its start ([collection](mockups/gnome/collection.png) (2)): custom,
  a box of flat buttons with `go-next-symbolic` between them, one per place from the
  top-level place to this one. The last is the place shown and does nothing. From M3 a
  collection's path begins with "Collections", and its last part is
  [the collection's menu](#a-collections-menu); a tag's last part is
  [the tag's menu](#a-tags-menu), and at the top level of Tags the row has a button,
  Manage Tags, before the count ([The tag manager](#the-tag-manager)). When the
  path is wider than its room, its first parts fold into one button, "…", tooltip
  "Parent Places", that opens them as a menu; the place shown and its parent always
  stay ([path-and-order](mockups/gnome/path-and-order.png) (1)).
- **Count**, at its end, dimmed (6): "3 collections, 214 items" in a collection,
  "3 tags, 214 items" in a tag, "1240 tags" at the top level of Tags. Digits are not grouped for now (owner,
  2026-12-11). A part that is
  zero is left out. Under 700 sp it gives the items alone, and it yields to the path
  when both do not fit.
- The row stays above the place's state pages (an empty place, one that could not
  load) once the place is read, so the path still leads out of it (owner, 2026-12-11).
- During a search the row holds the result line instead
  ([Search](#the-line-above-the-results)).

### Pointer

| Do this | With |
|---|---|
| Open an item or a folder | A click, or a tap |
| The tile's menu | Right-click; a long press on a touch screen |
| See a title | Rest the pointer on a tile: a tooltip with the title, or the file name when there is none; a folder's name |

- The click is the tile's own `GtkGestureClick`, on release. `single-click-activate` is
  not used: it makes the grid select whatever the pointer passes over.
- Nothing is highlighted under the pointer. What a click does with Ctrl or Shift, and
  while items are being selected, is in [Selecting](#selecting).
- A middle click opens a tile, a folder's or an item's, as a click does (owner,
  2026-12-25); a
  double-click does nothing more than a click. Every new page ignores presses for the
  desktop's double-click time (`gtk-double-click-time`), so a double-click goes one
  level deeper, not two (owner, 2026-12-11).

### Keyboard

| Do this | With |
|---|---|
| Move focus | Arrow keys; Home and End for the first and last tile; Page Up and Page Down by a screen |
| Open the focused item or folder | Enter |
| Open it with the details shown | Alt+Enter |
| The tile's menu | Shift+F10 or the Menu key |
| Copy the focused item | Ctrl+C |
| Move the focused item to the Trash; in the Trash, for an admin, delete it for good, after asking | Delete |
| Mark the focused item as triaged, in the Inbox | Ctrl+M |
| Up to the parent place (none at a top-level collection, All, the Inbox or Tags; from M3 a top-level collection goes up to [the Collections page](#the-collections-page)) | Alt+Up |
| Back, forward | Alt+Left, Alt+Right |
| Search here; search everywhere | Ctrl+F, or typing; Shift+Ctrl+F |
| Reload | F5 or Ctrl+R; from M3 Ctrl+R alone, when F5 plays a slideshow ([Starting one](#starting-one)) |
| Larger, smaller tiles | Ctrl+Plus, Ctrl+Minus |
| Add files; add with options; a new collection | Ctrl+O; Shift+Ctrl+O; Shift+Ctrl+N |
| Paste files or a picture | Ctrl+V |
| Move the focused tile along a collection's order; rename or delete the focused collection (M3, [Collections](#collections)) | Ctrl+Shift with Left, Right, Home or End; F2; Delete |
| Rename or delete the focused tag, for someone who may manage tags (M3, [Tags](#tags)); in the tag manager, a new tag and a search of tags | F2; Delete; Ctrl+N; Ctrl+F |
| Play, rename or delete the focused slideshow in the sidebar, the last two for someone who may manage slideshows; on a slideshow's page, play and rename it (M3, [Saved slideshows](#saved-slideshows)) | F5; F2; Delete; F5; F2 |

- Focus is a ring around the tile ([tile-menu](mockups/gnome/tile-menu.png) (1)), shown
  when the keyboard is used. Tab moves between the sidebar, the header and the grid,
  and the grid is one stop.
- In a narrow window with the sidebar over the grid, focus moves into the sidebar when
  it opens and back to the grid when it closes.
- Coming back from the viewer, focus is on the tile of the item last shown, scrolled
  into view. Coming back to a place through Back, focus and scroll are where they were.
- A printable key typed in the grid goes to the search entry
  ([Search](#search)). Space is not one of them: it selects the focused tile
  ([Selecting](#selecting)).

### The tile's menu

A `GtkPopoverMenu` at the pointer, or at the tile when opened from the keyboard
([tile-menu](mockups/gnome/tile-menu.png) (2)).

| Item | Does |
|---|---|
| Open | The same as a click |
| Details (Alt+Enter) | Opens the item in the viewer with the details shown |
| Copy (Ctrl+C) | Puts the item on the clipboard: an image as a picture and as a file, anything else as a file |
| Open in Another App… | Hands the file Hoard shows to the system's app chooser |
| Open Original in Another App… | Only for an item whose file the library converted ([server.md](server.md#formats)): hands the original, as it was added, to the app chooser |
| Add to Collection… (M3) | For someone who may edit items, not in the Trash: [the chooser](#the-chooser), for this item |
| Remove From Collection; Move to Start, Move to End (M3) | In a regular collection's grid, for someone who may edit items: [Filing](#filing-items-without-a-drag), [Reordering](#reordering) |
| Mark as Triaged (Ctrl+M) | In a section of its own with the next, for someone who may triage, and only in the Inbox or a search of it: takes the item out of the Inbox ([An item's state](#an-items-state)) |
| Mark as Sensitive, or Mark as Not Sensitive | For someone who may triage and sees sensitive items on this computer, between those two: [Marking sensitive](#marking-sensitive) |
| Move to Trash (Delete) | For someone who may triage: moves the item to the Trash |
| Select | In a section of its own, last, for someone who may act on a selection: selects the tile, which begins [selecting](#selecting) |

In the Trash, Restore and, for an admin, Delete Permanently… (Delete) stand where
Mark as Triaged, the sensitive entry and Move to Trash do ([The Trash](#the-trash));
Select stays last.

- Copy and the two Open entries need a file, which is fetched first into the app's cache
  and removed when Hoard quits. Copy copies what Hoard shows, never the original. A fetch that takes more than a second shows a toast that stays,
  "Getting “hands-ref-07.png”…" with "Cancel". Then Copy says "Copied to clipboard" in
  a toast; a fetch that failed says "Couldn't get the file".
- A folder tile's menu has Open alone. M3 adds [a collection's actions](#a-collections-menu) and [a tag's](#a-tags-menu) to it, and makes an
  item's act on the selection when it is opened on a selected tile
  ([The tile's menu and the keys while selecting](#the-tiles-menu-and-the-keys-while-selecting)).

Built (`grid/tile.rs`, `grid/view.rs`, `grid/tile_menu.rs`, `item_actions.rs`,
`originals.rs`): the menu is one `GtkPopoverMenu` per grid, a child of the grid view,
with no arrow, whose model is set to the item's or the folder's each time it opens; its
items are the actions of the group `tile`, which act on the tile it was opened for: the menu keeps that tile's id (`tile_menu::Target`), not its position, and Open and Details do nothing if another tile is at the position by then. While it is open the grid's key handler leaves every key but Escape to the menu, so typing in it does not start a search.
The secondary button opens it on press, a `GtkGestureLongPress` limited to touch on a
long press, and the grid's capture-phase key handler on Shift+F10 and the Menu key, at
the tile under the focus; the same handler takes Ctrl+C. Accelerators shown beside
the items are the menu items' `accel` attribute: the actions do not own the keys.
Seen under Weston (2026-12-15) opened from the keyboard path, at the tile, for an item
and for a folder, with the screenshots; a right-click and a long press were not driven
(there is no input injection), and neither were Shift+F10, the Menu key and Ctrl+C on a
tile. The last section holds the actions `tile.triage` and `tile.trash`, or
`tile.restore` in
the Trash; each opening makes the model with what is offered then. Delete and Ctrl+M do
the same
([In a grid](#in-a-grid)). The menu pops up a turn of the main loop after its model is
set: in the same turn the popover is given a height without its last row, and keeps it.
Seen 2026-12-23 with a right-click and with Shift+F10, under Weston and Xwayland.

- **The file** is fetched to `<user cache dir>/hoard/originals/<item id>/<file
  name>` (`originals.rs`): the file name is the viewer file's, made safe for a path (the
  part after the last separator; a name over 240 bytes is shortened in its stem and keeps
  its extension; with no usable name, the item's id plus the extension of the media type
  where it is known), streamed through the loader's client and runtime
  (`HttpClient::open`, never whole in memory) under a temporary name of its own
  (`.part-<n>`), the writes on a thread of their own and not a worker of the runtime,
  and renamed when the body is complete and has the file's size. A cancelled or failed fetch removes its partial
  file as its future is dropped or ends. The original of a converted item is fetched to
  `<item id>/original/<file name>`, apart from the shown file of the same name, and each
  is fetched and cancelled on its own (`originals::Which`). Each file is fetched once a
  session: a second Copy finds it, and a Copy asked while it is fetched shares that fetch. The
  `originals` directory is removed when Hoard quits and, in the first process only, when
  it starts (renamed aside at once and removed on a thread). Closing the window and
  quitting stop the fetches under way. An item of a tile is found through a viewer of
  that one item (`HoardCore::viewer`); the toast's second is counted from the moment the
  action was chosen, and Cancel works from then, while the item is read as well as while
  its file is fetched.
- **Open Original in Another App…** is in a tile's menu when the grid's item has an
  original (the grid's `has_original`, [server.md](server.md#grids)), and in the item
  menu when the item read has one, where its action is disabled and so hidden otherwise
  (`viewer.open-original`, `hidden-when`). It does what Open in Another App… does, with
  the original's file.
- **Copy** puts an image or an animation (its first frame) on the clipboard as a
  `GdkTexture`, decoded on `gio::spawn_blocking`, with a `GdkFileList` of the file; a
  file the decoder refuses, and every other kind, goes as the file list alone. Seen
  under Weston: the clipboard's formats for a PNG are the texture's (`image/png` and
  the others GDK writes), `text/uri-list` and the file-transfer portal's
  (`application/vnd.portal.filetransfer`, `application/vnd.portal.files`); for a
  broken PNG the file list's alone. Whether another app inside the Flatpak
  receives the file through that portal was not seen: it takes the installed Flatpak
  and a second app.
- **Open in Another App…** is a `gtk::FileLauncher` with `always-ask`. Seen under Weston
  with the host's xdg-desktop-portal in the session: the launch reached the OpenURI
  portal, whose GTK backend then logged "Unhandled parent window type" and "Failed to
  associate portal window with parent window", and its chooser window did not appear
  in a screenshot. What the chooser looks like was not seen. A refused or failed launch
  is logged and shows the toast "Couldn't open the file"; closing the chooser says nothing.
- **The toast** is an `AdwToast` with no timeout and "Cancel", added after one second
  of waiting (a GLib timeout) and dismissed when the wait ends; Cancel ends the read of
  the item and stops the fetch for everyone waiting on it and says nothing more. "Copied to clipboard" (only when the clipboard took the item) and "Couldn't
  get the file" are plain toasts. A Copy that a newer Copy replaced says and puts nothing. Seen under Weston: the slow fetch with the server
  stopped (SIGSTOP), its Cancel (driven through its handler) leaving no file and no
  further toast, "Copied to clipboard", and, with the server stopped for the core's 30 s,
  "Couldn't get the file".

### Scrolling

What a person can count on, with a wheel, a touchpad, the keyboard or the scrollbar:

- Scrolling is GTK's own, with nothing custom laid over it: a wheel moves by GTK's
  step, a touchpad scrolls kinetically, the overlay scrollbar can be dragged or clicked
  to jump.
- Wherever the grid lands, its tiles are there at once as empty wells and fill, the
  ones on screen first ([grid-states](mockups/gnome/grid-states.png) (2, 3)). Nothing
  waits for a thumbnail before it scrolls.
- Home and End reach the ends of a grid of any size at once.
- Changing tile size or resizing the window keeps the tile at the top of the view in
  view.
- There is no label beside the scrollbar in M2 saying where a long scroll has got to
  (owner, 2026-12-08).

Not measured on the built grid yet (issue #204); the wheel, the scrollbar and the
keyboard were ([gnome.md](gnome.md#grid-measured-on-the-owners-desktop)):

- Kinetic scrolling with a touchpad. GTK issues 5793 and 6344, about a grid view
  jumping during a kinetic scroll or a scrollbar drag, were still open on 2026-12-08,
  and no touchpad was at hand. If the grid jumps, what was measured goes to the owner
  before it is worked around.
- A display scaled above 100%, where the 512 px textures are used; a screen reader over a
  very large grid.

### View options

A `GtkPopover` from the header's button
([view-options](mockups/gnome/view-options.png)).

- **Sort** (1): one radio item for each order the place offers, as the core lists them
  ([interaction.md](interaction.md#a-grid)): the built-in fields in the data model's
  order (Title, Description, Artist and the rest, to Pages), then the library's custom
  fields in the library's order, then Random, with nothing left out or reordered
  (owner, 2026-12-11, as on Android; the mockup draws a shorter list), but a built-in
  field the library hides ([Fields](#fields)), which is listed only while the place
  is in its order. A regular collection adds "Collection
  Order" first and starts on it, and the Trash adds "Date Trashed" first and starts on
  it, newest first. The list scrolls inside the popover, at most 360 px
  high (owner and orchestrator, 2026-12-11).
- **Direction** (2): two radio items worded for the field: "Newest First" and "Oldest
  First" for a date, "A to Z" and "Z to A" for text, the source included (owner,
  2026-12-17), "Highest First" and "Lowest First" for a rating or another number,
  "Largest First" and "Smallest First" for a size, and "Descending" and "Ascending" for any other kind, a duration included
  (owner, 2026-12-11, as on Android; issue #221). A field chosen anew starts
  descending for a date, a number or a size, and ascending for the rest (orchestrator,
  2026-12-11). Collection Order has none. Random has one item in their place,
  "Shuffle Again", which shuffles with a new seed
  ([path-and-order](mockups/gnome/path-and-order.png) (2, 3)).
- At the top level of Tags, which has no items to order, and before a grid has its
  order, the popover shows Tile Size alone (owner, 2026-12-11).
- **Play Slideshow**, under 500 sp, where the header has no room for its button: a
  button across the top of the popover (M3, [Starting one](#starting-one)).
- **Tile Size** (3): four linked toggle buttons (`AdwToggleGroup`), each holding
  `view-grid-symbolic` drawn at a growing size (10, 14, 18 and 22 px), with the
  tooltips "Small", "Medium", "Large", "Extra Large".
  Ctrl+Plus and Ctrl+Minus step through them from anywhere in the library.
- The direction's items are listed descending first, but
  for text, which lists "A to Z" (ascending) first, as the words read. A change of tile
  size keeps the tile at the top of the view (the start of its row) in view. Further
  steps keep that same tile until the person scrolls, or the grid's search or width
  changes, so steps one way and back end where they began (#222). Observed under Weston
  on 2026-12-11 at 1200 × 760 with the sidebar shown: Small 7 columns, Medium 5, Large 4,
  Extra Large 3. Tile size is also the window's: a grid made by a folder tile, Back or Up
  takes it.
- The order belongs to the place and is the core's to remember. Tile size belongs to
  the app on this computer and is in its settings.
- Choosing an order reloads the grid from its top. The popover stays open until it is
  dismissed. An order that cannot be set, because it could not be kept, is logged to
  standard error and the radio stays on the order in force; there is no toast
  (orchestrator, 2026-12-11).

### New items

When another device changes what a grid shows and the grid is scrolled down, a pill
appears over the top of the grid ([collection](mockups/gnome/collection.png) (5)): a
suggested pill button in a `GtkOverlay`, labelled "New Items". A click
reloads the place and goes to its top. Scrolling back to the top while it shows
reloads the place quietly and the pill goes (owner, 2026-12-11). It leaves when the grid is reloaded or the place
is left. The rules for when it appears are in
[interaction.md](interaction.md#a-library-that-changes).

### States

Pictures: [grid-states](mockups/gnome/grid-states.png). Each page is an
`AdwStatusPage` in place of the grid; the header stays.

| State | Icon | Title | Body | Button |
|---|---|---|---|---|
| Counting takes over a second (more: 1) | `AdwSpinner` | | | |
| Loading (2, 3) | | Empty wells at the grid's full size | | |
| Empty library (1) | `image-symbolic` | Add Your First Files | Drop files or folders here, paste them, or choose them | Add Files… (owner, 2026-12-10) |
| Empty library, for a role that cannot add (more: 8) | `image-symbolic` | Nothing Here Yet | Nothing has been added to this library | |
| Empty Inbox (more: 4) | `inbox-symbolic` | Nothing in the Inbox | New items arrive here | |
| Empty collection (5) | `collection-symbolic` | Empty Collection | Drop files here, or add them, to put them in Hands | |
| Empty collection, for a role that cannot add | `collection-symbolic` | Empty Collection | None (owner, 2026-12-11) | |
| Empty smart collection (more: 5) | `folder-loupe-symbolic` | Empty Collection | Nothing matches this collection's search | |
| A tag nothing carries (more: 6) | `tag-symbolic` | No Items | Nothing is tagged sketch yet | |
| No tags at all (more: 7) | `tag-symbolic` | No Tags | Tags appear here once items have them | |
| Empty Trash ([trash-states](mockups/gnome/trash-states.png) (1)) | `user-trash-symbolic` | Trash Is Empty | Items moved to the Trash wait here until they are restored or deleted | |
| Search, no matches (4) | `system-search-symbolic` | No Results | Nothing in Anatomy matches this search; in the Trash (M3), "Nothing in the Trash matches this search" | Search Everywhere, when the search was scoped; none in the Trash |
| Could not load (more: 3) | `dialog-warning-symbolic` | Couldn't Load This Place | The reason in a sentence | Try Again, when trying again can help |
| The library stopped (6) | | [Starting](#starting) | | |

"More" is the second picture, [grid-states-more](mockups/gnome/grid-states-more.png).
A search everywhere with no matches says "Nothing in the library matches this search".

## Search

Pictures: [search](mockups/gnome/search.png),
[search-typing](mockups/gnome/search-typing.png),
[search-mistake](mockups/gnome/search-mistake.png),
[search-narrow](mockups/gnome/search-narrow.png).

### The entry

- **Custom:** a `GtkEntry` with `system-search-symbolic` at its start, the placeholder
  "Search", and a clear button at its end while it holds text (`edit-clear-symbolic`,
  tooltip "Clear"; hidden but keeping its room while the entry is empty, so that the
  entry does not widen at the first character). `GtkSearchEntry` is not
  used: marking a mistake needs Pango attributes on the text, which `GtkEntry` takes.
  The app does itself what `GtkSearchEntry` would have done: the pause before
  searching, Escape, and taking keys typed in the grid.
- Ctrl+F, or a printable key typed while the grid has focus, puts the cursor in it; the
  key typed is entered. Ctrl+F with a search already shown selects its text.
  While a page stands in the grid's place (No Results, an empty place, one that could not
  load), such a key does so wherever the focus is in the window, except in a text field, a
  menu, a dialog or the viewer.
  A key typed with a search shown leaves its scope as it is; Ctrl+F and Shift+Ctrl+F set it.
- The grid follows the text 150 ms after the last key
  ([search-typing](mockups/gnome/search-typing.png) (3)), and at once on Enter.
- Escape, in order: closes the suggestions if they are open; otherwise ends the search,
  empties the entry and returns to the place with focus in the grid. The clear button
  ends the search and leaves the cursor in the entry.
- Enter searches and moves focus to the grid, completing the suggestion chosen first
  when they are open ([below](#suggestions)). Down, with no suggestions open, moves
  focus to the grid as well.

### Scope

An `AdwToggleGroup` of two ([search](mockups/gnome/search.png) (2)): the name of the
place the search started in, cut with an ellipsis beyond 160 sp, and "Everywhere". It
is shown while a search that started inside a place is on screen: from the first
character typed until the entry is emptied or Escape ends the search. A search started
in All, or at the top level of Tags, looks everywhere and has no switch. Ctrl+F puts
the cursor in the entry and turns a search to the place; Shift+Ctrl+F does the same
and turns it to everywhere, so that with nothing typed yet the switch appears already
on "Everywhere" at the first character. Where it sits at each width
is in [the table above](#what-changes-with-width). Over 700 sp the switch is outside the
title: it fades in at the header's start (a `GtkRevealer`, 200 ms) and the entry stays
centred on the header, moving only when the header has no room for both (owner,
2026-12-12, after trying the switch's room kept beside the entry, which left the entry
off centre, and the switch sliding in beside it, which moved the entry).

### As built

How the search is made:

- The error underline is a `PangoAttrList` with one error underline, set on the entry's
  `attributes` property over the wrong span (`GtkSearchEntry` was not tried).
- The header's title widget is a box holding the entry. Over 700 sp the box is centred
  and the entry's natural width is 44 characters (about 440 sp, growing with Large
  Text); below, the box fills the header and the entry takes the room (2026-12-12; an
  `AdwClamp` left room around the entry).
- The entry in a `GtkSearchBar` is not connected with `connect_entry`, so that the bar
  never takes Escape from the app; the app opens and closes the bar itself.
- A key typed in the grid with a search shown leaves its scope as it is.

### Suggestions

A `GtkPopover` that does not take focus (`autohide` off), without an arrow, whose
parent is the entry ([search-typing](mockups/gnome/search-typing.png) (2)).

- **It hangs from the entry**: its start edge is the entry's start edge and its width
  is the entry's width, at every window size (4). It is positioned by the entry, never
  by the window, so it cannot drift from it.
- It lists what completes the word at the cursor, at most eight rows, under the
  headings "Tags" and "Fields" when both are present. A row has an icon
  (`tag-symbolic`, or none for a field), the completion with the typed part in bold, a
  dimmed second part (a tag's parent as "in anatomy"; "also called sketchbook" when an
  alias matched) and, at its end, how many items carry the tag.
- A last, dimmed row says "Tab completes, Enter completes and searches".
- Up and Down move through the rows from the entry, which keeps the cursor; the row
  chosen is highlighted as hovering one is. The first row is chosen as soon as the list
  shows, and Up and Down go round (owner, 2026-12-22). Tab or a
  click completes the word and adds a space, or uses the one that follows; a search key,
  such as `rating:`, gets none, since its value must touch the colon. With no
  suggestions open, Tab moves focus as it does anywhere.
- Enter completes the row chosen as Tab does, then searches and moves focus to the grid
  (owner, 2026-12-23). A search key completed this way keeps the cursor in the entry,
  since its value comes next. To search for exactly what is typed, Escape closes the
  list first.
- It closes when there is nothing to suggest, on Escape, and when the entry loses
  focus. While it is open it covers the line above the results, a mistake's reason
  there ([below](#a-mistake)) included.

How the suggestions are made (seen under headless Weston at 1200, 760, 640 and 400 px,
2026-12-22):

- The popover's child is the list, a separator and the hint. The headings are the list's
  row headers, so that a row's index is its suggestion's.
- Its width is the entry's whole width, padding included. It follows the entry: when the
  entry moves or changes width with the popover open, or had no width yet as the rows
  showed (a search bar still opening), it is placed again after the next frame. It
  closes when the window crosses 700 or 500 sp, where the entry changes its place.
- A name, parent or alias too long for that width is cut with an ellipsis; the count
  stays whole.
- The rows shown stay until the answer for the newer text replaces them. Tab pressed
  meanwhile does nothing and is still taken; Enter searches for the text as it stands.
- Moving the cursor with it open asks again; it never opens it.

### The line above the results

The row above the grid ([search](mockups/gnome/search.png) (4, 5)):

- At its start, "38 results" in bold, then, over 700 sp, dimmed "in Reference ›
  Anatomy" (a tag's path leaves out the Tags root: "in anatomy › sketch", owner, 2026-12-11) for a scoped search or "everywhere" for one widened from a place; under
  700 sp the scope switch beside the line says it. A search started in All, or at the
  top level of Tags, says only the count. "1 result" for one.
- At its end, dimmed, the direction of the order in force, in the view options' words
  but in sentence capitalisation, as body text: "Newest first", "A to Z", "Random".
- While the first result of a new search is counted, the line keeps what it said.

### A mistake

([search-mistake](mockups/gnome/search-mistake.png))

- The wrong span is underlined in the entry with Pango's error underline (1).
- The line above the grid gives the reason in place of the count (2):
  `dialog-warning-symbolic` and the reason in the error colour, then dimmed
  "· showing the last results". The reason is put into words from the typed reason the
  parser or the server gives ([interaction.md](interaction.md#a-grid)):
  a short phrase naming what is wrong, such as "Invalid value" for a value its field
  does not take (owner, 2026-12-11) or "No field is called “raiting”".
- The grid keeps the last good result, dimmed, and still opens items (3).
- An unfinished query is waited for: the grid dims and keeps the last result, and
  nothing is underlined or said.

### Suggested values

Designed by `design-gnome-search-building` on 2026-12-28 (issue #101), with the three
sections after it, and **not built**. Pictures:
[search-values](mockups/gnome/search-values.png),
[search-save](mockups/gnome/search-save.png) and
[search-trash](mockups/gnome/search-trash.png).

([search-values](mockups/gnome/search-values.png)) After a key and its colon,
[the suggestions](#suggestions) list the values that key takes, where the library
knows them all
([search-and-viewing.md](search-and-viewing.md#values-that-are-suggested)):

| After | The heading | A row |
|---|---|---|
| `is:` | "Is" | `inbox`, `sensitive`, `untagged`, each with a dimmed gloss: "in the Inbox", "marked sensitive", "with no tags" (1) |
| `kind:` | "Kind" | Each kind, with its icon |
| A yes/no field | The field's name | `yes`, `no` |
| A single-choice field | The field's name | Each choice, in the order the choices were given (2) |
| `added_by:`, `changed_by:` | "Users" | The name of each user who has added or changed an item |
| `in:` | "Collections" | `collection-symbolic` and a regular collection's name, with the collections above it dimmed after it ("in Reference", "in Reference › Anatomy"), the typed part in bold wherever in the path it matched (3) |

- The list shows as soon as the colon is typed or completed, and narrows as the value
  is typed, the typed part in bold as in a tag's row. A row shows the value as it
  will be written, quoted when it needs it ("In progress" with its quotes; a value
  holding a comma or `..` too, which would otherwise read as a list or a range). At most
  eight rows; a row has no count.
- **Tab, a click and Enter** complete as for a tag: the value is written, quoted when
  it needs it, with a space after it. For `in:` the whole path is written
  (`in:Reference/Anatomy`).
- **An exact match comes first**, so Enter on a whole value typed never writes a
  longer one.
- **In a list** (`kind:image,`) the value after the comma is completed, and values
  the list already holds are left out, as are values that need quotes, which a list
  cannot hold.
- **For `in:`** what is typed is matched as a path once it holds a `/`: the levels
  before the last one as they are, the last by its start.
- **Nothing is suggested** for a date, a number, a size, a duration or text, nor
  after a comparison: the list closes when such a key is completed, as it does today.
- The last, dimmed row keeps its hint.

### Saving a search

([search-save](mockups/gnome/search-save.png) (1 to 3)) A search is saved as a
collection from the line above its results
([decision 0155](../decisions/0155-a-search-is-saved-from-the-row-above-its-results.md)).

- **Save as Collection…** (1) is a flat `GtkButton` at the end of
  [the line above the results](#the-line-above-the-results), before the order: its
  label at 700 sp and wider, `document-save-symbolic` with the tooltip "Save as
  Collection…" below. It is there for someone who may make collections, in every
  search but the Trash's and one that is [changing a saved
  search](#changing-a-saved-search). It is unavailable while the query has a mistake
  or is unfinished.
- **The dialog** (2) is an `AdwDialog`, 420 sp wide, a sheet from the bottom in a
  narrow window, titled "Save Search", with "Cancel" and a suggested "Save" in its
  header:

  | Part | Is |
  |---|---|
  | Name | An `AdwEntryRow`, "Name", empty and focused. Save is unavailable while it is empty or only spaces |
  | Inside | An `AdwActionRow`, "Inside", its value "Top Level" or a collection's path, with `go-next-symbolic`: it pushes [the chooser's](#the-chooser) search and list as a page of the dialog, with "Top Level" as its first row and without "New Collection…". It starts at the top level |
  | Kind | Two rows with a radio button each ([decision 0159](../decisions/0159-a-search-is-saved-as-either-kind-of-collection.md)): "Keeps Updating", "Always shows what this search finds", chosen at first; and "These Results Only", "The 38 items found now", for someone who may also edit items |
  | What is saved | An `AdwPreferencesGroup`, "This Search": the query in the `monospace` style, selectable and wrapped (3), and under it, dimmed, the order: "Newest first". With "These Results Only" it says "38 items, in this order" in their place |

- **Keeps Updating makes a smart collection**, whose query holds the scope
  ([interaction.md](interaction.md#search)): a search of the whole library is saved
  as typed, and one widened to everywhere likewise; one scoped to a place has that
  place written into it, which the group shows before anything is saved:

  | Scoped to | Saved as |
  |---|---|
  | A regular collection | `in:Reference/Anatomy (typed)` |
  | A tag | `sketch (typed)`, the tag's name quoted when it needs it |
  | The Inbox | `is:inbox (typed)` |
  | A smart collection | `(its saved search) (typed)` |

  The parentheses are left out where the typed query needs none.
- **Its order** is the order the results are in. Random is not saved
  ([decision 0160](../decisions/0160-a-random-order-is-not-saved.md)): the collection
  is then saved newest first, and the group says "Newest first (Random is not
  saved)".
- **These Results Only makes a regular collection** and files into it every item the
  search finds now, in the order shown, a random one too. It is one collection made
  and one change of the items ([core.md](core.md#search-m3)); when the second fails
  the collection is there and empty, and a toast says "“Sketches” was made, but the
  results couldn't be added", with Try Again.
- **While it saves**, Save shows an `AdwSpinner` and the rows take no change. Closing
  the dialog meanwhile does not stop it, as
  [New Collection](#making-a-collection) has it.
- **Saved**, the app shows the new collection, as a visit; the search stays one step
  Back. The sidebar gains its row when it is at the top level.
- **Refused**, under the row concerned, which takes the `error` style: a name a
  sibling has, in [Rename's words](#rename-move-to-and-delete) ("“Reference” already
  has a collection called “Sketches”", "There is already a collection called
  “Sketches”"); a name that cannot be one, as New Collection says it; under Inside,
  "This collection no longer exists", with the row back at "Top Level". For a role
  that no longer allows it the dialog closes and the toast is "You can no longer make
  collections in this library". Any other failure says "Couldn't save the search" in
  an `AdwBanner` at the dialog's top, with Try Again.
- Searching inside a smart collection stays as M2 built it
  ([decision 0157](../decisions/0157-in-names-regular-collections-only.md)).

### Changing a saved search

([search-save](mockups/gnome/search-save.png) (4, 5)) A smart collection's query and
order are changed in the search entry, with the results following
([decision 0158](../decisions/0158-a-saved-search-is-changed-in-the-search-entry.md)).

- **Edit Search…** is in [a smart collection's menu](#a-collections-menu), after
  Rename…, in all three places, for someone who may arrange collections. The
  "Couldn't Load This Place" [state](#states) of a smart collection whose saved
  search no longer runs (a tag it names was deleted, say) gains it as a pill button,
  beside Try Again.
- **It starts a search of the whole library**, as a new visit from wherever it was
  begun, with the saved query in the entry, the cursor at its end, and the saved
  order in force. There is no scope switch. The results follow the text as in any
  search, with suggestions and a mistake marked as anywhere. A saved query that is
  wrong already shows its mistake over an empty grid: there is no last result to
  keep.
- **The line above the results** (4) says, at its start, "Editing “Favourites”" in
  bold, then the count, dimmed ("38 results"); at its end "Cancel", a flat button,
  and "Save", in the `suggested-action` style (5), in the order's place: the order
  is not said here. Under 500 sp the count is left out.
- **Save** is unavailable while the query is empty, has a mistake, is unfinished, or
  neither it nor the order differs from what was saved when the edit began. It saves
  both and shows the collection in the edit's place in Back: Back from the collection
  does not return to the edit. The order this device kept for that collection is
  forgotten, so the saved one shows.
- **An order chosen in [View options](#view-options)** while editing is part of the
  change, and is saved with it; Random can be looked at and is not saved, nor does
  choosing it make Save available.
- **Emptying the entry**, by hand or with its clear button, keeps the edit, with Save
  unavailable and the grid dimmed, waiting.
- **Cancel and Escape** (once the suggestions are closed) end the edit and go back to
  where it was begun; the edit is not left in Forward. When something had been
  changed a toast says "Changes to “Favourites” discarded", with "Keep Editing", for
  five seconds, which shows the edit again as it was left, as a new visit, wherever
  the app then is.
- **Going elsewhere** (the sidebar, a result opened, Back) leaves the edit where it
  is in Back, with its text and order, as any search is left. Two edits of one
  collection can be in Back; each saves what it holds.
- **Another device** that changes the saved search meanwhile is not shown: Save
  writes over it. One that deletes the collection ends nothing until Save, which
  says "This collection no longer exists" and ends the edit.
- Failures are toasts: "Couldn't save the search", with Try Again; and "You can no
  longer arrange collections in this library".
- **Reopened**, the app shows the collection, not an edit: an edit is not kept as
  the last place shown.
- **What others see.** Saved, the collection's grid reloads on every device showing
  it, as when a collection changes.

### Searching the Trash

([search-trash](mockups/gnome/search-trash.png)) The Trash is searched as a place
([decision 0156](../decisions/0156-the-trash-is-searched-as-a-place.md)), by anyone
who sees it.

- **The header has the search entry** in the Trash as everywhere (1), and under
  500 sp the search button; Ctrl+F and typing in the grid begin a search. It looks in
  the Trash alone: there is no scope switch, and Shift+Ctrl+F does what Ctrl+F does.
- **The query is any query.** Nothing in the language says "trashed": a search
  anywhere else never finds a trashed item, and this one finds nothing else.
- **The line above the results** (2) takes the place of the Trash's own row: "12
  results in the Trash" at its start, at every width, since no switch says where;
  and the order at its end ("Newest first", which for Date Trashed is the most
  recently trashed). Empty Trash is not offered during a search, and neither is Save
  as Collection….
- **The order** starts most recently trashed first, and
  [View options](#view-options) lists Date Trashed first, as in the Trash.
- **The results are the Trash's tiles** (3): they open in
  [its viewer](#the-trashs-viewer), and selecting offers Restore and, for an admin,
  Delete Permanently…, over the results, everything in them included.
- **While items are deleted for good**, by this window or another device, the
  progress the Trash's row shows ("Deleting… 500 of 2140") is at the end of the line
  above the results, in the order's place, and the results follow as the Trash's
  grid does.
- **No results** is the status page of any search: "No Results", "Nothing in the
  Trash matches this search", with no button.
- Escape ends the search and shows the Trash as it was. Reopened, the app shows the
  Trash, not the search.

### Search in a narrow window

([search-narrow](mockups/gnome/search-narrow.png))

- **500 to 700 sp:** the entry stays in the header, as wide as there is room. The scope
  switch is at the start of the line above the grid, with the count and the order at
  its end (1).
- **Under 500 sp:** the header's search button, Ctrl+F or typing in the grid opens a
  `GtkSearchBar` under the header (2), holding the entry at the window's width (3)
  and, under it, the scope switch (4). The entry and the switch are one widget each,
  moved between the header, the line above the grid and the bar as the window crosses
  a breakpoint, so text, cursor and results carry over (2026-12-11), and the focus in
  the entry too (#310), for which the app, not the breakpoint, changes the header's
  title. The button stays pressed while the bar is open.
  Escape, or the button, ends the search and closes the bar. Suggestions hang from the
  entry there too (5).

### History

A search is an entry in back and forward like a place: Alt+Left from a search returns
to where it started, and Alt+Right brings the search back with its query, scope and
scroll position. The first character typed is the visit: the search has a grid of its
own, so the place behind it is kept as it was, and the place's page stays on screen
until the search's grid has answered. Typing on changes that one entry. Escape, the
clear button and emptying the entry go back, which leaves the search in forward
(owner, 2026-12-11).

## The viewer

Pictures: [viewer-image](mockups/gnome/viewer-image.png),
[viewer-video](mockups/gnome/viewer-video.png),
[viewer-audio](mockups/gnome/viewer-audio.png),
[viewer-details](mockups/gnome/viewer-details.png),
[viewer-narrow](mockups/gnome/viewer-narrow.png),
[viewer-menus](mockups/gnome/viewer-menus.png),
[viewer-states](mockups/gnome/viewer-states.png),
[viewer-more](mockups/gnome/viewer-more.png).

The second page of the window's `AdwNavigationView`. Its tree, in a wide window:

- an `AdwOverlaySplitView` with its sidebar at the end, for the
  [details](#details);
- its content, an `AdwToolbarView` whose content runs under its header bar
  (`extend-content-to-top-edge`): the [header](#header) is its top bar, and its content
  is a `GtkOverlay` of the media with the [controls](#controls-over-the-media) over it;
- its sidebar, an `AdwToolbarView` with a header bar of its own titled "Details", which
  carries the window controls while the pane is open, since it is then at the window's
  end.

Only the media's side hides anything: the details pane and its header are always
shown while open, fullscreen included.

Built (`crates/hoard-gnome/src/viewer/`): the page is an `AdwNavigationPage` (tag
`viewer`) pushed over the library page of the window's `AdwNavigationView`. Its child is
an `AdwBreakpointBin` (360 × 294 minimum) around an `AdwMultiLayoutView` with two layouts
that share two slots, `media` (the `AdwToolbarView` above) and `details` (the pane):
`wide`, the `AdwOverlaySplitView` described here, and `narrow`, an `AdwBottomSheet`
([below](#the-viewer-in-a-narrow-window)). The bin's breakpoint (`max-width: 700sp`) was
used rather than the window's, which cannot reach a page made later; its
`current-breakpoint` chooses the layout. A page can be pushed over a page that holds an
`AdwOverlaySplitView`: it covers the sidebar too (seen under Weston, 2026-12-13). The
rules that need no GTK are tested files of their own: `zoom.rs`, `chrome.rs`, `shown.rs`
and `details.rs`; `details_pane.rs` is the pane's widget.

- **It is always dark**, on a light desktop too, the details with it (owner,
  2026-12-08). libadwaita has no dark style for one page, so the viewer page carries
  the app's own dark colours in CSS, and the controls over the media use the `osd`
  style. The library keeps the desktop's style. The page's class `hoard-viewer` sets
  libadwaita's colour variables (`--window-bg-color`, `--headerbar-bg-color`,
  `--popover-bg-color` and the rest) to the dark palette in `resources/style.css`;
  everything under the page resolves its colours from them, so the page, its header
  and its status pages are dark on a light desktop (seen under Weston with the
  desktop's style light, 2026-12-13). Popovers are children of their button in the CSS
  tree and inherit the variables (seen under Weston with the control bar's menus,
  2026-12-15). Inside the `osd` control bar they also take the bar's translucent
  background, so the page's CSS gives a popover there the popover colours again; a
  tooltip is a window of its own and may follow the system's style. The details pane and the bottom sheet are dark on a light
  desktop (seen under Weston with the desktop's style light, 2026-12-13), but they get
  their colours from the class `hoard-details` on the pane itself (`#242424`), and the
  page's sidebar variables as well: the split view's sidebar was light until the page set
  them, and the sheet's body took the page's own colour until the pane set its own. The
  pane's header takes the same colour and has no gradient; only the media's header has
  one.
- Opening shows the grid's thumbnail at once, enlarged, and the file replaces it
  ([viewer-states](mockups/gnome/viewer-states.png) (1)).
- An animation plays by itself from when it is opened until it is left, over and over, at
  whatever zoom it is given ([gnome.md](gnome.md#images)). Space or a click pauses it on the
  frame it shows and resumes it; there is no button and no bar. While it is paused a play
  glyph lies over its middle (`media-playback-start-symbolic`, 32 px, in a round `osd` of
  64 px), which takes no pointer: a click goes to the picture. With the desktop's Reduced
  Motion on, it opens paused on its first frame (owner, 2026-12-29).
  Tiles in the grid stay still, and Copy takes the first frame.

### Header

An `AdwHeaderBar` over the top of the media
([viewer-image](mockups/gnome/viewer-image.png) (1 to 4)):

| Part | Widget | Icon, tooltip |
|---|---|---|
| Back | A button of the page's own (the header bar's `show-back-button` is off), because the navigation view's hides itself while the page's `can-pop` is off | `go-previous-symbolic`, "Back" |
| Title | `AdwWindowTitle` | The item's title, or its file name; under it "12 of 1204" (digits ungrouped, as the grid's count is). An item opened by itself (Show on an upload) has no second line |
| Mark as Triaged, for someone who may triage, while the item is in the Inbox and not in the Trash | Button | `object-select-symbolic`, "Mark as Triaged" ([item-actions](mockups/gnome/item-actions.png) (5)) |
| Move to Trash, for someone who may triage, while the item is not in the Trash | Button | `user-trash-symbolic`, "Move to Trash" (6) |
| Restore, for someone who may triage, in the [Trash's viewer](#the-trashs-viewer), while the item is in the Trash | Button with the label "Restore" and no icon | ([trash-viewer](mockups/gnome/trash-viewer.png) (1)) |
| Sensitive, for someone who sees sensitive items, on a sensitive item | `GtkImage`, not a button, after Back | `view-conceal-symbolic`, "Sensitive" ([selection-sensitive](mockups/gnome/selection-sensitive.png) (3)) |
| Details | `GtkToggleButton` | `sidebar-show-right-symbolic`, "Details" |
| Item menu | `GtkMenuButton` | `view-more-symbolic`, "Item Menu" |
| Window controls | The header bar's own; in the details pane's header while that is open beside the media | |

### Controls over the media

- **Previous and next:** two round `osd` buttons at the middle of the start and end
  edges, `go-previous-symbolic` "Previous" and `go-next-symbolic` "Next"
  ([viewer-image](mockups/gnome/viewer-image.png) (5)). The one that has nowhere to go
  is absent.
- **A picture** has an `osd` box at the bottom end (6): `zoom-out-symbolic` "Zoom Out",
  the zoom level as a button that fits the picture to the window again, tooltip "Best
  Fit", `zoom-in-symbolic` "Zoom In", and `view-fullscreen-symbolic` "Fullscreen"
  (`view-restore-symbolic` "Leave Fullscreen" while fullscreen).
- **A video or a sound** has an `osd` bar at the bottom, centred, 680 sp wide at most
  ([viewer-video](mockups/gnome/viewer-video.png) (1 to 4)):

| Part | Widget | Icon, tooltip |
|---|---|---|
| Play or pause | Button | `media-playback-start-symbolic` "Play", `media-playback-pause-symbolic` "Pause" |
| Time played | Label | |
| Seek | `GtkScale` | |
| Length | Label | |
| Volume | `GtkMenuButton` with a popover: a mute toggle (`audio-volume-muted-symbolic`, "Mute") and a `GtkScale`, drawn in [viewer-more](mockups/gnome/viewer-more.png) (3) | `audio-volume-high-symbolic`, `-medium-`, `-low-` or `-muted-` by level; "Volume" |
| Subtitles, when the item has any | `GtkMenuButton` with a menu: Off, then each track by its language or name, drawn in [viewer-more](mockups/gnome/viewer-more.png) (4) | `media-view-subtitles-symbolic`, "Subtitles" |
| Playback menu | `GtkMenuButton` | `emblem-system-symbolic`, "Playback Options" |
| Fullscreen | Button | As for a picture |

Built (`viewer/controls.rs`): the bar is a `GtkBox` in an `AdwClamp` of 680 sp at the
bottom of the overlay, with the classes `osd` and `toolbar`. The seek scale seeks on
`change-value`, so a drag seeks as it goes; the player's position updates do not move
it while a seek is in flight. The volume popover is a `GtkPopover` of the mute toggle and a
scale from 0 to 1; its icon is high, medium or low by thirds of the scale, and muted
when muted or at 0 (`playback::volume_icon`). The volume is kept for the session, not
written down: the next item plays at it. Subtitles and the playback menu are
`gio::Menu`s whose items are the stateful actions `player.subtitles` (-1 for Off),
`player.speed` (an index into the speeds), `player.audio-track` and `player.repeat`. The
menu buttons open upwards, since the bar is at the window's bottom. The times are
"0:07" and "1:02:03" (`playback::time_text`) in tabular figures. The total is the
library's measured length of the file, as on its tile, and the player's where the
library has none; the time played never reads more than it (`playback::shown_times`).
The seek scale runs to the player's own length, which also bounds playing. A track is
named by its language as GStreamer reports it, or "Track 2" when it has none.
- **Hiding:** the header and the controls over the media fade out after three seconds
  without the pointer moving, and any pointer movement or key brings them back. While
  a video plays, the pointer hides with them. The header and the controls
  fade through an opacity class and stop taking the pointer while faded. (The toolbar
  view's `reveal-top-bars` slides the bar away instead of fading it, which is why it is
  not used: read from libadwaita 1.10's source, 2026-12-13.) The rule is `chrome.rs`
  and its timer a GLib timeout. They hide only over a picture and over a video while
  it plays (`shown::hides_chrome`, which takes whether it plays); on a state page
  and a sound they stay shown, as they do over any page while the
  pointer or the focus is on a control. Clicking a button does not give it the
  keyboard focus that holds them (`focus-on-click` is off); reaching one by Tab does.
  They stay while the pointer is over one of them, while a menu is open and while
  keyboard focus is on one of them. A video's stay while it is paused; a picture has no
  such state, so its always hide after the three seconds. The hidden pointer is the
  `none` cursor on the media's toolbar view.
- **A control a press reveals waits for the pointer.** A control that was faded when a
  press landed on the media takes no pointer until the desktop's double-click time
  (`gtk-double-click-time`) has passed since that press (a further press within that time
  does not start it anew, `chrome::revealed_by`), so that the second press of a
  double-click reaches the media, where a control would otherwise have just appeared.
  A video's first press pauses it, which shows the controls, and the same holds there.
  Pointer movement within the time does not end the wait, since a double-click jitters
  (`chrome::takes_pointer`).
- A sound shows `audio-x-generic-symbolic` on a tinted square (240 px, `#8f7ab3`, the
  class `hoard-viewer-sound-art`), with its title and description under it
  ([viewer-audio](mockups/gnome/viewer-audio.png) (1)). A sound with a cover shows it in
  the square's place, whole, its longer side 240 px (a small one enlarged), with its
  corners rounded by 12 px (`hoard-viewer-sound-cover`, `shown::cover_size`;
  [Attachments](#attachments)). The square stays for a sound without one, while the cover
  loads, and when it cannot be fetched or decoded, which is only logged. The cover is
  fetched once each time the item is shown, as a picture's file is. Its header and
  controls do not hide.
- A wait for the file or the stream of more than a second shows an `AdwSpinner` over
  the media ([viewer-states](mockups/gnome/viewer-states.png) (1)). For a video or a
  sound that is until the player first plays, and while it buffers after a seek;
  the grid's thumbnail shows, fitted, until the first frame (seen under Weston with the
  server stopped mid-seek, 2026-12-15). A window that is hidden starts no spinner and drops
  the one it was about to show.

### The two menus

([viewer-menus](mockups/gnome/viewer-menus.png))

- **Playback menu:** "Speed" with 0.5×, 0.75×, Normal, 1.25×, 1.5×, 2× (1), for this
  item only; "Audio Track" when the file has more than one (2); "Repeat" (3), off in a
  new install and remembered. With Repeat off a video or a sound stops at its end, on
  its last frame, and Space plays it again from the start. A seek after the end leaves
  it paused at the new place. Built: the speed is Normal
  again on each item; Repeat is the settings file's `playback` / `repeat`
  ([gnome.md](gnome.md#settings)); subtitles start Off on each item, as their menu
  says, until a track is chosen. Seen under Weston (2026-12-15): speed, both audio
  tracks and a subtitle track switched, and Repeat on and off.
- **Item menu** (4): Copy (Ctrl+C), Open in Another App…, Open Original in Another App…
  for an item that has an original, Fullscreen (F11), which reads
  Leave Fullscreen while fullscreen. M3 puts Play Slideshow (F5) above Fullscreen
  ([Starting one](#starting-one)). Copy and the two Open entries are the
  [tile's](#the-tiles-menu). For someone who may triage a last section follows
  ([item-actions](mockups/gnome/item-actions.png) (7)): Mark as Triaged (Ctrl+M) while
  the item is in the Inbox, and Move to Trash (Delete); for an item in the Trash it
  holds Restore and, for an admin, Delete Permanently… (Delete) instead
  ([An item's state](#an-items-state), [The Trash](#the-trash)). Mark as
  Sensitive, or Mark as Not Sensitive, stands between the first two
  ([Marking sensitive](#marking-sensitive)). Built: a `GtkMenuButton` in the header, packed after the
  details button's place so it sits between it and the window controls, with the
  actions of the group `viewer` on the page; Copy and Open in Another App… are off
  until the item is ready and has its file, and act on the item shown, whose file is
  fetched as the tile's is. Ctrl+C copies the item shown, except with the focus in the
  details, where it is left to what is there. While the item menu is open its keys are
  the menu's, as the control bar's are (`playback::left_to_menu`), and Escape closes
  it first. The menu holds the header and the controls shown, as an open control-bar
  menu does. Seen under Weston (2026-12-15): the menu, and Leave Fullscreen in it
  while fullscreen.

### Pointer and keys

The keys are [interaction.md](interaction.md#viewing)'s. What this file adds:

| Do this | With |
|---|---|
| Play or pause | A click on a video or an animation, or Space. On a video the click acts on the press; on an animation on the release, and a press does not count that became a drag (it moved past GTK's drag threshold, even if it came back) or a pinch, or that began before the animation showed. A double-click is fullscreen; its two clicks pause and play again, which leaves playback as it was (an animation that was paused may show a later frame) |
| Fullscreen | A double-click on the media, whether a picture, a video or a sound ([decision 0068](../decisions/0068-a-double-click-in-the-viewer-is-fullscreen.md)) |
| Previous, next | The scroll wheel over the media, while Preferences' Scroll Wheel is Previous and Next: down is next, up is previous |
| Zoom a picture | The wheel with Ctrl, or a pinch, at the pointer; the wheel alone while Scroll Wheel is Zoom; Ctrl+1 shows it at 100 % about the pointer (on a layout where the digits want Shift, such as AZERTY, Ctrl with the main row's 0 and 1 keys alone is Best Fit and Full Size too, going by what the key gives with Shift in the layout in use and at no other level: `zoom::level_key`; a key that gives `+` without Shift, as Czech's and Slovak's 1 key does, stays Zoom In). Zoomed in, a drag (once past GTK's drag threshold), a touch drag or a two-finger scroll pans, and the back gesture is withheld until the picture fits again |
| Back to the grid | The mouse's back button, and a sideways swipe on a touchpad or touch screen (the navigation view's own back gesture), as well as Escape, Alt+Left and the header's button |
| Copy | Ctrl+C |
| Move to Trash; in the Trash's viewer, for an admin, Delete Permanently… | Delete, with the focus on the media or the header; in the details it is the row's own key |
| Mark as Triaged | Ctrl+M, with the focus anywhere on the page, the details included |

- **F9** opens and closes the details, in either layout, with the focus anywhere on the
  page. The keys that step or zoom are the media's: with the focus inside the details
  they are left to what is there (selecting text); Escape, F9 and F11 work everywhere on
  the page. Page Up and Page Down are the exception: they step from inside the
  details too, whichever form the details have
  ([From item to item](#from-item-to-item)).
- **Escape**, in order: closes an open menu; leaves fullscreen; closes the details when
  they are a sheet; otherwise goes back to the grid. Where the details take edits there
  are two more steps after the first ([Keys in the details](#keys-in-the-details)).
  The viewer handles Escape itself
  for that reason, in a key controller in the capture phase on the page, and it works
  with the navigation view's `pop-on-escape` left on: libadwaita 1.10 binds Escape on
  the navigation view as a class shortcut, which runs in the bubble phase after the
  page's capture handler has stopped the key (read from its source, 2026-12-13; only
  the handler itself was driven under Weston). The sheet's step is built and was driven
  under Weston (2026-12-13). The control bar's menus close on Escape themselves, and
  the page's handler closes one that is open before anything else.
- **A video's or a sound's keys** (`playback::play_key`): Space plays or pauses, Left
  and Right seek ten seconds, Up and Down move the volume a tenth, M mutes, F is
  fullscreen (also M and F as capitals, from Caps Lock; Shift+M and Shift+F do
  nothing). Page Up, Page Down, Home and End still step. While one of the bar's menus
  is open, every key but Escape, F9 and F11 is the menu's (`playback::left_to_menu`;
  driven under Weston, 2026-12-15). A click on a video plays or pauses it; the
  second press of a double-click plays or pauses it again and goes fullscreen.
- **The back gesture while zoomed** is withheld by the page's `can-pop`, which is off
  only while the picture is what is shown and it is zoomed in, and on again once it fits
  or another page is shown (`shown::can_pop`). libadwaita then also hides
  its own back button, ignores Alt+Left on the navigation view and claims the swipe;
  the page's own back button, Escape, the mouse's back button and the window's
  Alt+Left still go back, because they pop the navigation view themselves.
- A picture never zooms out past fitting the window, and stops at 2,000%. Moving to
  another item starts it fitted.
- A sideways swipe does not step through items in M2: it is the navigation view's own
  gesture for going back. Previous and next are the side buttons, the keys and, by
  default, the scroll wheel.
- **The scroll wheel** over the media does what Preferences' Scroll Wheel says
  ([decision 0067](../decisions/0067-the-gnome-viewers-wheel-steps-through-items-by-default.md)).
  In either mode Ctrl with the wheel zooms a picture at the pointer, and a two-finger
  scroll pans a picture zoomed in.
  - **Previous and Next**, the default: on a picture that fits, a video or a
    sound, one notch of a wheel is one item, down next and up previous, a
    high-resolution wheel's fractions of a notch adding up to one. A touchpad's
    two-finger scroll steps one item for each deliberate distance it covers
    (`viewer::wheel`), the distance counted again from nothing after each step, when
    the scroll turns back, when the fingers lift and when another item is shown. A
    picture zoomed in pans with the wheel instead, and does not step. A scroll more
    sideways than up or down does not step.
  - **Zoom:** the wheel alone zooms a picture at the pointer, fitted or zoomed in, as
    Ctrl with the wheel does; a wheel tilted sideways pans a picture zoomed in. A
    two-finger scroll on a picture that fits does nothing, and on a video or a sound
    the wheel does nothing.
  - The wheel over the details, the header, the side buttons, the zoom buttons and the
    control bar is theirs: the seek bar and the volume keep their own scrolling, and
    elsewhere the wheel does nothing. Over a sound whose page is scrolled in a window
    too low for it, the wheel scrolls that page.
  - A change in Preferences applies at once, to a viewer already open too.
- When the viewer opens, keyboard focus is on the media, so every key in the table
  works at once. Tab reaches the header and the controls.
- Fullscreen hides the header's window controls and keeps everything else.

### Pages

([pages-viewer](mockups/gnome/pages-viewer.png),
[pages-narrow](mockups/gnome/pages-narrow.png) (1, 2)) Designed by
`design-gnome-pages` on 2026-12-28 and not built
([interaction.md](interaction.md#an-item-of-several-pages), decisions
[0163](../decisions/0163-left-and-right-turn-pages-and-then-go-on-to-the-next-item.md)
and [0164](../decisions/0164-an-items-pages-are-a-grid-of-their-own.md)). An item of
several pages shows one page at a time, the first when it is opened from a grid.
Everything above holds for the page shown, as for an item of that page's kind: its
zoom, its player, its controls, its states. An item of one page is as it was.

**The page count** (1) is an `osd` box at the bottom start of the media, 18 sp in from
both edges, shown only for an item of several pages: one button holding
`pages-symbolic` and "Page 3 of 12" in tabular figures, tooltip "All Pages". It opens
[the item's pages](#an-items-pages). It fades with the other controls and holds them
shown as they do. Where the window is too narrow for it beside a video's or a sound's
control bar, it sits above the bar's start.

**Turning** ([decision
0163](../decisions/0163-left-and-right-turn-pages-and-then-go-on-to-the-next-item.md)):

| Do this | With |
|---|---|
| The next page; from the last page, the first page of the next item | Right on a picture or an animation; Ctrl+Right on any page; the Next button at the side (2); the scroll wheel down, while Preferences' Scroll Wheel is Previous and Next |
| The page before; from the first page, the last page of the item before | Left; Ctrl+Left; the Previous button; the wheel up |
| The next item, the item before, at its first page | Page Down, Page Up, with the focus anywhere on the page, the details included |
| The first item, the last | Home, End |
| All the item's pages | Ctrl+G; the page count; All Pages in the item menu |

- On a page that is a video or a sound, Left and Right seek, as on any video. Ctrl
  with them turns the page there, and on an item of one page steps to the next item,
  so the chord does the same thing on every kind.
- The side buttons keep their tooltips, "Previous" and "Next", and each is absent only
  when there is neither a page nor an item that way.
- The wheel turns as it stepped: a notch a page, a touchpad's scroll by distance, and
  never while a picture is zoomed in ([Pointer and keys](#pointer-and-keys)). With
  Scroll Wheel set to Zoom it zooms, and pages are turned by the keys and the buttons.
- A sideways swipe is still the navigation view's way back, not a page turn.
- **Each page starts fitted**: the zoom, a video's position and its speed are not
  carried from page to page. A video or a sound starts when its page is shown and
  stops when the page is turned; at its end it stays, as an item's does, and does not
  turn the page.
- **The thumbnail first.** A page turned to shows its thumbnail at once, enlarged,
  and its file replaces it. The page after the one shown, in the direction last
  turned, is fetched ahead when it is a picture, so that a turn usually shows the
  file at once; a video or a sound is not fetched ahead.
- The header's second line stays the item's position in its grid, "12 of 1204": the
  page is said by the page count alone.
- Stepping onto an item with Right or the wheel arrives at its first page, and with
  Left at its last. Page Up and Page Down always arrive at the first.
- An item opened by itself (Show on an upload) turns its pages and stops at its first
  and last. Show on a file that was added as a page opens the item at that page.

**What follows the page shown:** Copy (Ctrl+C), Open in Another App… and Open
Original in Another App… in the item menu, the last present when the shown page has
an original; and the File section of the [details](#details), which for an item of
several pages begins with a row Page, "3 of 12", in place of Pages, and gives that
page's Kind, Size, Length and Original. Everything else in the details, the header's
buttons, its subtitle, which still counts items (4), and the rest of the item menu
are the item's.

**The item menu** gains a section after the two Open entries: All Pages (Ctrl+G) (3),
for an item of several pages; and, for someone who may reshape and outside the Trash,
Add Pages… (5), on every item, which opens the chooser of
[Adding pages](#adding-pages) without leaving the viewer. After it, as designed by `design-gnome-files`, is Add Version…
([Versions](#versions)). After that, as designed by
`design-gnome-image-edits`, is Rotate and Crop… (Ctrl+E)
([Editing a picture](#editing-a-picture)).

**States.** A page whose file will not decode or load shows the item's own state page
for that ([States](#states-1)), with the page count and the side buttons still there,
so the next page is a step away. When the item is read again and its pages have
changed, the viewer stays on the page it shows, by the page and not by its number;
if that page has left the item it shows the page now at that number, or the last.

**In the Trash's viewer** pages turn the same way and All Pages opens, with nothing in
it that reshapes.

### Details

([viewer-details](mockups/gnome/viewer-details.png),
[details-edit](mockups/gnome/details-edit.png),
[details-tags](mockups/gnome/details-tags.png),
[details-fields](mockups/gnome/details-fields.png),
[details-states](mockups/gnome/details-states.png),
[details-narrow](mockups/gnome/details-narrow.png))

Beside the media, the end pane of the viewer's split view, 320 sp wide. F9, the
header's button or Alt+Enter on a tile open and close it; it stays as it was left from
item to item and from one session to the next (the settings file's `viewer` / `details`,
[gnome.md](gnome.md#settings)). Alt+Enter on a tile opens the viewer with it shown and
keeps it so. While the pane is open beside the media the window controls are in the
pane's header and not in the media's; fullscreen hides them in both and keeps the pane.

Its header reads "Details". Under it, scrolling as one, the pane has two forms. Someone
who may edit items sees [the form that takes edits](#editing-the-details). Someone who
may not sees this one, which only shows
([viewer-details](mockups/gnome/viewer-details.png)):

| Section | Holds |
|---|---|
| (no heading) | The title, large; the description under it. A part the item lacks is left out |
| Tags | An `AdwWrapBox` of chips: `tag-symbolic` and the name. A tooltip gives the tag's whole path |
| Collections | The same, with the collection's icon and its path as "Reference › Anatomy" |
| Fields | An `AdwPreferencesGroup` of `AdwActionRow`s in the `property` style, one per field that has a value, the built-in ones included (Rating, Source, Created, Added as "2 Dec 2026, Daniel"); the value can be selected and copied. A web address is a link |
| File | The same: Kind ("Image, PNG"), Size ("2480 × 3508, 2.4 MB"), Length for a video or sound. An item whose file the library converted adds Original, after Size and Length, with the format and size of the file as it was added ("JPEG XL, 3.1 MB"; the size alone when its type has no name). An item of several files adds a row for each kind it has: Pages, Versions, Attachments, with how many; an original is not counted among the versions |

- A chip is a flat button with a pill-shaped background (the class `hoard-chip`): it goes
  to that tag or collection as a place. A tag's chip reads its name; a collection's reads
  its path ("Reference › Anatomy"); the tooltip of each is the whole path. Going back
  from there returns to the item ([interaction.md](interaction.md#viewer-and-details),
  [gnome.md](gnome.md#navigation)).
- A field's row is an `AdwActionRow` in the `property` style, its value the subtitle,
  selectable, with no markup. A rating is five stars with the accessible label "4 of 5".
  A field the core gives a link (an `http` or `https` address, or a source or web
  address written without its scheme, which opens with `https://`) is a row that opens
  that link with `GtkUriLauncher` and carries the external-link icon; any other value is
  shown as text. A field the item has no value for has no row.
- File rows: Kind, Size, Length (a video or a sound), then Pages, Versions and
  Attachments only when there are more than one (any, for attachments). As designed
  and not built, the Versions and Attachments rows give way to the sections
  [Versions](#versions) and [Attachments](#attachments) after File.
- A section with nothing in it is left out, heading and all.
- An item in the Trash shows this form to everyone, someone who may edit included
  ([The Trash's viewer](#the-trashs-viewer)).
- Nothing in this form can be edited, and nothing in it says anything could be: a
  control a role does not allow is absent
  ([interaction.md](interaction.md#what-a-role-cannot-do-is-not-shown);
  [details-states](mockups/gnome/details-states.png) (5)).
- An item with no title, description, tags, collections or custom fields shows Fields,
  with Added and Changed, which every item has, and File.
- The title comes with the item from the grid and shows at once. The rest is loaded
  when the item is shown; if that takes more than a second an `AdwSpinner` stands in
  its place, and if it fails, "Couldn't load the details" with "Try Again" (offered only
  when the core says the read can be asked again; `ItemViewer::retry`). For an item that
  is gone nothing shows beneath the header.

#### Editing the details

([details-edit](mockups/gnome/details-edit.png))

Someone who may edit items (`edit_items`: an editor or an admin,
[auth.md](auth.md#users-and-roles)) sees every part they can change in a form that
takes the change. In M2 that is the title, the description, the tags, the built-in
fields a person sets and the values of the custom fields the library has
([decision 0066](../decisions/0066-gnome-details-are-edited-in-m2.md)). The choices
marked "owner" in this section are of 2026-12-16
([decision 0076](../decisions/0076-the-gnome-details-pane-while-it-is-edited.md)).
The form is `viewer/details_pane.rs`; its tags, the tag entry in details mode
(`crates/hoard-gnome/src/tag_entry.rs`); the commands and their toasts,
`viewer/editing.rs`. The rows that are typed in are the title, the description and the
fields of type text, web address and number (the widgets in `viewer/row_widgets.rs`, what
decides in `viewer/text_rows.rs`), and the rows that are picked from are Rating, Created,
a custom date, yes/no and choice (the widgets in `viewer/pick_widgets.rs`, what decides
in
`viewer/pick_rows.rs`). All are on the core's edits ([core.md](core.md#editing-an-item)).
Added and Changed, which nobody edits, and the custom values of a library whose custom
fields cannot be read, show as the other form shows them, a row in the `property` style
that has no row on an item with no value for it. Collections and File are as the other form has them. The form is
made once, when the role may edit, and the pane keeps its scroll position across a step.
Its rows are kept by the field's key and made again only when the library's fields or
the role change; a field renamed keeps its row, which moves to its place with its text.

| Section | Holds |
|---|---|
| (no heading) | An `AdwPreferencesGroup` of two rows that are always there: [Title and Description](#title-and-description) (1) |
| Tags | [The tag entry](#tags-in-the-details), always there (2) |
| Collections | As in the other form: chips that go to their place, left out when the item is in no collection (3). From M3 it is always there, with a plus and a × on each chip ([Filing from the details](#filing-from-the-details)) |
| Fields | An `AdwPreferencesGroup` with [a row for every field](#a-row-for-each-type-of-field), set or not: Rating, Artist, Album, Source, Created, but those the library hides ([Fields](#fields)), each custom field by its name, in the library's order, then Added and Changed, which nobody edits (4, 5) |
| File | As in the other form |

- **Every field has its row on every item**, in the same order (owner), so that going
  through a run of items the same field is in the same place and the focus can stay on
  it. A library with many custom fields has a long pane, and the pane scrolls.
- **The title and the description are rows** (owner), not the large text of the other
  form: the viewer's header already shows the title, and an empty row is plainly
  somewhere to type.
- **The rows are made once and kept.** A change of the viewer's state changes the
  values of the rows it touches and nothing else. Rows come and go only when the
  library's fields change or the user's role does. This form never rebuilds itself as
  the other form does, so the focus stays where it is.
- **The pane shows what the library holds,** and an edit from the moment it is made.
  The one exception is text that was typed and is not saved, which stays in its row until it is saved or put back
  ([Saving](#saving)).
- While the library's custom fields cannot be read, an item's custom values show as
  the other form shows them and cannot be edited; the rest can.
- **Loading does not take the form away.** While an item's details are being read,
  the rows are empty and take no change, and the focus stays where it is; if that
  takes more than a second an `AdwSpinner` shows at the end of the Title row. A row
  that takes no change is not editable, rather than insensitive, so that it keeps the
  focus.
- A load that failed is the other form's "Couldn't load the details" with "Try Again",
  in the sections' place, and a focus that was in them goes to Try Again. For an item
  that is gone nothing shows beneath the header, and the focus goes to the media.

#### Title and description

- **Title:** an `AdwEntryRow` titled "Title". An item with none has an empty row: its
  file name, which the viewer's header shows in a title's place, is not put there. The
  row is filled from the details alone (`Details::title`), never from the header's
  text. The header follows the row once it is saved.
- **Description:** custom, a row that looks as an entry row does and holds several
  lines: an `AdwPreferencesRow` with the caption "Description" over a `GtkTextView`
  that wraps. It is as tall as its text, eight lines at most, and scrolls within itself
  beyond that. Empty and without the focus it shows its caption alone, as an empty
  entry row shows its title. Enter is a new line, and Tab leaves it.

#### Tags in the details

([details-tags](mockups/gnome/details-tags.png))

The field is the tag entry of [Add With Options](#add-with-options): chips in an
`AdwWrapBox` followed by a text
entry, with its suggestions in a popover hung from the field, Up and Down, Tab, and
Enter or a comma making a chip. What differs here is that the item exists and each
change is saved as it is made:

- **A tag entered is added to the item at once** (1): no button waits. The entry
  empties, and the chip shows, in its place by name, when the library has answered,
  which is when it is known which tag a typed name is. If that takes more than a second
  an `AdwSpinner` shows at the field's end.
- **A name entered without choosing a suggestion** is the tag of that name or alias
  when there is one, compared as tag names are, and a new tag at the root otherwise.
  The chip therefore reads as the library has it: "kitty", entered where the tag "cat"
  has that alias, becomes "cat".
- **A new tag is made at once.** A name no tag has is offered last, as "New tag
  “gestur”" (2), so that making one is seen before it is done; its chip carries no
  plus. For a role that may not make tags (`create_tags_and_collections`) the offer is
  absent, and entering such a name makes nothing: a toast says "You can't make new tags
  in this library".
- **Suggestions leave out the tags the item carries.** Entering the name of one of
  those empties the entry and changes nothing.
- The entry takes 128 characters, the most a tag's name has. Its placeholder, while
  the item has no tag, is "Add tags". A tab or a line break in what is pasted becomes
  a space, so a name entered is always one the library can take.
- **Text typed and not entered is not an edit.** It stays in the entry while the item
  does: through Tab, a click elsewhere and the details closing and opening. A step to
  another item, and leaving the viewer, empty the entry, and no toast says so: a part
  of a name must never become a tag by itself.
- **For a role that may not make tags,** a name entered that is no suggestion is sent
  all the same, since it may be a tag's alias. When the library refuses it as not
  allowed, the toast is "You can't make new tags in this library".
- While the viewer does not yet know the item it has stepped to (its tile is still
  being read), Enter in the entry does nothing and the text stays.
- **A chip** (3) is two buttons in one pill. Its name, with `tag-symbolic`, goes to the
  tag as a place, as in the other form, with the whole path as its tooltip. A small
  `window-close-symbolic`, tooltip "Remove", takes the tag off the item at once: the
  chip goes at once and comes back if the library refuses. Nothing asks first, and
  nothing undoes it in M2: the tag is added again by typing it.
- **Backspace in the empty entry removes nothing here** (4). In Add With Options it
  removes the last chip, where nothing is saved yet. Here it moves the focus to the
  last chip, and only a
  press of its own does: a Backspace held down to empty the entry stops at the empty
  entry. On a chip, Backspace or Delete removes it, and the focus goes to the chip
  before it, or to the entry when there is none. Left and Right move from chip to chip;
  Right from the last one, and any character typed, return to the entry; Left at the
  entry's start goes to the last chip. Enter or Space on a chip goes to its place.
- **The field is one stop for Tab**, which lands in the entry. Ctrl+T puts the focus
  there from anywhere on the viewer's page, opening the details first when they are
  closed.
- A tag that another device adds, removes, renames or deletes shows in the chips as it
  happens. What is being typed in the entry stays.

#### A row for each type of field

([details-fields](mockups/gnome/details-fields.png))

| Type | Fields | Row | With no value |
|---|---|---|---|
| Text | Artist; Album; Source; a custom text | An `AdwEntryRow` titled with the field's name (1). Source's has, while what is saved is a web address, a flat `adw-external-link-symbolic` button at its end, tooltip "Open Link", which opens it with `GtkUriLauncher` (2) | The title alone |
| Web address | A custom URL | An `AdwEntryRow` whose input purpose is a URL, taking 2,048 characters, with the same button | The title alone |
| Number | A custom number | An `AdwEntryRow` whose input purpose is a number (3) | The title alone |
| Rating | Rating | An `AdwActionRow` with five stars at its end (4), custom | Five empty stars |
| Date | Created; a custom date | An `AdwActionRow` with the day at its end, as "14 Mar 2026"; activating it opens [the date popover](#a-date) (5, 8) | "Not Set", dimmed |
| Yes or no | A custom yes/no | An `AdwComboRow`: Not Set, Yes, No (6) | Not Set |
| Single choice | A custom choice | An `AdwComboRow`: Not Set, then the field's choices in their order (7, 9) | Not Set |
| | Added, Changed | As in the other form: a row in the `property` style, selectable, "2 Dec 2026, Daniel" | Every item has both |

- **A row that is typed in** (the first three, with Title and Description) holds the
  value as text and saves as [Saving](#saving) says. Emptying it clears the value.
  What is typed is saved without the space before and after it.
- **A number** is written as the other form shows it, and the entry reads that back.
  It also reads a comma as the decimal mark. Anything else is not a number.
- **Source takes any text** (owner; [decision 0077](../decisions/0077-an-items-source-is-any-text.md)):
  "Scanned artwork", "Sketchbook 3" or an address, saved as it is typed. Its button
  shows while the core gives the saved value a link ([core.md](core.md#editing-an-item)):
  an `http` or `https` address, or one with its scheme left off, such as
  "example.org/red-panda", which opens as `https://example.org/red-panda`.
- **A custom web address** is forgiving of the same: typed with its scheme left off it
  is saved with `https://` before it, and the row then shows it so. Text that is no
  address with or without a scheme, "see the back" for one, is not valid.
- **The stars** are one control and one stop for Tab: five flat buttons,
  `starred-symbolic` up to the rating and `non-starred-symbolic` after it. A click on a
  star sets that rating; a click on the star that is the rating clears it. With the
  focus on it, Left and Right lower and raise it by one (lowering from one clears it),
  1 to 5 set it, and 0, Delete or Backspace clear it. To a screen reader it is a slider
  named "Rating" whose value is "4 of 5", or "Not rated".
- **A choice or a yes/no** is picked from the row's list, and Not Set clears it. A
  choice another device renames or removes changes in the list as it happens: the
  entries are replaced in place and the selection follows the value. While the library
  still holds a choice that is no more, nothing is selected, so that picking Not Set
  clears it.
- A row that is picked from (the stars, a date, a choice, a yes/no) saves the moment
  the pick is made and shows it at once.
- A custom field of a type this version does not know has no row: the core leaves it
  out of both forms.
- Hiding the built-in fields a library does not use, and the order of the custom
  ones, are [Fields](#fields)' in Library Settings.

##### A date

A date is a moment ([decision 0041](../decisions/0041-a-custom-date-is-a-moment.md)),
and the pane shows and edits its day, in the computer's time zone (owner).

- The popover hangs from the row and holds a `GtkEntry`, a `GtkCalendar` under it and,
  when the field has a value, a "Clear" button ([details-fields](mockups/gnome/details-fields.png) (8)).
- **The entry** takes the day as year, month and day, "1987-06-02", the form the
  query language writes; its placeholder is "YYYY-MM-DD". The popover opens with the
  focus in it, the value's day there and selected. As soon as what is typed is a day,
  the calendar shows it. Enter saves it and closes the popover. While the text is not
  a day the entry is marked as wrong and Enter does nothing.
- **The calendar** opens at the value's month, or at this month. Choosing a day in it
  saves that day and closes the popover, however it is chosen: a click, or Enter or
  Space on the day the calendar is on, in any month shown, a greyed day included. The
  arrow keys and the month buttons only move. The app reads the calendar's date after
  the choice, since `GtkCalendar` emits `day-selected` only when the selected day
  changes (not for the day already selected, nor a month turned) and when the app
  sets the date.
- **A day that is already the value's** saves nothing and closes the popover (days are
  compared, so the repeated hour of a change of clocks cannot move the value). An
  empty entry is not marked as wrong, and Enter in it does nothing; only text that is
  not a day is marked.
- **Only the day is edited.** A value keeps its time of day, so a photograph's stays.
  A value set where there was none is at noon, so that it reads as the same day in
  time zones near the one it was set in. The time of day is neither shown nor edited
  in M2.
- Clear clears the value and closes. Escape, or a click outside, closes without
  saving.

#### Saving

Each edit saves itself; nothing is a form with a button
([interaction.md](interaction.md#viewer-and-details)).

- **A pick saves when it is made:** a star, a day, a choice, a yes or no, a tag
  entered or removed.
- **Typed text saves on Enter and when the focus leaves its row** (owner): by Tab, by
  a click elsewhere, by a step to another item, by closing the details, by leaving the
  viewer and by closing the window. In the description Enter is a new line, and
  Ctrl+Enter saves it. Text that is what the library holds saves nothing.
- **Escape puts back what the library holds** in the row that has the focus, and the
  focus stays there.
- **Nothing says that a save worked.** The value is simply what was entered, and
  Changed shows the new moment. A save that takes more than a second shows an
  `AdwSpinner` at its row's end until it is answered.
- **Edits to one item reach the library in the order they were made**, each as one
  change of one tag or one field.
- **Text typed for one item is never saved to another.** A step saves what is being
  typed to the item it was typed on before the next item shows.
- **Quitting:** text being typed is saved as the window closes, and Hoard waits for
  edits on their way, two seconds at most, before it stops the library
  ([Background and quitting](#background-and-quitting)). The count of commands not yet
  answered is the app's (`pending.rs`); the wait is a future of the main loop, so that
  the window, already hidden, goes on drawing.
- **The window losing the keyboard** (Alt+Tab to copy an address) is not the focus
  leaving a row: the row keeps its text unsaved and its place.

#### An edit that is not saved

([details-states](mockups/gnome/details-states.png))

Three things can keep an edit from being saved. Typed text is treated one way and a
pick another (owner): typed text would be lost if the row went back, and a pick is one
click to make again.

| What happened | Typed text | A pick |
|---|---|---|
| **It is not valid:** not a web address, not a number. Found before anything is sent | Stays in its row, which takes the `error` style, with the reason in a note under it (1). Nothing is sent until it is changed | Cannot happen: a pick offers only what is valid |
| **The library did not answer,** or failed | Stays in its row, marked the same way, with "Not saved: the library did not answer" and "Try Again" in the note (2) | The row goes back to what the library holds, and a toast says "Couldn't save “Rating”", "Couldn't add the tag “ink”" or "Couldn't remove the tag “ink”", with "Try Again" (4) |
| **The library refused it:** the role no longer allows it, or the field, the choice or the tag is no more | Stays, marked, with the reason and no Try Again | The row goes back, and the same toast shows with no button; where it is the role, the toast is "You can no longer edit items in this library" |

- **The note** is custom: a row of the same list, directly under the row it speaks of,
  not activatable, holding `dialog-warning-symbolic`, the sentence in small text and,
  where the table gives one, a flat button. It goes when the text is saved or put
  back.
- **Try Again** sends the same edit again. In the note it sends the row's text as it
  now is. A toast with Try Again goes when its row is edited again or its item is
  left, so it can never put an older pick over a newer one.
- **A pick that fails after its item was left** (a tag entered just before a step is
  the usual one) has a toast that names the item and has no button: "Couldn't add the
  tag “ink” to “Red panda, study 3”", "Couldn't save “Rating” of “Red panda, study 3”".
- A pick the core finds not valid, which only a choice removed that very moment can
  be, is met as one the library refused.
- **Nothing is tried again by itself**, and nothing is kept to send when the library
  is back: an edit made while the library cannot be reached fails as any other.
- **Leaving the item with text that is not saved drops it**, whether it was not valid
  or could not be saved, and a toast says so: "“Source” of “Red panda, study 3” was
  not saved", or "3 changes to “Red panda, study 3” were not saved". An edit still on
  its way when its item is left is carried through, and says the same if it then
  fails. The item is named by its title, or its file name; one with neither is not
  named: "“Source” was not saved", "3 changes were not saved".
- **Text not saved is sent again whenever the focus leaves its row again**, F9 and
  closing the window included, since that is a save the person makes; Try Again does
  the same. A step does not send it again: it drops it, as above.
- **An item that is gone** needs no words of its own: an edit to it fails, and the
  viewer shows [This Item Is Gone](#states-1).
- The reasons, in words: "The library did not answer"; "You can no longer edit items
  in this library"; "The library did not accept this"; "This is not a web address";
  "This is not a number"
  ([Reasons in words](#reasons-in-words)).

#### A change from another device

- **A row nobody is typing in shows the new value as it happens**, in place, and so do
  the chips. Tags cannot collide: two devices that add and remove tags on one item
  both get what they asked for ([data-model.md](data-model.md#tags)).
- **A row being typed in keeps its text** (owner). When the value the library holds
  for it changes meanwhile, a note under the row says "Changed on another device"
  ([details-states](mockups/gnome/details-states.png) (3)). Saving puts the typed text
  in its place, since the library keeps the last value written; Escape shows the other
  device's value. The note goes either way. The same holds for text that could not be
  saved, whose note then carries both sentences.
- A field that is deleted takes its row with it, and a field that is defined gets one,
  as it happens. A field renamed keeps its row, which moves to its new place with
  whatever is in it. Text not saved in the row of a field that is deleted, or whose
  type changes, is dropped as it is when its item is left, with the same toast. A
  change of the user's role to one that may not edit turns the pane
  into the other form, and text not saved then is dropped as it is when its item is
  left.
- **The grid under the viewer does not move** while the viewer is open
  ([core.md](core.md#editing-an-item)), so an edit never takes an item out of
  the run being gone through: an item whose tag was the search, once that tag is
  removed, is still there to step back to. Back in the grid, a tile whose item was
  edited has changed in place; where an edit moved an item or took it out of the place
  or the search, the grid reloads at its top or shows its pill, as it does for any
  change ([New items](#new-items)).

#### From item to item

Going through a run of items with the details open is what the pane is kept open for
([search-and-viewing.md](search-and-viewing.md#tagging-ergonomics)).

- **Page Up and Page Down step from anywhere on the viewer's page** (owner), the
  details' rows included, in either form
  ([details-tags](mockups/gnome/details-tags.png) (5),
  [details-edit](mockups/gnome/details-edit.png) (6)). The side buttons and the scroll
  wheel over the media step too, and leave the focus where it is. Home, End, Left, Right, Space and the letters stay with
  whatever in the details has the focus.
- **The focus stays on the same control** across a step: the tag entry, or the row of
  the same field. A focus on a chip goes to the tag entry. Enter a tag, Page Down, and
  type the next item's.
- Until the new item's details have arrived the rows are empty and take no change
  ([Editing the details](#editing-the-details)). The tag entry takes typing at once,
  and a tag entered then is added to the new item all the same: a tag needs the item
  and not its details. However long the details take, the focus stays.
- The pane keeps its scroll position across a step, where the other form returns to
  its top.
- Following a chip to its place and coming back returns to the item with the pane as
  it was.

#### Keys in the details

| Do this | With |
|---|---|
| Add tags: put the focus in the tag entry, opening the details first | Ctrl+T |
| Previous item, next item, the focus staying where it is | Page Up, Page Down |
| Move between the rows | Tab, Shift+Tab; Up and Down within a group |
| Save what is typed | Enter; Ctrl+Enter in the description; moving the focus away |
| Put back what the library holds | Escape |
| Open a date or a list of choices | Enter or Space on its row |
| Set the rating | Left, Right; 1 to 5; 0, Delete or Backspace to clear |
| Reach the chips, and remove one | Backspace in the empty entry, or Left at its start; then Backspace or Delete |
| Return to the media | Escape, with nothing to put back |

- **Escape** on the viewer's page, in order: closes an open menu or popover (the
  suggestions, a date, a list of choices); puts back text that is typed and not saved
  in the row that has the focus, which for the tag entry is emptying it; moves the focus from the details to the media; leaves
  fullscreen; closes the details when they are a sheet; goes back to the grid. Two
  presses to abandon an edit therefore never leave the viewer.
- F9 closes the details from inside them too: what is being typed is saved, and the
  focus goes to the media.
- **While a date's popover or a list of choices is open**, every key but Escape, F9
  and F11 is its own, as for the control bar's menus; F9 closes it with the details.
  The suggestions are not such a popover: Page Up, Page Down and Ctrl+T work with them
  open, and close them.
- Ctrl+T is in the Viewer section of Keyboard Shortcuts, as "Add tags". For someone
  who may not edit it does nothing and is not listed. While the form has given way to
  "Couldn't load the details" or to an item that is gone, it opens the details and
  does no more.
- Ctrl+C and Ctrl+V with the focus in a row are the row's.

#### Editing in the narrow sheet

([details-narrow](mockups/gnome/details-narrow.png))

Under 700 sp the form is the same rows in the same order, in
[the sheet](#the-viewer-in-a-narrow-window), with the same keys.

- The sheet keeps its height, 45% of the page at most, and scrolls. A row that takes
  the focus is scrolled into view (2).
- A popover (the suggestions, a date, a list of choices) hangs from its row and may
  reach over the media above the sheet (1).
- Toasts are the window's, as everywhere.
- Previous and next keep the sheet open and the focus where it is, as beside the
  media (3).

#### Starting copy of the editing form

| Where | Copy |
|---|---|
| Rows | Title; Description; Rating; Artist; Album; Source; Created; Added; Changed |
| The tag entry | Add tags (placeholder); New tag “gestur”; Remove (tooltip) |
| A list's first entry; a date with no value | Not Set |
| A yes/no | Yes; No |
| The date popover | YYYY-MM-DD (placeholder); Clear |
| The link button | Open Link (tooltip) |
| The stars, to a screen reader | Rating; 4 of 5; Not rated |
| Notes | Not saved: the library did not answer; Try Again; Changed on another device |
| Toasts | Couldn't save “Rating”; Couldn't add the tag “ink”; Couldn't remove the tag “ink”; Couldn't add the tag “ink” to “Red panda, study 3”; Couldn't save “Rating” of “Red panda, study 3”; You can no longer edit items in this library; “Source” of “Red panda, study 3” was not saved; 3 changes to “Red panda, study 3” were not saved; for an item with neither a title nor a file name, “Source” was not saved and 3 changes were not saved; You can't make new tags in this library |

### Versions

([files-versions](mockups/gnome/files-versions.png),
[files-add-version](mockups/gnome/files-add-version.png),
[files-narrow](mockups/gnome/files-narrow.png) (1)) Designed by `design-gnome-files`
on 2026-12-28 and not built ([interaction.md](interaction.md#a-pages-versions),
decisions
[0175](../decisions/0175-a-pages-versions-are-switched-over-the-media-and-managed-in-the-details.md) to
[0178](../decisions/0178-a-version-leaves-its-page-by-the-trash.md)). A page with one
version, its original not counted, shows none of this but Add Version….

**The version control** (1) is an `osd` box beside [the page count](#pages), after it
at the bottom start of the media, or in its place for an item of one page: a
`GtkMenuButton` holding `versions-symbolic` and "Version 2 of 3" in tabular figures,
tooltip "Versions". It fades with the other controls and holds them shown as they
do. It is wherever the page count is, above a video's or a sound's control bar
when the page count is, and on an item of one page where the page count would be.

- **Its menu** (2) opens upwards: a section of the page's versions as radio items,
  the default first and then in the order they were added, each reading what tells
  it from the others, "2480 × 3508 · PNG · 2.4 MB" for a picture and "1920 × 1080 ·
  12:04 · MP4 · 310 MB" for a video, a sound by its length, format and size, and the
  default with "Default" after it in dim text. Choosing one shows it.
- For someone who may reshape, outside the Trash, a second section: **Use as
  Default**, unavailable while the default is shown, and **Add Version…**, the last
  only for someone who may also edit items.
- **The version shown** takes the place of the default in the media: a picture at
  the fit the page had, a video or a sound from its start, paused. It lasts while
  the viewer stays on the page ([decision
  0176](../decisions/0176-looking-at-a-version-does-not-change-the-default.md)):
  turning, stepping and closing end it, and coming back shows the default. Copy,
  Open in Another App… and the File rows of the details are the shown version's;
  Open Original in Another App… is the page's whichever shows.
- A version that will not load shows the item's state page over the media, with the
  control still there to choose another.

**In the details** the File section is followed, for a page with more than one
version, by a section **Versions** (3): an `AdwPreferencesGroup` with a row for
each, in the menu's order.

- A row is an `AdwActionRow`: the version's thumbnail at its start (32 sp), its title
  the size in pixels or the length, its subtitle the format and the size on disk,
  "Default" as a dim suffix label on the default, and `object-select-symbolic` at the
  end of the one shown. Activating a row shows that version.
- Each row ends with a `GtkMenuButton`, `view-more-symbolic`, "Version Actions" (4):
  Show; Open in Another App…; and for someone who may reshape, outside the Trash,
  Use as Default, absent on the default, and Move to Trash, absent on the default.
- Someone who may not reshape has the rows and the first two entries. In an item of
  several pages the section is the shown page's, and follows the page.
- **Add Version…** is in the item menu, after Add Pages…, for someone who may reshape
  and may edit items, outside the Trash, on a page of any number of versions, and in
  the version control's menu.

**Add Version** ([files-add-version](mockups/gnome/files-add-version.png)) is an
`AdwDialog`, 420 sp wide, titled "Add Version", with Cancel and the suggested button
"Add" in its header.

- **File** (1) is an `AdwActionRow`, its subtitle "No file chosen" and then the
  file's name and size, with a button "Choose…" that opens the system's file chooser
  (`GtkFileDialog`, one file, titled "Choose a File", the filters of
  [Add Files](#the-add-button-and-its-menu)). A file dropped on the dialog is chosen.
  Add is unavailable until a file is.
- **Use as the Default** (2) is an `AdwSwitchRow`, off to start, subtitle "Show this
  version in grids and when the item is opened"
  ([decision 0177](../decisions/0177-adding-a-version-asks-whether-it-becomes-the-default.md)).
- Under the rows, in dim text: "A version is another copy of the same page: a larger
  scan, an edit, another format."
- **Add** (3) closes the dialog and the file is a file being added, in the upload
  list ([Progress](#progress)) (4): its row reads "Added as a version of “Poster”"
  once it has joined, and the click shows the item at that page and version. Nothing
  shows on the page until then; when it joins, the control and the Versions section
  appear or grow, and the media changes only if it was made the default. A file the
  library refuses fails as any refused file does; one of another kind fails with
  "Couldn't be added: a version of a picture must be a picture" (a video, a sound,
  an animation alike).
- A page that holds as many versions as it can, those still being read counted, has
  Add Version… unavailable, with the tooltip "This page holds as many versions as it
  can"; when the library is the one to find it full, the row fails with those words.

**What follows.** Each acts at once, with a toast, Undo and no timeout, as
[a selection's toast](#what-follows-a-selections-action) is. Ctrl+Z is that Undo
with the focus on the media, the header or anywhere in the details but a text
field, here and for [an attachment removed](#attachments):

| Action | Toast | Undo |
|---|---|---|
| Use as Default | "Default version changed" (5) | Makes the earlier one the default again |
| Move to Trash | "Version moved to Trash" | Brings it back among the page's versions |

- After Use as Default the media shows the new default, the grid's tile follows when
  the page is the first, and the viewer is no longer looking at an alternate.
- A version moved to the Trash is an item there, as a page is
  ([decision 0178](../decisions/0178-a-version-leaves-its-page-by-the-trash.md)); if
  it was the one shown, the default shows. An admin deletes it for good from the
  Trash.
- **When one fails** the toast is "Couldn't change the default version" or "Couldn't
  move the version to Trash", with the reason in words where it helps, for five
  seconds, and the page is read again.
- It has no keys of its own.

### Editing a picture

([edit-crop](mockups/gnome/edit-crop.png),
[edit-straighten](mockups/gnome/edit-straighten.png),
[edit-leave](mockups/gnome/edit-leave.png),
[edit-narrow](mockups/gnome/edit-narrow.png)) Designed by `design-gnome-image-edits`
on 2026-12-28 and not built ([interaction.md](interaction.md#editing-a-picture),
decisions
[0179](../decisions/0179-a-picture-is-edited-in-a-mode-of-the-viewer.md) to
[0185](../decisions/0185-a-saved-edit-is-made-as-a-pending-version.md)).

**Entering.** Rotate and Crop… (Ctrl+E) is in the item menu after Add Version…, for
someone who may reshape, outside the Trash, while the version shown is a still
picture. It is unavailable, with a tooltip, for a picture the library will not edit
("This picture is too large to edit"), on a page that holds as many versions as
it can ("This page holds as many versions as it can") and while an edit of the page
is being saved ("The edit is still being saved"). On an animation, a video or a
sound the entry is absent and the key does nothing.

**The editor** takes the viewer's place in the same navigation page: the details
close, the side buttons, the page count, the version control and the zoom box go,
and nothing fades. Fullscreen stays as it was, and F11 still changes it.

Of the viewer's keys and gestures only those listed here act in the editor: Delete,
Ctrl+M, the keys that turn pages and step to another item, the zoom's keys and a
double click on the picture do nothing. Ctrl+Z does not press a toast's Undo while
the editor is open, though a toast that was showing stays and its button works.

- **The header** (1): "Cancel" at the start, the title "Rotate and Crop" with the
  item's title under it, and the suggested button "Save" at the end, unavailable
  until something has been changed. The window controls stay.
- **The picture** is fitted whole into the space above the bar with 36 sp around it,
  as it will be after its flips and quarter turns. It is not zoomed or panned.
- **The frame** (2) lies over it: a rectangle with a 2 px white edge, a handle at
  each corner and in the middle of each side, and what is outside it dimmed to 60 %
  black. To start it holds the whole picture.
- **The bar** (3) is an `osd` toolbar centred under the picture: Rotate Left
  (`object-rotate-left-symbolic`), Rotate Right (`object-rotate-right-symbolic`), Flip
  Horizontally (`object-flip-horizontal-symbolic`), Flip Vertically
  (`object-flip-vertical-symbolic`); the ratio's button; the straighten scale; and
  "Reset", unavailable until something has been changed. Each button has its name as
  its tooltip.
- **The size** (4) the saved picture will have, "2140 × 1605", is at the end of the
  bar in tabular figures, and follows every change.

**The frame.**

- Dragging a corner or a side resizes it; dragging inside moves it; dragging
  outside it draws nothing. It never leaves the picture and is never made smaller
  than 16 pixels of the picture a side, or than the picture where that is smaller. While it is dragged, lines divide it in thirds.
- **The ratio** (5) is a `GtkMenuButton` that reads the ratio in use, "Free" to
  start, with a menu of radio items: Free, Original, Square, 5:4, 4:3, 3:2, 16:9,
  and under them a check item, "Portrait", which turns the ratio on its side and
  starts as the picture is. Choosing a ratio makes the frame the largest of that
  ratio that fits inside the frame as it was, about the same centre, or the smallest
  frame of that ratio where that would be smaller; resizing then keeps it.
- **Keys**, with the focus on the frame, which is where it starts: the arrows move
  it by one pixel of the picture and with Shift by ten; Ctrl with an arrow moves the
  bottom or the end side, growing or shrinking it, and Ctrl+Shift by ten. Tab goes
  on to the bar.

**Turning and flipping.** Rotate Left (Ctrl+Shift+R) and Rotate Right (Ctrl+R) turn
the picture a quarter turn with the frame, which keeps the part of the picture it
held; a ratio that is not square turns on its side with it. The flips (H and V) mirror the picture as it is
shown, with the frame's place; a picture that has been straightened keeps its
level, so the scale's value changes its sign. The grid's
Reload does not act in the editor.

**Straightening** ([edit-straighten](mockups/gnome/edit-straighten.png)). The scale
(1) is a `GtkScale` from −45 to 45 with a mark at 0, to which a drag snaps within
half a degree, and its value beside it, "−2.5°"; the arrow keys move it by a tenth
of a degree and Page Up and Page Down by one, without snapping. The picture turns under the frame (2),
which stays upright: where the turned picture no longer covers it, the frame
shrinks about its centre, keeping its ratio, until it fits, and it does not grow
back by itself when the angle returns. While the scale is dragged a finer grid of
lines lies over the frame (3). A double click on the scale's value puts it back to
0.

**Reset** puts everything back as the editor opened: no flip, no turn, no angle, the
frame around the whole picture, the ratio Free.

**Leaving** ([edit-leave](mockups/gnome/edit-leave.png)).

- **Save** (Ctrl+S, or Enter with the focus on the frame) makes the buttons and the
  frame unavailable and puts an `AdwSpinner` in the Save button until the library
  has taken the edit, which is a moment. Then the editor closes on the viewer.
- **While the edit is made** the viewer shows the picture as it was, and the
  version control (2), shown now even for a page of one version, holds an
  `AdwSpinner` in its icon's place and "Saving the edit…". Everything else in the
  viewer works; Rotate and Crop… waits. Leaving the item, or closing the window,
  does not stop the edit.
- **When it is ready** the viewer, if it still shows the page, shows the new
  default, and a toast says "Edit saved as a new version" (3), with Undo (Ctrl+Z)
  and no timeout, as [a version's toasts](#versions) are. It shows whatever the
  window shows by then. If the library could not make the picture, "Couldn't save
  the edit" shows for five seconds in its place.
- **Undo** makes the earlier version the default again and deletes the edit's. When
  the library does not take it, because the edit is no longer the default, has been
  edited from, or its earlier version has left, "The edit couldn't be undone" shows
  for five seconds.
- **Cancel**, Escape, Back, closing the window and Quit leave. With nothing changed
  they leave at once; otherwise an `AdwAlertDialog` (1) asks "Discard Changes?",
  body "The picture has not been saved.", with "Keep Editing" and the destructive
  "Discard", Keep Editing being the default. Escape leaves the editor before it
  leaves fullscreen.
- **When Save is refused** the editor stays as it was and a toast gives the reason
  for five seconds. "Couldn't save the edit. The library didn't answer" can be
  tried again, and a Save tried again is never made twice. After "This picture can
  no longer be edited" (the version, the page or the item has left, or the role has
  changed), "This picture is too large to edit" and "This page holds as many
  versions as it can", Save stays unavailable and Cancel leaves without asking; the
  viewer then shows what [a library that changes](interaction.md#a-library-that-changes)
  left.
- **While the picture loads** at its full size the editor shows it as the viewer
  had it, with the bar unavailable; if it cannot be loaded, the item's state page
  shows and only Cancel works.

**In a narrow window** ([edit-narrow](mockups/gnome/edit-narrow.png)). Under 500 sp
the bar is two rows (1): the four buttons, the ratio and Reset above, the straighten
scale with its value and the size below. Cancel and Save keep their labels.

**In Keyboard Shortcuts** the Viewer section gains "Rotate and Crop" (Ctrl+E), and a
section Editing a Picture lists "Rotate Left" (Ctrl+Shift+R), "Rotate Right"
(Ctrl+R), "Flip Horizontally" (H), "Flip Vertically" (V), "Save" (Ctrl+S) and
"Cancel" (Escape), for someone who may reshape.

#### Starting copy of the editor

"Rotate and Crop…", "Rotate and Crop", "Cancel", "Save", "Rotate Left", "Rotate
Right", "Flip Horizontally", "Flip Vertically", "Free", "Original", "Square", "5:4",
"4:3", "3:2", "16:9", "Portrait", "Straighten" (the scale's accessible name),
"Reset", "Discard Changes?", "The picture has not been saved.", "Keep Editing",
"Discard", "Saving the edit…", "Edit saved as a new version", "Undo", "The edit
couldn't be undone", "Couldn't save the edit", "Couldn't save the edit. The library
didn't answer", "This picture can no longer be edited", "This picture is too large
to edit", "This page holds as many versions as it can", "The edit is still being
saved".

### Attachments

([files-attachments](mockups/gnome/files-attachments.png),
[files-subtitles](mockups/gnome/files-subtitles.png),
[files-narrow](mockups/gnome/files-narrow.png) (2)) Designed by `design-gnome-files`
on 2026-12-28 and not built ([interaction.md](interaction.md#attachments), decisions
[0171](../decisions/0171-attachments-are-managed-in-the-details.md) to
[0174](../decisions/0174-subtitles-and-a-cover-belong-to-a-page.md)).

**The section** is the last of the details, in both forms, headed "Attachments" (1).
Someone who may edit items always has it, outside the Trash, with a flat button at
the end of its heading, `list-add-symbolic`, "Add Attachment"; anyone else has it
only when the item has attachments, without the button. It is an
`AdwPreferencesGroup` with a row for each attachment.

- **A row** (2) is an `AdwActionRow`: at its start the kind's icon
  (`media-view-subtitles-symbolic`, `image-x-generic-symbolic` for a cover,
  `audio-x-generic-symbolic` for lyrics, `text-x-generic-symbolic` for notes,
  `mail-attachment-symbolic` for other); its title the file's name, cut in the
  middle when long; its subtitle the kind and the size, "Subtitles · English · 48
  kB", with the language when one is known. Activating it is Open in Another App….
- **A row's menu** (3) is a `GtkMenuButton` at its end, `view-more-symbolic`,
  "Attachment Actions": Open in Another App…, which hands the file to the app
  chooser as [the item menu's](#the-two-menus) does; Save a Copy…, the system's save
  dialog (`GtkFileDialog`) with the file's name; and for someone who may edit items,
  outside the Trash, Rename…, a submenu Kind with the five kinds as radio items
  (Subtitles, Cover, Lyrics, Notes, Other), and Remove.
- **Rename…** opens an `AdwAlertDialog` headed "Rename Attachment" with one entry
  holding the name, Cancel and the suggested "Rename", unavailable while the entry
  is empty or unchanged.
- **In an item of several pages** (4) the rows are in two groups: "Attachments", the
  item's own, and under it one headed for the page shown, "Page 3", with that page's
  subtitles and cover, which follows the page as it turns
  ([decision 0174](../decisions/0174-subtitles-and-a-cover-belong-to-a-page.md)). A
  group with no rows is left out, and the Add button is on the first heading shown;
  with neither, "Attachments" stands alone with its button. An item of one page has
  one group.
- **Changing the kind** acts at once and shows no toast. To Subtitles or Cover makes
  the file the shown page's; to another kind, the item's. Subtitles is offered only
  while the page shown is a video or a sound and Cover only while it is a sound;
  making a file the cover of a sound that has one makes the earlier cover Other.
- A subtitles file the library cannot read (7) keeps its row, with
  `dialog-warning-symbolic` at its end and the subtitle "Subtitles · Can't be
  played"; it is still opened, saved, renamed and removed.

**Attaching.** Add Attachment opens the system's file chooser (`GtkFileDialog`,
several files, titled "Add Attachments", accept button "Attach", with no filter:
every file is offered).

- Files **dropped on the details**, anywhere in the pane or the sheet, are attached,
  under an overlay on the pane that reads "Drop to Attach" (5). A drop on the media
  adds items, as everywhere.
- They are files being added, in the upload list: a row reads "Attached to
  “Night Drive”" when it is the item's, and its click shows the item with the
  details open. The section gains the rows when the files chosen together are sent
  and the library has taken them; nothing waits to be read.
- When the batch has finished its toast is "2 files attached" or "1 version added",
  beside what else it added ("10 items added, 2 files attached"), by the rules of
  [When a batch has finished](#when-a-batch-has-finished).
- The kind is the one [interaction.md](interaction.md#attachments) guesses. A
  folder is not attached: one chosen or dropped is passed over, and a toast says
  "Folders can't be attached".
- An item that holds as many attachments as it can has the button unavailable, with
  the tooltip "This item holds as many attachments as it can", and a drop says so in
  a toast.

**Removing** acts at once: the row goes and a toast says "“film.en.srt” removed"
(6), with Undo (Ctrl+Z) and no timeout
([decision 0173](../decisions/0173-a-removed-attachment-is-kept-thirty-days.md)).
Undo puts the row back as it was. Nothing says that the library keeps the file for
30 days: once the toast is gone there is no way back in the app. When removing
fails the row returns and the toast is "Couldn't remove “film.en.srt”" for five
seconds; when an Undo comes after the 30 days, "“film.en.srt” is gone". Removing a
sound's cover brings back the one its file carried, when the item still has it.

**Subtitles** ([files-subtitles](mockups/gnome/files-subtitles.png)). The player's
Subtitles button shows when the page has a track of its own or an attached one the
library can read ([decision 0172](../decisions/0172-attached-subtitles-play.md)).
Its menu is Off, the file's own tracks (1), then a section headed "Attached" with
the attached ones (2), each by its language, "English", or by the file's name
without its ending when no language is known; one whose language another entry of
the menu has, the file's own tracks included, adds the name, "English (film.en)". The
choice is `player.subtitles` as before and starts Off on each page. One attached
while the page plays joins the menu without stopping it; removing the one that
shows turns subtitles Off.

**A sound's cover** (3) takes the place of the tinted square in the viewer, fitted
into the same 240 px square with its corners rounded, on the tile and in the grid of
pages, whether the file carried it or it was attached. A sound with none keeps the
placeholder. The viewer does this already.

**In the Trash's viewer** the section shows as for someone who may not edit: rows,
Open in Another App… and Save a Copy….

**In a narrow window** ([files-narrow](mockups/gnome/files-narrow.png)). Under 500 sp
the version control keeps its glyph and reads "2 of 3" (1); beside the page count the
two stay on one line at 360 sp. Versions and Attachments are in the details' sheet
as they are in the pane (2), a drop on the sheet attaches, and Add Version is a
bottom sheet as an `AdwDialog` is at that width.

### The viewer in a narrow window

([viewer-narrow](mockups/gnome/viewer-narrow.png))

- **Under 700 sp** the details are an `AdwBottomSheet` over the lower part of the
  viewer (1), with the same contents; an `AdwMultiLayoutView` moves them between the
  pane and the sheet. The sheet is not modal: the media above it is not dimmed and
  previous and next keep working and keep it open. The app fits the media into what is
  left above the sheet (2), since a bottom sheet does not resize what it lies over. The
  sheet is dragged down, or closed with F9, Escape or the header's button.
- **How the media is fitted above the sheet** (seen under Weston at 600 px wide,
  2026-12-13): the page gives the media's toolbar view a bottom margin as tall as the
  sheet (`AdwBottomSheet`'s `sheet-height`, notified as it opens, closes and is
  dragged), so the picture refits into the room above and its zoom box sits above the
  sheet. A sheet has the natural height of the pane, which is the whole window, so the
  pane's scrolled window is capped at 45% of the page's height (the page's size is
  followed by the `resize` signal of an invisible `GtkDrawingArea` over the page, which
  has the size; a widget has no signal of its own for it); the pane scrolls past that.
  The pane's own header is hidden in the sheet, and the window controls are in the
  media's
  header.
- **Under 500 sp** the control bar spans the window and keeps play, the times, the
  seek bar, the playback menu and fullscreen (3). Volume and Subtitles become sections
  of the playback menu (4). The picture's zoom box keeps its four parts. Built as a
  second breakpoint of the page's `AdwBreakpointBin` (`max-width: 500sp`, added after
  the 700 sp one so that both apply); the volume section is the same mute toggle and
  scale, as a custom item of the menu (`playback::placement`; seen under Weston at
  420 px, 2026-12-15).

### States

([viewer-states](mockups/gnome/viewer-states.png)) Each is an `AdwStatusPage` where the
media would be; the header, previous and next stay.

| State | Icon | Title | Body | Button |
|---|---|---|---|---|
| A file this computer cannot decode (2) | The kind's icon | Can't Play This Video; Can't Show This Image; Can't Play This Sound | For a video or a sound: It uses HEVC, which this computer has no decoder for; "This computer has no decoder for its format" when the codec has no name. For an image: This computer cannot decode its format | Open in Another App… |
| Failed to load (3) | `dialog-warning-symbolic` | Couldn't Load This Item | The reason in a sentence. For a file that could not be read (`shown::FileFailure`): "The library did not answer" for no connection, a time limit or a lost connection; "This device is no longer allowed in this library" for a 401; "This library does not let you see this item" for a 403; "The file could not be loaded" for anything else | Try Again |
| Deleted for good, here or elsewhere, or no longer seen ([viewer-more](mockups/gnome/viewer-more.png) (2)) | `user-trash-symbolic` | This Item Is Gone | It was deleted from the library | Next Item, or Back to the Grid when there is none |
| In the Trash, and not opened from it: moved there here and stepped back to, or moved there elsewhere while open ([viewer-trashed](mockups/gnome/viewer-trashed.png) (1)) | `user-trash-symbolic` | In the Trash | This item was moved to the Trash | Restore |

The last row is seen only by someone who may triage: for anyone else an item in the
Trash is gone, and shows the row before it
([In the viewer](#in-the-viewer)).

Every item's file is in the [set](server.md#formats), which the GNOME runtime decodes,
so the first row is a failure and not an expected state: a damaged file, or a runtime
whose codecs extension is missing ([gnome.md](gnome.md#packaging)). There is no page for
a file that is not media: the library takes none
([decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)).
An item of a kind a newer library sends, which this app does not know, shows Can't Show
This Image with Open in Another App…, and its tile without a thumbnail shows
`image-missing-symbolic`.

The media is a `GtkStack` that holds the keyboard's focus itself (so that every key
works whichever child is shown): the picture widget, the kind's icon for a video or a
sound with no thumbnail, and the status page. Seen under Weston: Can't Show This Image
(a file the server calls an image whose bytes do not decode) and
This Item Is Gone with Back to the Grid.
Couldn't Load This Item, the spinner after a second, and This Item Is Gone with Next
Item are covered by the unit tests of `shown.rs` and not seen.

A video or a sound has two children of the stack of its own: the video's
`GtkPicture` of the sink's paintable, and the sound's page. Can't Play is the decoder
missing for the item's own kind, named from the caps of the stream that has no
decoder (the missing-plugin message's), else of the kind's first stream in GstPlay's
media info, through a table of codec names; a codec the table lacks gets "This
computer has no decoder for its format". A video whose sound has no decoder plays
without sound (playbin3 plays on). A video file with no video stream shows the
sound's page. Any other failure is Couldn't Load This
Item with Try Again, which starts the player again: with the reason above when reading
the file failed, which the source element's error carries in its details, and "The file
could not be played" otherwise. Seen under Weston
(2026-12-15): Can't Play This Video for AV1 with and without a sound track, Can't Play
This Sound for Opus (both with their decoders turned off by `GST_PLUGIN_FEATURE_RANK`),
and Couldn't Load This Item with the server stopped through a seek, then Try Again
playing. Open in Another App… is the button of Can't Show This Image, Can't Play This
Video and Can't Play This Sound, and does what the menu's does;
seen under Weston on Can't Show This Image (Can't Play's is the
same code and was not driven again).

Next Item goes to the item that followed the gone one. The core keeps the gone item at
its position, and the grid under it reloads and may drop it from its count, so the
page remembers the count it last saw with the item there: a smaller count means what
followed is now at the same position, otherwise at the next one (`shown::gone_next`);
none follows when that position is past the end, and Back to the Grid shows then.

While the viewer is open the library's actions are off (Alt+Up, Alt+Right, Ctrl+F,
Shift+Ctrl+F, F5 and Ctrl+R (from M3 Ctrl+R alone: F5 [plays a slideshow](#starting-one)), F9, Shift+Ctrl+N, the view options and the tile size), so
that the grid
under it never changes place, size, order or search; Alt+Left goes back to the grid;
F10, Ctrl+?, Ctrl+comma, Ctrl+W, Ctrl+Q, Ctrl+O and Shift+Ctrl+O keep working; Ctrl+Plus,
Ctrl+Minus, Ctrl+0
and Ctrl+1 are the picture's zoom. They come back when the viewer is popped.

A picture's zoom is in the surface's own scale, fractional ones included, so that 100 %
is one picture pixel per device pixel and the 2,000 % limit follows; Ctrl with a wheel,
or the wheel alone while Scroll Wheel is Zoom, zooms a step per notch about the
scroll's position, a touchpad's smooth scroll a tenth of that per unit of its own, a
pinch about its centre, and a drag with two fingers is the pinch's, not a pan. The
window is left fullscreen when the viewer goes only if the viewer made it so.

Best Fit fills the room with the whole picture, a small one enlarged (owner,
2026-12-13): a 120 × 80 picture in a large window is shown at several hundred percent.
Zoom Out stops at fit, and if fit is above 2,000 % that limit is the fit. Ctrl+1
shows 100 % about the pointer, which is below fit for a picture that fills the room at
more than its own pixels; a picture shown below fit is centred and does not pan. The
grid's thumbnail is enlarged to the room until the file arrives.

## An item's state

Pictures: [item-actions](mockups/gnome/item-actions.png),
[viewer-trashed](mockups/gnome/viewer-trashed.png),
[item-states-narrow](mockups/gnome/item-states-narrow.png).

Two actions change where one item is, for someone who may triage (`triage`: an editor
or an admin): **Move to Trash**, and **Mark as Triaged**, which takes the item out of
the Inbox. Each acts on one item, from its tile or from the viewer, asks nothing, and
can be undone for as long as its toast shows. The rules both apps share are in
[interaction.md](interaction.md#acting-on-an-items-state)
([decision 0083](../decisions/0083-how-the-gnome-app-acts-on-one-items-state.md)). The
Trash, with Restore and the two actions that destroy, is [below](#the-trash).

Seen on a scratch library under Weston and Xwayland, with
real keys and clicks (2026-12-23); for a role that may not triage, tested and not seen.
The commands, their toasts
and Undo are `item_states::ItemStates`, one per window; what decides (which actions are
offered, what leaves a run, the texts, the next position) is in functions without GTK
there and in `viewer::shown`. Each command is counted for quitting as an edit is, and
tells the grid shown and the viewer open when it begins, is done or fails.

- **A held key** is told by one `item_states::Repeats` for the window, the set of keys
  down, which a capture-phase key controller on the window feeds before the grid's and
  the viewer's handlers run, since the focus moves between a press and its release. It
  is cleared when the window stops being the active one.
- **What is on its way out** is one record per item of the commands sent to it that have
  not failed (`item_states::Leaving`), from which it is worked out for the run asked
  about: an Undo or a Restore that fails leaves the item gone, and an earlier command's
  late answer changes nothing for a newer one.
- **The run** of a grid is that of the tiles it shows: while a search of another scope is
  read, or its text has a mistake, the last result and its run stay. A viewer takes the
  run of the grid it is opened from, and what was done to its items.
- **A dimmed tile** is the class `hoard-tile-leaving` (opacity 0.5), set each time a
  recycled tile is filled. An answered item stays on record until no tile shows it, so a
  tile does not flash back before the grid's reload; only the person's own reload (F5
  until M3, Ctrl+R, Try Again, the pill) forgets the answered ones sooner.
- **One toast.** Restore of an item also takes down the "moved to Trash" toast of that
  item, whose Undo has nothing left to do.
- **The header's buttons** for an item's state, the check mark and the bin, or in the
  Trash Restore, which has a label, are packed after Details, so they sit before it, and do
  not take the focus on a click. One that goes while it holds the keyboard's focus
  gives the focus to the media.
- **In the viewer** an action marks the item acted on until the state shown says so
  itself: until another item is shown, or the action fails or is undone
  (`item_states::Acted`). After a move to the Trash neither action repeats; after a mark
  that stays on the item, Move to Trash still works. The next position is chosen from
  the items that left the run. An Undo goes back to the item leaving the focus as a step
  does.

### Where the actions are

| Action | On a tile | In the viewer |
|---|---|---|
| Move to Trash | [The tile's menu](#the-tiles-menu) ([item-actions](mockups/gnome/item-actions.png) (1)); Delete on the focused tile | A button in the [header](#header) (6); the [item menu](#the-two-menus) (7); Delete |
| Mark as Triaged | The tile's menu and Ctrl+M, in the Inbox and in a search of the Inbox | A button in the header (5) and the item menu, while the item is in the Inbox; Ctrl+M |

- **A tile does not say whether its item is in the Inbox**, so a tile offers Mark as
  Triaged only where every item is in it: in the Inbox, and in a search started there
  while its scope is the Inbox. In All, a collection, a tag, or a search widened to
  Everywhere, the tile's menu has Move to Trash alone and Ctrl+M does nothing: the item
  is opened to mark it (owner, 2026-12-23).
- **In the viewer the item itself says**, so the header's button and the menu's entry
  are there for an item that is in the Inbox wherever it was opened from, and absent
  for one that is not. Ctrl+M on an item that is not in the Inbox does nothing.
- The header's buttons sit before Details, the check mark first
  (`object-select-symbolic`, then `user-trash-symbolic`). They show once the item is
  read, and hide with the header over the media as its other buttons do.
- **A state page offers none of this.** On This Item Is Gone and on
  [In the Trash](#in-the-viewer) the header has no button for the item's state, the
  item menu has no section for it, and Delete and Ctrl+M do nothing. In the Trash has
  its own button, Restore, and nothing there deletes: Delete Permanently… is offered
  in the Trash itself.
- **Before the item is read** the viewer goes by the place it was opened from, as a
  tile does: Ctrl+M acts in a run of the Inbox and does nothing elsewhere, and Delete
  moves the item to the Trash, or in the Trash asks to delete it. The library changes
  nothing for an item already in the state asked for. An item the viewer has just
  restored, and not read again, is not asked about: Delete does nothing to it.
- **A held key acts once.** Delete and Ctrl+M do not repeat. When a question closes the
  keys held are forgotten: a key let go while it opened did not reach the window.
- **Delete** acts with the focus in the grid, or in the viewer on the media or the
  header. With the focus in the details it is the row's own key, as it is in the search
  entry. **Ctrl+M** acts from anywhere on the viewer's page, the details included: text
  being typed is saved to its item first, as at a step
  ([Saving](#saving)).
- A folder tile has neither action. Neither is offered, by any of these ways, to
  someone who may not triage ([Who sees what](#who-sees-what)).

### What follows

- **Nothing is asked.** Moving to the Trash destroys nothing, and neither does marking
  triaged.
- **A toast says what was done, with Undo**
  ([item-actions](mockups/gnome/item-actions.png) (3, 8)): "“hands-ref-07.png” moved to
  Trash", "“hands-ref-07.png” marked as triaged". The item is named by its title, or
  its file name; one with neither reads "Item moved to Trash", "Item marked as
  triaged". It is an `AdwToast` with its usual five seconds and the button "Undo". It shows at
  once, with the action, and does not wait for the library's answer.
- **Undo** restores the item from the Trash, or puts it back in the Inbox. Putting an
  item back in the Inbox has no other way in M2
  ([decision 0081](../decisions/0081-gnome-acts-on-the-inbox-and-the-trash-in-m2.md)):
  it is offered as the undo of the mark and nowhere else (owner, 2026-12-23).
- **One toast at a time.** The toast of a newer action takes the place of the one
  before, whose Undo goes with it: what was trashed earlier is restored from the Trash,
  and what was triaged earlier stays so. The toast stays its time whatever is shown
  meanwhile, so an action made in the viewer can be undone from the grid.
- A step, leaving the viewer and leaving the place cancel none of this: the action is
  carried through, as an edit is.

### In a grid

- **The tile dims at once**
  ([item-actions](mockups/gnome/item-actions.png) (4)), to half its opacity, and takes
  no click, key or menu from then: the action is on its way. A grid made meanwhile (by
  going away and back, or by beginning a search) shows the tile the same way. When the
  library has answered, the grid reloads without the item, keeping what is on screen in
  place; nothing scrolls and no pill shows, since it is the user's own doing
  ([interaction.md](interaction.md#a-library-that-changes)). If the action fails the
  tile is as it was.
- **The focus stays where it was**: on the tile that took the item's position, or on
  the last tile when the item was the last. So Delete, pressed again once the tile has
  gone, moves the next item. A place left empty shows its [state](#states).
- **Undo** reloads the grid the same way, and the item is back where the order puts
  it.
- The Inbox's count in the sidebar follows at once.

### In the viewer

- **The viewer shows the next item at once** (owner, 2026-12-23), without waiting for
  the library: the nearest item after the one acted on that has not itself left the run, or
  failing that the nearest before it. When there is none, or the item was opened by
  itself (Show on an upload), the viewer goes back to the grid.
- **Only when the item leaves what is being gone through.** Move to Trash always does.
  Mark as Triaged does when the viewer was opened from the Inbox or a search of it;
  opened from anywhere else the item stays in that place, so the viewer stays on it,
  the header's check mark and the menu's entry go, and the toast shows.
- **The run does not move** (owner, 2026-12-23), as it does not for an edit
  ([A change from another device](#a-change-from-another-device)): the position and the
  count in the header stay ("13 of 1204" after acting on the twelfth), and the item
  acted on keeps its position, to be stepped back to.
  - Stepped back to, an item marked triaged shows as any item does, with nothing left
    to mark.
  - Stepped back to, an item moved to the Trash shows the page **In the Trash**
    ([viewer-trashed](mockups/gnome/viewer-trashed.png) (1)) where the media would be,
    with the button "Restore"; the header keeps its title and position (2), previous
    and next stay, and the details show nothing beneath their header. Restore brings
    the item back in place, with no toast.
  - The same page shows when another device moves the open item to the Trash.
- **Undo, in the viewer, also shows the item again**: the viewer goes back to its
  position. That is so in the viewer the action was made in, while it is still open.
  From the grid, and from a viewer opened since, it only puts the item back.
- **A video or a sound** that is moved to the Trash stops, as at any step.
- **With the details open**, the focus stays on the same control across the step, as it
  does for Page Down ([From item to item](#from-item-to-item)): Ctrl+T, type the tags,
  Ctrl+M, and the next item's tag entry has the keyboard.
- **Back in the grid**, the grid has caught up: the items that left are not in it, no
  pill shows, and the focus is on the tile of the item last shown, scrolled into view.
  When that item is itself one that left, the focus is on the tile that took its
  position.

### When it fails

The command answers with a typed reason ([core.md](core.md#an-items-state)). Whatever
the viewer or the grid did at once is left as it is, except the tile, which is no
longer dimmed: the item is still where it was, to be stepped back to.

| What happened | The toast | Button |
|---|---|---|
| The library did not answer, or failed | "Couldn't move “hands-ref-07.png” to the Trash", "Couldn't mark “hands-ref-07.png” as triaged"; for an Undo, "Couldn't restore “hands-ref-07.png”", "Couldn't put “hands-ref-07.png” back in the Inbox" | Try Again, which sends the same command again |
| The role no longer allows it | "You can no longer change the Inbox and the Trash of this library"; for Delete Permanently and Empty Trash, "You can no longer delete items permanently" (owner, 2026-12-23) | |
| The item is gone | None: the grid is reloaded and no longer holds the tile, and the viewer shows [This Item Is Gone](#states-1) | |

- An item with neither title nor file name is "the item" in these: "Couldn't move the
  item to the Trash".
- A failure's toast takes the place of whatever toast shows, as any newer toast does.
- **An action that fails after its Undo was pressed says nothing**, and neither does
  that Undo: the item is where the user wanted it. An Undo says that it failed only
  when the action it undoes was carried out.
- Nothing is tried again by itself, and nothing is kept for when the library is back,
  as for an edit.

### Who sees what

A control a role does not allow is absent
([interaction.md](interaction.md#what-a-role-cannot-do-is-not-shown)).

| | May not triage (a viewer) | May triage (an editor) | May also delete for good (an admin) |
|---|---|---|---|
| Move to Trash, Mark as Triaged, their keys and toasts | Absent; the keys do nothing | Yes | Yes |
| The Trash in the sidebar, Restore | Absent | Yes | Yes |
| Delete Permanently…, Empty Trash…, Delete in the Trash | Absent | Absent; Delete in the Trash does nothing | Yes |
| An item in the Trash, met in the viewer | [This Item Is Gone](#states-1) | In the Trash, with Restore | The same |

What an editor's Trash lacks is drawn in
[trash-states](mockups/gnome/trash-states.png) (5). The tests are the shell's abilities `triage` and `delete_for_good`
([core.md](core.md#an-items-state)), which follow a change of role at once: the
buttons, the menus' sections and the sidebar's row come and go with them.

## Selecting

Pictures: [selection](mockups/gnome/selection.png),
[selection-actions](mockups/gnome/selection-actions.png),
[selection-narrow](mockups/gnome/selection-narrow.png),
[selection-sensitive](mockups/gnome/selection-sensitive.png),
[selection-trash](mockups/gnome/selection-trash.png).

Acting on many items at once: the HIG's selection mode, in the grid of a place or of a
search. The rules every app shares are in [interaction.md](interaction.md#a-selection)
(owner, 2026-12-28, decisions
[0108](../decisions/0108-a-selection-is-made-of-items.md) to
[0117](../decisions/0117-the-library-tells-an-admin-of-a-trash-they-do-not-see-all-of.md)).
Designed by `design-gnome-selection`. **Built by `gnome-selection-mode`**: entering and
leaving, the header, the tiles, and the pointer and keys but F9 and Ctrl+T
(`grid/selection.rs`, `grid/view.rs`, `grid/tile.rs`, `selection_header.rs`,
`window.rs`). **Built by `gnome-selection-actions`**: the action bar with Mark as
Triaged, Move to Trash, Restore and Delete Permanently…; the same in a selected tile's
menu and on Delete and Ctrl+M; what follows, Ctrl+Z, the failures and the two cases of
[More items than have an Undo](#more-items-than-have-an-undo) that these actions have
(`action_bar.rs`, `selection_actions.rs`, `toasts.rs`, `item_states.rs`). **Built by
`gnome-sensitive`**: More Actions and [marking sensitive](#marking-sensitive). **Built
by `gnome-selection-details`**: the Details button, F9, Ctrl+T and the
[tags of the details](#the-details-of-a-selection) (`selection_details.rs`,
`selection_edits.rs`, `tag_entry.rs`, `window.rs`). **Not built**: the details' fields,
which wait for `gnome-selection-fields`; Add to Collection, Remove From Collection,
Move to Start and End, Combine and Play. [Not confirmed](#not-confirmed) lists what the
design leans on without a source.

The selection is the core's ([core.md](core.md#a-selection)): the grid view's
`GtkSelectionModel` is the app's own, holds nothing, and answers GTK from the core's
grid ([gnome.md](gnome.md#grid)). Everything below is offered to someone who may act
on a selection: someone who may triage, may edit items or may delete for good, as built
(`selection::may_select`). Someone who may reshape joins them when the core has that
ability (not built). For a viewer none of it shows and none of its keys does anything.

### Entering and leaving

Out of the mode a click opens an item, as in M2. Any of these begins selecting:

| Do this | And |
|---|---|
| Ctrl+click a tile | It is selected |
| Shift+click a tile | Every tile from the focused one to it is selected |
| Drag from between the tiles, or from beside or beneath them | A rubber band: every tile it covers enough of is selected ([selection](mockups/gnome/selection.png) (6)) |
| Space | The focused tile is selected |
| Shift with an arrow, Home, End, Page Up or Page Down | The tiles the focus passes are selected |
| Ctrl+A | Everything in the grid is selected |
| The tile's menu, Select | That tile is selected. A long press opens the menu on a touch screen, so this is the way in by touch at any width ([selection-narrow](mockups/gnome/selection-narrow.png) (3)) |
| The header's Select Items button, at 500 sp and wider ([selection-actions](mockups/gnome/selection-actions.png) (1)) | The mode begins with nothing selected |

- A tag's folder tile takes none of these: Ctrl+click and Shift+click on one do nothing, a
  rubber band and a range pass over it, and its menu has no Select. At the top level of
  Tags, where there are only folder tiles, nothing begins selecting. A collection's
  folder tile is selected among its own kind
  ([Selecting collections](#selecting-collections)), and what this section says of a
  folder tile holds for it while items are selected.
- **It ends** with Escape, with Cancel in the header, when the last selected tile is taken
  out again, by a click, Space or the viewer's taking its item out of the grid
  ([decision 0213](../decisions/0213-selecting-ends-with-the-last-item-taken-out.md); begun
  by Select Items, the mode waits for the first tile), when an action of the action
  bar or of a selected tile's menu is taken (an
  [edit in the details](#the-details-of-a-selection) does not end it, nor does
  [playing the selection](#starting-one)), with a
  new search (the mode offers no way to start one), and with leaving the place: a
  sidebar row, the path bar, Alt+Up, Back and Forward all work, and take the selection
  with them without asking. An action that asks first ends it when the question is
  answered with the action; Cancel there leaves the mode and the selection as they
  were. It ends too when the person's role stops allowing every action of a
  selection (`me_changed`), as everything a role cannot do goes at once.
- **It lasts** through a reload (Ctrl+R, the New Items pill, the grid's own after a
  change), a new tile size (Ctrl+Plus and Ctrl+Minus) and a resized window.
- The selection is one grid's. Coming back to a place through Back shows it with
  nothing selected.

### The header while selecting

The content header shows these and nothing else
([selection](mockups/gnome/selection.png) (1 to 3)):

| Part | Widget | Icon, tooltip, copy |
|---|---|---|
| Sidebar button, only under 700 sp | As out of the mode | |
| Select All | `GtkButton` with the label "Select All"; under 500 sp an icon | `edit-select-all-symbolic`, "Select All" |
| Title | `AdwWindowTitle` | "12 Selected"; "1 Selected"; with nothing selected, "Select Items". Digits are not grouped, as the grid's count is not |
| Cancel | `GtkButton` with the label "Cancel" | |
| Window controls | The header bar's own | |

- Add, the search entry and its button, the scope switch and View Options are away
  until the mode ends. Files can still be added by Ctrl+O, a drop and a paste, and
  their upload goes on; what is added is not selected.
- The row above the grid stays: the path leads out of the place, and out of the mode.
- Select All selects everything in the grid, the items not loaded included, and the
  title gives the grid's count: "1204 Selected"
  ([selection-actions](mockups/gnome/selection-actions.png) (4)). Tiles clicked after it
  are taken out again and the count goes down. There is no Select None: Escape leaves
  the mode, and that is how a selection is dropped.
- While the app is still learning which items a range covers
  ([interaction.md](interaction.md#a-selection)) the title already counts them. When
  the grid changed under a range so that the app cannot tell what it covered
  (`SelectionState::range_lost`, [core.md](core.md#a-selection)), the tiles it had
  not loaded are no longer selected, the count goes down, and a toast says "The
  library changed, so some items are no longer selected".

### Tiles while selecting

- **Every item's tile shows a mark** at its top start, 6 sp in from the corner: a ring
  22 sp across over a faint dark disc when the tile is not selected
  ([selection](mockups/gnome/selection.png) (5)), and filled with the accent colour,
  holding `object-select-symbolic`, when it is (4). A selected tile's well also has a
  2 sp ring in the accent colour. Out of the mode no tile shows a mark.
- The kind's badge stays at the bottom start and the sensitive badge at the top end.
- Folder tiles show no mark and are dimmed to half their opacity while items are
  selected: they take no click then. From M3 a collection's folder tile can be
  selected itself, in place of items ([Selecting collections](#selecting-collections)).
- The mark is part of the tile, not a button of its own: the whole tile is the target.
- A tile's accessible description says "Selected" or "Not selected" while the mode
  lasts.

### Pointer and keys while selecting

| Do this | With |
|---|---|
| Select a tile, or take it out again | A click or a tap; Ctrl+click; Space on the focused tile |
| Select from the focused tile to this one | Shift+click |
| Select what a rubber band covers | A drag that begins off the tiles |
| Move the focus without selecting | Arrow keys, Home, End, Page Up, Page Down |
| Select what the focus passes | Shift with those keys |
| Select everything | Ctrl+A; Select All |
| Look at the focused item | Enter; Alt+Enter with the details shown. A middle click on a tile |
| The tile's menu | Right-click; a long press; Shift+F10 or the Menu key |
| Move the selection to the Trash; in the Trash, for an admin, delete it for good, after asking | Delete |
| Mark the selection as triaged, in the Inbox | Ctrl+M |
| Leave the mode | Escape; Cancel |

- **A click toggles and does not open** ([decision
  0113](../decisions/0113-a-plain-click-toggles-a-tile-while-items-are-selected.md)).
  The tile's own `GtkGestureClick` does it, as it opens the item out of the mode. The
  focus moves to the tile clicked. A double-click toggles the tile once, and does not
  open it (owner, 2026-12-31).
- **A range adds.** Shift+click, Shift with a movement key and a rubber band add to
  what is selected and take nothing out. A range runs in the grid's order, over the
  tiles between its ends, loaded or not; folder tiles and the fillers after them are
  passed over.
- **The rubber band** is the grid view's own (`enable-rubberband`), and scrolls the
  grid when it reaches an edge. It begins only where there is no tile: in a gap, in
  the margin, or beneath the last row. It takes a tile when it
  covers at least a fifth of the tile's width and a fifth of its height, so that a tile it
  only brushes is left (owner, 2027-01-01). The wells of the tiles it takes, and no others,
  are tinted as it goes, and they get their marks when it is released (owner, 2026-12-31);
  one that took nothing does not begin the mode. A drag that begins on a tile does nothing here,
  and is kept for [dragging](#dragging), which selects the tile and carries the
  selection. A
  touch screen has no rubber band: a drag there scrolls.
- **Looking at an item** opens the viewer over the grid as always, on Enter and a
  middle click. Coming back, the mode and the selection are as they were. What the
  viewer does, it does to the item it shows, never to the selection; an item it takes
  out of the grid (moved to the Trash, say) is out of the selection too.
- **Typing does not start a search**, and Ctrl+F and Shift+Ctrl+F do nothing: a new
  search would end the selection. Escape first.
- F9 shows and hides [the details of the selection](#the-details-of-a-selection)
  while the mode lasts, at every width, and Ctrl+T puts the focus in their tag entry,
  showing them first when they are hidden. In a narrow window the sidebar is then
  opened by its header button alone. In the Trash, and for someone who may not edit
  items, there are no such details: F9 does what it does out of the mode and Ctrl+T
  nothing.
- **These keys are the grid's.** Delete, Ctrl+M, Space, Ctrl+A, Enter and Shift with
  a movement key act on the selection, as this table says, while the focus is in the
  grid. With the focus in the details they are the details' own: a chip's, a row's or
  an entry's. Escape there puts back a row that was typed in, or empties a tag entry
  with text in it, and with nothing typed leaves the mode; F9, Ctrl+T and Ctrl+Z work
  from both. The end of the mode empties both tag entries, so that a part of a name
  never becomes a tag by itself; a change of the selection keeps their text.
- Delete and Ctrl+M do not repeat while held, as for one item, and do nothing with
  nothing selected.
- Ctrl+C copies the focused tile's item, as out of the mode, whatever is selected: a
  selection is not put on the clipboard.

### The action bar

A `GtkActionBar` at the foot of the content, revealed while the mode lasts
([selection](mockups/gnome/selection.png) (7 to 9)). Its buttons carry a label at
500 sp and wider and an icon with a tooltip under that; they are unavailable while
nothing is selected, and while "everything" cannot be named yet (a collection whose kind
is not read).

| Where | At the start | At the end |
|---|---|---|
| The Inbox, and a search of it while its scope is the Inbox | Mark as Triaged (`object-select-symbolic`) | Move to Trash (`user-trash-symbolic`); More Actions |
| Any other grid but the Trash's | | Move to Trash; More Actions |
| The Trash | Restore, which keeps its label at every width | For an admin, Delete Permanently…, in the `destructive-action` style, which keeps its label too |

- **More Actions** is a `GtkMenuButton`, `view-more-symbolic`, whose menu opens
  upwards ([selection-actions](mockups/gnome/selection-actions.png) (5)): Mark as
  Sensitive and Mark as Not Sensitive, each present as
  [Marking sensitive](#marking-sensitive) says; and, in a section of its own above
  them, for someone who may reshape, Combine Into One Item (Ctrl+J)
  ([Combining](#combining)).
- Mark as Triaged is offered where a tile offers it, for the reason a tile gives
  ([Where the actions are](#where-the-actions-are)): the grid does not say which items
  are in the Inbox.
- **Details**, for someone who may edit items and not in the Trash: a
  `GtkToggleButton` at the end, before More Actions, `sidebar-show-right-symbolic`,
  labelled "Details" at 500 sp and wider, tooltip "Details (F9)" ([selection-details](mockups/gnome/selection-details.png) (10)). It shows and hides
  [the details of the selection](#the-details-of-a-selection), and unlike the bar's
  other buttons it is available with nothing selected.
- Add to Collection… and, in a regular collection, Remove From Collection are at the
  bar's start ([Filing items without a drag](#filing-items-without-a-drag)).
- **Play**, at the bar's end before Details, plays the selection as a slideshow
  ([Starting one](#starting-one); [slideshow-start](mockups/gnome/slideshow-start.png)
  (2)). It is not in the Trash's bar, and the selection stays when it is taken.
- The bar takes the grid's lowest 46 sp. The grid scrolls a focused tile clear of it
  (`GtkGridView` does this itself as its view shrinks), and a toast shows above it
  while the bar is on the screen, not under an open viewer (a bottom margin by the class
  `hoard-over-action-bar` on the window's toast overlay).

### The tile's menu and the keys while selecting

- **Opened on a selected tile, the menu acts on the selection**
  ([selection-actions](mockups/gnome/selection-actions.png) (3)) and holds what the
  action bar and More Actions hold, with their keys: Mark as Triaged (Ctrl+M) where it
  is offered, Add to Collection… and Remove From Collection where they are, Move to Start and
  Move to End where [the order can be changed](#reordering), Mark as
  Sensitive, Mark as Not Sensitive, Move to Trash (Delete); in the
  Trash, Restore and, for an admin, Delete Permanently… (Delete). Open, Details, Copy
  and the two Open in Another App entries are not there: they are one item's.
- **Opened on a tile that is not selected**, in the mode or out of it, it acts on that
  tile as it always has, and ends with Select (2).
- Delete and Ctrl+M act on the selection while the mode lasts, and on the focused tile
  out of it.

### What follows a selection's action

- **The mode ends at once**, and the selected tiles on screen dim to half their
  opacity and take no click, key or menu, as one item's does
  ([selection-actions](mockups/gnome/selection-actions.png) (6)). Marking
  sensitive and unmarking dim nothing: the tiles stay.
- **When the library has answered** the grid reloads in place, without the items that
  left, with no pill; the focus stays at its position, as after one item's action.
- **Then a toast says what was done**, with the number the library changed, which can
  be fewer than were selected (7). It is an `AdwToast` with no timeout: it stays until
  its close button is pressed or another toast takes its place.

| Action | Toast | Its button |
|---|---|---|
| Move to Trash | "12 items moved to Trash"; "1 item moved to Trash" | Undo |
| Mark as Triaged | "12 items marked as triaged" | Undo |
| Mark as Sensitive | "12 items marked as sensitive" | Undo |
| Mark as Not Sensitive | "12 items marked as not sensitive" | Undo |
| Restore | "12 items restored" | Undo |
| Any of these, on more items than have an Undo ([below](#more-items-than-have-an-undo)) | The same sentence, for its usual five seconds | None |
| Any of these, when the library changed nothing | "No items were changed", for its usual five seconds | |
| Delete Permanently… | None: it asked first | |

- **Undo** puts back exactly the items the library changed
  ([interaction.md](interaction.md#a-selection)): out of the Trash, back into the Inbox,
  back to sensitive or not, back into the Trash. The grid reloads in place. Nothing is
  selected again and the mode does not come back. The toast goes when Undo is
  pressed and nothing follows it when the library put the items back; when it put
  none back, because they have changed since, "No items were changed" shows for five
  seconds.
- **Ctrl+Z** presses the Undo of the toast that shows, of one item's toast too, while
  the message shows, except in a text entry, where it is the entry's own, and under a
  dialog. It works wherever else the focus is, and on an empty page that has taken the
  grid's place.
- **One toast at a time**, as in M2: whatever toast comes next takes this one's place
  and its Undo goes with it, a toast about something else included ("10 items
  added", say; owner, 2026-12-28). The toast stays whatever is shown meanwhile,
  another place or the viewer.
- A toast for one item, taken outside the mode, is as it was: five seconds, and none
  for Restore ([What follows](#what-follows)).

### When a selection's action fails

The library changes all of it or none ([server.md](server.md#many-items-at-once)), so
after a failure every item is where it was, and the tiles are no longer dimmed.

| What happened | The toast | Button |
|---|---|---|
| The library did not answer, or failed | "Couldn't move the selected items to the Trash", "Couldn't mark the selected items as triaged", "Couldn't mark the selected items as sensitive", "Couldn't mark the selected items as not sensitive", "Couldn't restore the selected items", "Couldn't delete the selected items"; for an Undo, "Couldn't undo that" | Try Again, which sends the same again, for the same items, though the mode is over |
| The role no longer allows it | As for one item ([When it fails](#when-it-fails)) | |
| Everything in a smart collection, whose query another device has changed since (`ResultChanged`) | "This collection has changed. Select the items again." The grid reloads | None |

- A failure's toast has its usual five seconds. The one for an Undo has none: it
  stays as the toast it replaced did, so the Undo is not lost to a network that
  dropped for a moment, and Ctrl+Z presses its Try Again. That of an Undo of a move to
  the Trash goes with Delete Permanently… as the move's own toast does.
- An action whose items are all gone or already as asked is no failure: "No items were
  changed".

### More items than have an Undo

([interaction.md](interaction.md#a-selection), [decision
0119](../decisions/0119-a-change-of-more-items-than-a-request-can-name-asks-first-and-has-no-undo.md).)
The library names at most a set number of items in one request, 100,000 or more
([server.md](server.md#many-items-at-once)), and the core says how a selection stands
to it (`SelectionState::size`). No mockup shows these two: they are the dialog and the
toast drawn elsewhere, with other words.

- **Everything in a grid of more items than that** (`BeyondUndo`: Select All, less any
  tiles taken out) can be acted on, and asks first: an `AdwAlertDialog` whose heading
  is the action with the count, "Move 250000 Items to Trash?", "Mark 250000 Items as
  Triaged?", "Mark 250000 Items as Sensitive?", "Mark 250000 Items as Not
  Sensitive?", "Restore 250000 Items?", and whose body is "This is too many items to
  undo at once. Each can still be changed back by hand." The responses are "Cancel",
  the default and Escape's, and the action's own label, in no special style. The
  toast afterwards has no Undo. Delete Permanently… asks as it always does.
- **If the library changed fewer** than the limit after all, it answers their list and
  the toast has its Undo: the question was asked for nothing, and nothing is lost.
  The reverse can happen too, where a smart collection grew: then the toast has no
  Undo though nothing was asked. Whether Undo shows follows the library's answer
  (`Changed::can_undo`).
- **A selection picked by hand of more items than that** (`TooMany`: a range from the
  first tile to the last of a very large grid, say) cannot be acted on. The action
  bar's buttons and the menu's entries stay available; pressing one changes nothing,
  keeps the mode and the selection, and shows the toast "Too many items are selected.
  Use Select All, or select fewer than 100000.", with the library's number.

### The details of a selection

([selection-details](mockups/gnome/selection-details.png),
[selection-details-narrow](mockups/gnome/selection-details-narrow.png)) Designed by
`design-gnome-selection-edits` on 2026-12-28
([interaction.md](interaction.md#edits-over-a-selection), decisions
[0120](../decisions/0120-a-selection-is-edited-in-a-details-pane-beside-the-grid.md) to
[0123](../decisions/0123-title-and-description-are-not-edited-over-a-selection.md)).
For someone who may edit items, in every grid but the Trash's. **Built by
`gnome-selection-details`**: the pane and the sheet, the count, the tags, what the pane
says with nothing selected, while it cannot read and with too many items, and the tags'
toasts, failures and Undo. **Not built**: the rows of the tags only some items carry,
which wait for `gnome-selection-tags`; the Fields section, the rows' "Mixed" and
their Save button, and the toasts of a field, which wait for `gnome-selection-fields`.

**The pane.** While items are being selected, the content has an end pane 320 sp
wide, beside the grid and the action bar (1): an `AdwOverlaySplitView` whose sidebar
is at the end. The Details button of the action bar and F9 show and hide it. Whether
it is shown is kept from one selecting to the next and from one session to the next
(the settings file's `selection` / `details`, off in a new install), and it goes with
the mode. When the setting is on, the pane comes when the gesture that began the mode
is over: at once for a key, a button or a menu's Select, and for a click or a rubber
band when the pointer is released, so that the tiles do not lay out again under a
drag. Its header reads "Details" and holds the window controls while the pane is
shown, as the viewer's does. It is the grid that narrows, and no tile moves
([decision 0216](../decisions/0216-the-details-of-a-selection-shrink-the-grid-and-move-no-tile.md)):
the columns are counted for the width the grid has without the pane, so each tile keeps
its row and column and shrinks to share the width that is left, and the row at the top
stays there.

**What it holds,** scrolling as one, in the widgets of
[one item's form](#editing-the-details):

| Section | Holds |
|---|---|
| (no heading) | One line, dimmed: "12 items selected", "1 item selected" (2) |
| On All 12 Items | A chip for each tag every selected item carries (3). With one item selected the heading is "Tags" |
| On Some Items | A row for each tag only some of them carry (4); away when there is none |
| (no heading) | The entry "Add a tag" (12) |
| Fields | An `AdwPreferencesGroup` with a row for every field a person sets, in the order of one item's form: Rating, Artist, Album, Source, Created, but those the library hides, then each custom field (5 to 7) |

- There is no Title and no Description, no Collections, no Added or Changed and no
  File section: the first two are one item's
  ([decision 0123](../decisions/0123-title-and-description-are-not-edited-over-a-selection.md)),
  a selection is filed from the action bar
  ([decision 0129](../decisions/0129-a-selection-is-filed-from-the-action-bar-through-a-chooser.md)),
  and the rest describe one item.
- **Tags are in two groups,** those every item carries and those only some do
  ([decision 0217](../decisions/0217-the-details-of-a-selection-name-the-tags-only-some-items-carry.md)).
  A field shows a value only where every item holds the same. With one item selected
  that is everything it has, and the pane is still this one.
- **It follows the selection.** Each tile selected or taken out reads the summary
  again (`GridModel::summarise_selection`, [core.md](core.md#a-selection)). While it
  is read the chips are away and the rows are empty and take no change, without
  losing the focus; after a second an `AdwSpinner` shows beside the count's line. A
  read after an edit, or after another device's change, keeps what is shown until it
  answers, and a row that is being typed in keeps its text through it. When the
  selection itself changes, a row that was typed in goes back first: its text was
  typed for other items.
- **With nothing selected** the sections are away and an `AdwStatusPage` in the
  `compact` style says "No Items Selected", "Select items to edit their tags and
  fields" (8). Until the fields are built it reads "Select items to edit their tags".
- **When the summary cannot be read,** or a range made by hand could not be
  ([core.md](core.md#a-selection), rule 3): "Couldn't load the details" with "Try
  Again" (`GridModel::retry_summary`), as in the viewer.
- **More hand-picked items than a request can name**
  ([above](#more-items-than-have-an-undo)): the sections are away and the page says
  "Too Many Items Selected", "Use Select All, or select fewer than 100000".

**Tags** ([Tags in the details](#tags-in-the-details) describes the entry, its
suggestions, its keys and a new tag):

- **A tag entered is added to every selected item** at once. Its chip shows when the
  summary has been read again, since every item then carries it.
- **A row of On Some Items** holds the tag's name, "4 of 6" dimmed, and two flat buttons:
  `list-add-symbolic`, "Add to the Other 2", gives it to the rest, and
  `window-close-symbolic`, "Remove From the 4 That Have It", takes it off those that carry
  it. The rows are ordered by how many items carry the tag, most first, then by name. Six
  show, and "Show 14 More" shows the rest the library names; a change of the selection
  goes back to six.
- **Until `gnome-selection-tags` is built** there is no second group. The chips are in the
  tag entry itself under the heading "Tags", and under it is the entry "Remove a tag",
  which the next point but one describes and which that slice takes away, unless a
  selection with more tags than the library names needs it still (**Open**).
- **A chip's × removes the tag from every selected item.** The chip goes at once and
  comes back if the library refuses.
- **"Remove a tag"** is a second entry, of one line with `list-remove-symbolic` at its
  start and no chips, for a tag that only some of the selected items carry, which the
  pane does not list. It suggests the library's tags as the first entry does, without
  the offer of a new one, and takes only a suggestion: Enter with text that is no tag
  does nothing, and the text stays. Entering a tag removes it from every selected item
  that carries it and empties the entry. Enter before the suggestions have answered
  waits for them and removes the tag called so; typing on, or the end of the mode,
  forgets it. When they cannot be read the text stays, and a toast says "Couldn't
  remove “ink” from the selected items".
- Suggestions of the first entry leave out the tags shown as chips. A tag that only
  some carry is suggested, and adding it gives it to the rest.
- Backspace in the empty first entry moves to the last chip, and the chips' keys are
  one item's.

**Fields** ([A row for each type of field](#a-row-for-each-type-of-field) has the
widgets):

| The selected items hold | A typed row (text, web address, number) | Rating | A date | Yes or no; a choice |
|---|---|---|---|---|
| The same value | The value | The stars | The day | The choice |
| No value | The title alone | Five empty stars | "Not Set", dimmed | Not Set |
| Different values, or some none | The title alone, and "Mixed", dimmed, at the row's end (6) | Five empty stars and "Mixed" | "Mixed", dimmed | "Mixed" shown as the row's value; the list offers Not Set and the choices, and no Mixed |

- **A pick is saved when it is made**, for every selected item: a star, a day, a
  choice, Not Set. On a Rating that is Mixed, 0, Delete and Backspace clear it for
  all; a click on the star that is the common rating clears it, as for one item.
- **Typed text is saved by its row's Save button** (11; owner, 2026-12-28): once a
  row is typed in, it shows the entry row's own apply button at its end
  (`AdwEntryRow`'s `show-apply-button`), in the `suggested-action` style, with the
  tooltip "Save for All Selected Items". Pressing it, or Enter, saves the value for
  every selected item, and the button goes. When the focus leaves the row another
  way, by Tab, by a click or by F9, the row goes back to what the selection holds, as
  Escape puts it back, and nothing is saved: a click on a tile leaves the row, and
  what was half typed must not reach every selected item that way. This is where the
  pane differs from one item's, which has no button and saves when the focus leaves.
- **A typed row nobody typed in saves nothing.** Enter in a row that shows "Mixed"
  and was not typed in does nothing. Typed in and emptied, Enter clears the field for
  every selected item.
- Source's link button shows only while every selected item holds the same address.
- **What is not valid** (not a number, not a web address) is found when Save or
  Enter is pressed: the row takes the `error` style with the reason in a note under
  it, as [one item's](#an-edit-that-is-not-saved) does, and nothing is sent. The mark
  lasts while the focus is in the row; leaving it puts the row back, as always here.
  Nothing else of that section holds: no text is kept unsaved in a row, and none is
  sent again by leaving it.

**What follows an edit.** The mode and the selection stay, and so does the focus.
The grid reloads in place when the library has answered, and an item the edit took
out of this grid (a tag removed in that tag's own place, a search that no longer
matches) leaves it then. Picked by hand, such an item is still selected and still
counted in the header and the pane, though no tile shows it: Undo brings it back,
and the next edit or action reaches it. After Select All it is simply no longer in
the grid. A toast says what was done, with the number the library
changed, and has Undo; it stays as [a selection's toast](#what-follows-a-selections-action)
does, and the next edit's toast takes its place (9).

| Edit | Toast |
|---|---|
| A tag added | "“sketch” added to 12 items"; "“sketch” added to 1 item" |
| A tag removed | "“sketch” removed from 7 items" |
| A field set | "Artist set on 12 items" |
| A field cleared | "Artist cleared on 9 items" |
| Any of these, when the library changed nothing | "No items were changed", for five seconds, with no button |

- **Undo** takes the tag off, or gives it back to, exactly the items the edit
  changed, and puts back on each item the value its field held before
  ([decision 0122](../decisions/0122-an-edit-over-a-selection-has-an-undo.md)). The
  pane reads the summary again. Ctrl+Z presses it, with the focus anywhere but in a
  text entry, where it is the entry's own.
- **More items than have an Undo**: the edit asks first, as
  [above](#more-items-than-have-an-undo), with the headings "Add “sketch” to 250000
  Items?", "Remove “sketch” From 250000 Items?", "Set Artist on 250000 Items?" and
  "Clear Artist on 250000 Items?", and its toast has no Undo. Cancel puts a pick or
  a typed row back.
- **A failure** changes nothing. A pick goes back and a toast says "Couldn't add
  “sketch” to the selected items", "Couldn't remove “sketch” from the selected
  items" or "Couldn't change “Artist” for the selected items", with Try Again where
  that can help. Typed text is treated as a pick is: the row goes back and the same
  toast shows, whose Try Again sends the value that was typed to the items it was
  typed for, whatever is selected by then. An Undo the library refuses because the
  tag, the field or the choice is no more says "Couldn't undo that" with no button. A
  role that no longer allows it gets "You can
  no longer edit items in this library", and the pane goes.

**In a narrow window**
([selection-details-narrow](mockups/gnome/selection-details-narrow.png)): under
1000 sp the grid is too narrow to give up 320 sp, and the details are an
`AdwBottomSheet` over the lower part of the content, 45% of its height at most,
above the action bar's place, with the same contents (1). It is not modal: the tiles
above it are selected and taken out as before, and the pane follows (2). The grid has
a bottom margin as tall as the sheet, so its last rows scroll clear of it. The sheet
is dragged down or closed with F9 or the Details button; Escape in it puts back a
typed row or empties a tag entry, and with nothing typed leaves the mode. The 45%
holds for each of its pages, which scroll past it; the drag handle is above it. A row
that takes the focus is
scrolled into view, and a popover may reach over the grid, as in
[the viewer's sheet](#editing-in-the-narrow-sheet).

### Marking sensitive

([selection-sensitive](mockups/gnome/selection-sensitive.png)) For someone who may
triage and sees sensitive items on this computer
([interaction.md](interaction.md#marking-sensitive), decisions
[0215](../decisions/0215-marking-sensitive-is-offered-only-where-sensitive-items-show.md)
and [0115](../decisions/0115-a-tile-shows-that-its-item-is-sensitive.md)). Nobody else
is shown any of the entries.

**Where:** for one item, the tile's menu (2) and the viewer's item menu (3); for a
selection, More Actions (4) and the menu of a selected tile. It has no key and no
button in the viewer's header. In the Trash, and in the Trash's viewer, it is not
offered.

**Which entry shows:** for one item, Mark as Sensitive, or on a sensitive item Mark as
Not Sensitive. For a selection, Mark as Sensitive unless every selected item is known to
be sensitive, and Mark as Not Sensitive unless every one is known not to be. After
Select All, and once a range has covered tiles that were not loaded, both: the app then
knows those items only by name.

**What follows.** Nothing is asked. The items stay where they are; each sensitive item's
tile carries the badge (1) and the viewer's header the mark (3), so what was done shows.
A toast follows with Undo (5): for one item "“hands-ref-07.png” marked as sensitive" or
"“hands-ref-07.png” marked as not sensitive", for five seconds; for a selection as
[above](#what-follows-a-selections-action). A failure says "Couldn't mark
“hands-ref-07.png” as sensitive", or the selection's sentence, with Try Again.

**When sensitive items stop being shown here**, by the switch or by an admin, the
entries go, and so does a standing toast of a mark that has Undo or Try Again. A mark
answered after that says what it did without a button.

**The switch** is in [Preferences](#preferences).

Built (`item_states.rs`, `selection_actions.rs`, `action_bar.rs`, `grid/tile.rs`,
`grid/tile_menu.rs`, `viewer/`): the entries, the tile's badge and the viewer's mark,
the toasts, which lose their button or go as sensitive items stop showing, and the
failures. More Actions holds these entries alone so far, and is there while one of them
is offered. The tile tells a screen reader "Sensitive". Seen under a nested compositor;
the selection's two cases of
[More items than have an Undo](#more-items-than-have-an-undo) by their tests alone.

### Combining

([pages-combine](mockups/gnome/pages-combine.png)) Designed by `design-gnome-pages`
on 2026-12-28 and not built ([interaction.md](interaction.md#combining), [decision
0165](../decisions/0165-combining-keeps-the-first-item-and-moves-the-others-to-the-trash.md)).
For someone who may reshape, in every grid but the Trash's.

**Where:** Combine Into One Item, the first entry of More Actions (1) and of the menu
of a selected tile, in a section of its own. It is unavailable with fewer than two
items selected. Its key is Ctrl+J, shown beside the entry, which acts wherever the
selection's other keys do and does nothing with fewer than two items selected or for
someone who may not reshape. It has no button of its own in the bar.

**What it does**, at once and without asking:

- The mode ends. The first selected tile, in the grid's order as it is shown, stays
  as it is; the other selected tiles on screen dim, as tiles on their way to the
  Trash do (2).
- When the library has answered the grid reloads in place without the others, and
  the tile that stayed carries the badge of an item of several pages with its new
  count (3). The focus is on it.
- A toast says "12 items combined into one" (4), with Undo and no timeout, as
  [a selection's toast](#what-follows-a-selections-action) is. The number is the
  items the library combined, the one that stayed included. When fewer than two of
  the selected items were still there to combine, nothing is changed and the toast is
  "No items were changed".
- **Undo** (Ctrl+Z) restores the others from the Trash and takes what the item
  gained from them out of it again: their pages, and the tags and places in
  collections. The pages of an item that has left the Trash since stay
  ([interaction.md](interaction.md#combining)). The grid reloads in place. When the library put nothing back, because the items have changed since,
  "No items were changed" shows for five seconds.
- The others are in the Trash until it is emptied, each as the item it was (5):
  Restore brings one back beside the combined item.

**More pages than one item holds.** The core knows the most an item holds
(`ITEM_PAGES`, [core.md](core.md#an-items-pages)). With more items selected than that,
after Select All included, the entry stays available and pressing it changes
nothing, keeps the mode and the selection and shows the toast "Too many items to
combine. An item holds at most 2000 pages.", with the library's number. The library
refuses the same way when the items are fewer and their pages too many, and the same
toast shows, the mode being over by then.

**When it fails:** "Couldn't combine the selected items", with Try Again, and the
other rows of [When a selection's action fails](#when-a-selections-action-fails).

### A selection in the Trash

([selection-trash](mockups/gnome/selection-trash.png)) The Trash's grid selects as any
other does. Its action bar has Restore and, for an admin, Delete Permanently… (1).

- **Restore** acts at once, and its toast, "12 items restored", has Undo, which moves
  those items back to the Trash (4).
- **Delete Permanently…** asks first (2): an `AdwAlertDialog`, heading "Permanently
  Delete 12 Items?" ("Permanently Delete 1 Item?"), body "They will be removed from the
  library with their files. This can't be undone.", and the responses "Cancel", the
  default, and "Delete" in the `destructive` style, its keys guarded as
  [one item's question](#delete-permanently) is. After Select All the count is the
  grid's. A toast of an earlier move to the Trash, still showing, goes with its Undo.
- **The library then deletes them in the background**, a batch at a time, as it
  empties the Trash ([server.md](server.md#trash)). The row above the grid shows the
  progress where Empty Trash… is, for this and for an emptying alike (3): an
  `AdwSpinner` and "Deleting… 500 of 2140", or "Deleting…" until the first batch is
  counted, and throughout when the library gives no figures, as it does when every
  item deleted is sensitive ([server.md](server.md#trash)). This replaces M2's
  "Emptying…", since the library's job does not say which of the two it is.
- **The tiles meanwhile.** The mode ends when "Delete" is pressed and the tiles dim
  until the library has taken the request. Then they are ordinary tiles of the Trash
  again, since they are still in it: each can be opened, and restored, which keeps
  it. They leave as their batch is deleted, the grid reloading in place.
- Everything [Empty Trash](#empty-trash) says of its progress, of quitting meanwhile
  and of its two failures holds here, with two changes of copy. A request the library
  did not take says "Couldn't delete the selected items". A deletion or an emptying
  that began and then failed says "Some items in the Trash could not be deleted",
  for the reason the progress reads "Deleting…".
- **When the library's work ends**, well or not, the Trash's grid reloads in place,
  so the row and the page beneath it are right though the last items deleted were
  ones this computer does not show ([core.md](core.md#a-selection)).

### Selecting in a narrow window

([selection-narrow](mockups/gnome/selection-narrow.png)) At 360 sp:

- **The header** (1) is the sidebar button, Select All as an icon, the title and
  Cancel. "1204 Selected" fits; the title is what is cut if it must be.
- **The action bar** (2) holds icons: Mark as Triaged, Move to Trash, More Actions. In
  the Trash "Restore" and "Delete Permanently…" keep their labels and fit side by
  side; the row above the grid shows Empty Trash… and not the count, as it does out
  of the mode ([The narrow window](#the-narrow-window)).
- **The way in** is the tile's menu, on a long press (3): the header has no Select
  Items button under 500 sp. With a keyboard, Space and Ctrl+A work at any width.
- **The questions** float over the window, their buttons one above the other when
  they do not fit ([The narrow window](#the-narrow-window)).
- **The toast** (4) is as wide as the window allows, above the action bar when there
  is one; its title is cut before its button.

### What M2 left for this

- No button is drawn on a tile (owner, 2026-12-23): the corner M2 left free is the
  selection mark's.
- The tile's menu, Delete and Ctrl+M act on a selection through the same entries and
  keys as on one tile.
- The toast gives a count where one item's gives a name, with the same Undo.

## An item's pages

Pictures: [pages-grid](mockups/gnome/pages-grid.png),
[pages-narrow](mockups/gnome/pages-narrow.png) (3 to 5). Designed by
`design-gnome-pages` on 2026-12-28 and not built
([interaction.md](interaction.md#an-item-of-several-pages), decisions
[0164](../decisions/0164-an-items-pages-are-a-grid-of-their-own.md),
[0166](../decisions/0166-pages-are-split-out-as-separate-items-or-as-one.md),
[0168](../decisions/0168-a-page-joins-its-item-once-it-is-ready.md) and
[0170](../decisions/0170-a-page-leaves-its-item-by-the-trash.md)); nothing here has
been seen with the real widgets.

Every page of one item, as tiles, in order: where a page is jumped to, and where
someone who may reshape puts pages in order, adds them, splits them out and moves
them to the Trash. It is the third page of the window's `AdwNavigationView`, pushed
over the viewer by the [page count](#pages), All Pages or Ctrl+G, and popped back to
it. It is dark as the viewer is (the class `hoard-viewer`), with an ordinary header
bar above the grid, not over it.

Everything said below of reshaping is for someone who may reshape, outside the
Trash. For anyone else, and for an item in the Trash, the page shows the tiles, opens
them and copies them, and nothing more: no Add Pages, no Select Pages, no drag, and a
menu of Open, Copy and the two Open in Another App entries.

### Its header

| Part | Widget | Icon, tooltip, copy |
|---|---|---|
| Back | A button of the page's own, as the viewer's | `go-previous-symbolic`, "Back" (1) |
| Add Pages | `GtkButton` | `list-add-symbolic`, "Add Pages" (2) |
| Title | `AdwWindowTitle` | The item's title, or its file name; under it "12 pages" (3) |
| Adding Files, only while files are being added | The header's upload button of a narrow window ([Progress](#progress)), here at every width, since this page has no sidebar | Its ring, "Adding Files" |
| Select Pages, at 500 sp and wider | `GtkButton` | `selection-mode-symbolic`, "Select Pages" (4) |
| Window controls | The header bar's own | |

There is no search and no View Options: pages have one order, their own. Ctrl+Plus
and Ctrl+Minus change the tile size, which is the window's.

### Its tiles

A `GtkGridView` over the item's pages, all of them loaded, with the library's tiles,
sizes, gaps and margins ([Tiles](#tiles)).

- A tile shows its page's thumbnail as a grid's tile shows its item's, or the page's
  kind's icon when it has none.
- **The page's number** is a badge at the bottom start, in tabular figures (5). A
  video's or a sound's length and an animation's mark are a badge at the bottom end.
- When the page opens, the focus is on the tile of the page the viewer showed, and
  the grid is scrolled to it.
- A tile's accessible name is "Page 3", with the page's kind.

### Pointer and keys

| Do this | With |
|---|---|
| Show a page in the viewer | A click; Enter |
| Back to the viewer, at the page it showed | Escape; the back button; Alt+Left; the mouse's back button; a sideways swipe |
| Move the focus | Arrow keys, Home, End, Page Up, Page Down |
| The tile's menu | Right-click; a long press; Shift+F10 or the Menu key |
| Copy the focused page | Ctrl+C |
| Larger, smaller tiles | Ctrl+Plus, Ctrl+Minus |
| Move the focused page, or the selected pages, one place earlier or later | Ctrl+Shift+Left, Ctrl+Shift+Right |
| Move them to the start, to the end | Ctrl+Shift+Home, Ctrl+Shift+End |
| Move a page, or the selected pages, anywhere | Drag a tile to where they should go |
| Select pages | As in any grid ([Entering and leaving](#entering-and-leaving)): Ctrl+click, Shift+click, a rubber band, Space, Shift with a movement key, Ctrl+A, Select in the tile's menu, the Select Pages button |
| Move the focused page, or the selected pages, to the Trash | Delete |
| Add pages | The Add Pages button; files dropped on the page; Ctrl+V |
| Undo a split or a move to the Trash | Ctrl+Z, while its toast shows |

- F9 and Ctrl+T do nothing here: a page has no details and no tags of its own.
- Opening a tile pops this page, so Back from the viewer is then the library's grid,
  not this one.

### Putting pages in order

- **A drag** begins on a tile (a `GtkDragSource` on it, carrying the pages within the
  app only) and shows the tile's picture under the pointer, with a count when
  several pages are dragged. While it is over the grid, a 2 sp line in the accent
  colour stands in the gap where the pages would land (6), and the grid scrolls when
  the pointer nears its top or bottom edge. Dropping moves them there. Escape, or a
  drop outside the grid, leaves the order as it was.
- **Dragging a selected tile drags every selected page**; they land together, in the
  order they had. Dragging a tile that is not selected drags that page alone and
  leaves the selection.
- **The keys** move the focused page, or in the mode the selected pages together,
  and the focus goes with them, so a page is walked to its place by holding the
  chord.
- **The tile's menu** has Move to Start, Move Earlier, Move Later and Move to End,
  each absent where it would change nothing. It is the way by touch, where a long
  press opens the menu and a drag scrolls.
- **It is saved as it is made.** The tiles take their new order and numbers at once.
  Nothing says that it worked and it has no Undo: the page is moved back. A move
  that the library refuses or does not answer goes back, with the toast "Couldn't
  move the pages" and Try Again where that can help.
- When the first page changes, the item's tile in the library, its kind and what the
  File rows of its details say follow, as the library answers them.

### The tile's menu

| Section | Entries |
|---|---|
| The page | Open; Copy (Ctrl+C); Open in Another App…; Open Original in Another App…, for a page that has one |
| Its place | Move to Start; Move Earlier (Ctrl+Shift+Left); Move Later (Ctrl+Shift+Right); Move to End |
| Leaving the item | Split Into Its Own Item; Move to Trash (Delete) |
| | Select |

- The third section is absent on the only page of an item of one page: an item keeps
  a page.
- **Opened on a selected tile, in the mode, it acts on the selection** and holds the
  four moves, Split Into Separate Items, Move to a New Item and Move to Trash, each
  available as the [action bar's](#selecting-pages) is.

### Selecting pages

The mode of [Selecting](#selecting), on this grid: the same ways in, the same marks
on the tiles (7), the same header of Select All, "3 Selected" (or "Select Pages" with
none) and Cancel, the same click that toggles, range that adds and rubber band.
Enter and a middle click still open the focused page. It ends with Escape, with
Cancel, when an action is taken, and with leaving this page. The selection is the
app's: every page is loaded, so nothing is read for it.

The action bar (8):

| At the start | At the end |
|---|---|
| Split Into Separate Items; Move to a New Item | Move to Trash (`user-trash-symbolic`) |

- Under 500 sp the end holds Move to Trash as an icon and More Actions
  (`view-more-symbolic`), whose menu holds the two at the start.
- All three are unavailable with nothing selected. **Move to a New Item** is
  unavailable with one page selected, where it is what Split Into Separate Items
  does. Move to a New Item and **Move to Trash** are unavailable with every page
  selected: the item keeps a page, and all of an item goes to the Trash as the item,
  from the viewer or the library's grid. **Split Into Separate Items** with every
  page selected leaves the first page as the item: the core leaves it out of what
  it asks, since the library refuses a split that would leave an item no page.

### What follows

- **The mode ends at once** and the pages on their way dim and take no click, key or
  menu. When the library has answered they are gone and the others close up and take
  their new numbers. When only one page is left, the page count goes from the viewer
  with it.
- **Then a toast says what was done**, with Undo and no timeout, as
  [a selection's toast](#what-follows-a-selections-action) is (9):

| Action | Toast |
|---|---|
| Split Into Separate Items; Split Into Its Own Item | "3 pages split into 3 items"; "1 page split into its own item" |
| Move to a New Item | "3 pages moved to a new item" |
| Move to Trash | "3 pages moved to Trash"; "1 page moved to Trash" |

- **Undo** puts the pages back and removes the items the action made: at the places
  they had, or at the item's end when its pages have been put in another order
  since ([interaction.md](interaction.md#an-item-of-several-pages)). When every
  page came back nothing follows; when some did, "2 of 3 pages put back" shows for
  five seconds; when none did, "No pages were put back".
- **The new items** are in the library as any item is: in the places the item is in,
  filed straight after it in its collections, and beside it in a grid ordered by
  when items were added. The toast does not lead to them.
- **A failure** changes nothing and the pages are no longer dimmed: "Couldn't split
  the pages", "Couldn't move the pages to a new item", "Couldn't move the pages to
  the Trash" or, for an Undo, "Couldn't undo that", each with Try Again where that
  can help; the Undo's stays as the toast it replaced did. A role that no longer
  allows it gets "You can no longer reshape items in this library", and everything
  that reshapes goes from the page.

### Adding pages

- Adding pages is for someone who may reshape and may edit items, which adding any
  file needs; no role today has one without the other.
- **Add Pages** opens the system's file chooser (`GtkFileDialog`, several files,
  titled "Add Pages", accept button "Add"), with the filters and the starting folder
  of [Add Files](#the-add-button-and-its-menu). Files and folders **dropped** on this
  page are added as pages too, under the overlay "Drop to Add 3 Pages" ("Drop to Add
  Pages" when the count is not known), and so is what **Ctrl+V** pastes. In the
  viewer, a drop and a paste add items, as everywhere: only Add Pages… in the item
  menu adds pages from there.
- The app puts the files in the order of their names, numbers as numbers
  ([Add as One Item](#add-as-one-item)), a dropped folder's files where the folder
  falls, and they join the item at its end in that order, whichever the library has
  ready first.
- **They are files being added**, in the upload list like any other
  ([Progress](#progress)): on this page under the header's Adding Files button, and
  in the library at the foot of the sidebar. The viewer shows no progress, for these
  as for files dropped on it; the batch's toast says when they are in.
- **No tile stands for a page that has not joined**
  ([decision 0168](../decisions/0168-a-page-joins-its-item-once-it-is-ready.md)).
  Each appears at the end of the grid when its file is read, converted if need be,
  and its thumbnail made, and those before it have joined or been refused; the title's count and the viewer's page count rise with it.
  A file the library refuses adds nothing, and its row in the list says why.
- **More pages than an item holds:** when the files chosen would take the item past
  the most it holds, none is sent and a toast says "Too many pages. An item holds at
  most 2000.", with the library's number. The app counts the pages it knows; the
  library counts those still pending too, and when it is the one to refuse, every
  row of the batch fails with "Couldn't be added: the item holds as many pages as it
  can".
- **When the library does not take them** for another reason, every row of the batch
  fails with its reason: "Couldn't be added: the item is in the Trash", "Couldn't be
  added: the item is gone", or what any failed file says. Try Again is offered only
  where it can help.
- When a batch that added pages has finished, its toast is "3 pages added", with
  Show when every page went to one item, which opens that item at the first of them
  ([When a batch has finished](#when-a-batch-has-finished)). A batch that added
  items as well says both, "10 items and 3 pages added", and its Show goes to the
  New Items as for items alone. The desktop notification says what the toast says.

### In a narrow window

([pages-narrow](mockups/gnome/pages-narrow.png) (3 to 5)) At 360 sp the header is
Back, Add Pages, the title, cut if it must be, and the window controls; Select Pages
is the tile's menu's Select, on a long press, and Space and Ctrl+A with a keyboard.
The grid has the columns the library's has at that width. The action bar holds Move
to Trash and More Actions. The toast is above the action bar when there is one.

### When the item changes elsewhere

The tiles follow the item as the library holds it: a page another device added,
moved or took out shows in place, with no pill. A page that left the item leaves the
selection, and a drag in hand is given up when the order changes under it. When the
item itself is gone, or in the Trash, the page says so as the viewer does
([States](#states-1)) and Back returns to the viewer, which says the same.

## A slideshow

Pictures: [slideshow-start](mockups/gnome/slideshow-start.png),
[slideshow-playing](mockups/gnome/slideshow-playing.png),
[slideshow-options](mockups/gnome/slideshow-options.png),
[slideshow-states](mockups/gnome/slideshow-states.png),
[slideshow-narrow](mockups/gnome/slideshow-narrow.png). Designed by
`design-gnome-slideshow-playing` on 2026-12-29 and not built
([interaction.md](interaction.md#a-slideshow), decisions
[0190](../decisions/0190-a-slideshow-plays-on-a-page-of-its-own.md) to
[0195](../decisions/0195-a-smart-collection-can-be-a-soundtrack.md)). This is
an unsaved slideshow of one view. [Saved slideshows](#saved-slideshows) and
[layouts](#layouts) of several views follow.

### Starting one

Play Slideshow is in four places
([slideshow-start](mockups/gnome/slideshow-start.png)), for anyone who may view; the
action bar's is there for whoever [has the mode](#selecting), which a viewer does
not. In each it plays at once, with nothing asked.

| Where | What it is | Plays |
|---|---|---|
| The content header (1), at 500 sp and wider, before Select Items | `GtkButton`, `media-playback-start-symbolic`, tooltip "Play Slideshow (F5)" | The place or the search shown, from its first item |
| View Options, under 500 sp (5) | A button across the top of the popover, with the icon and the label "Play Slideshow" | The same |
| The action bar while selecting (2) | `GtkButton` at the bar's end, before Details, `media-playback-start-symbolic`, with the label "Play" at 700 sp and wider, tooltip "Play Slideshow (F5)" | The selection, in the order the grid had its items |
| The viewer's item menu (3) | "Play Slideshow" (F5), in the section that holds Fullscreen, above it | The grid the viewer steps through, beginning at the item and the page shown |
| A collection's menu (4), on a sidebar row, a folder tile and the path bar | "Play Slideshow", after Open | That collection's own items, in the order kept for it |

- **F5** does what the button of the page in front does: in a grid it plays the place
  or the search shown; while items are being selected, the selection; in the viewer,
  from the item shown. Reload is Ctrl+R alone
  ([decision 0191](../decisions/0191-f5-plays-a-slideshow-and-reload-keeps-ctrl-r.md)).
  F5 does nothing in [the editor](#editing-a-picture), in
  [the grid of an item's pages](#an-items-pages), in the tag manager and on the
  Collections page, while a dialog is open, and on the slideshow's own page.
- **Where there is none:** the Trash, its search and its viewer; the top level of
  Tags and the Collections page, which hold no items; and the viewer of an item
  opened by itself (Show on an upload).
- **Unavailable** while there is nothing to play: the header's button while the grid
  has no items or has not yet its count, and the action bar's with nothing selected,
  as its other buttons are. A collection's menu always offers it, since a row does
  not know what the collection's grid holds; an empty one says so on
  [the page](#states-of-a-slideshow).
- **A selection of any size plays**, one too large to act on included
  (`SelectionSize::TooMany`): nothing of it is sent to the library.
- **A selection stays.** Play in the action bar does not end selecting, unlike the
  bar's other actions: leaving the show returns to the grid with the mode and the
  selection as they were. While a range is still being read
  ([The header while selecting](#the-header-while-selecting)) the show waits for it
  under its spinner.
- **The path bar's last part** has its menu for everyone now, since anyone may
  play: for someone who may neither arrange nor make collections it holds Play
  Slideshow alone. While selecting it is still the plain label.
- The tile's menu has no Play Slideshow: a tile's item is played by opening it and
  pressing F5.
- **From the viewer** the show takes over: the viewer's player stops and its
  animation rests, as when its item is left, and the item plays from its start when
  the viewer shows again. What was typed in the details and not saved is treated as
  [stepping to another item](#an-edit-that-is-not-saved) treats it. On a state page
  (an item gone, in the Trash or not loaded) Play Slideshow still plays, from the
  item's place, and the show passes that item over.

### The slideshow's page

A fourth kind of page in the window's `AdwNavigationView`, an `AdwNavigationPage`
with the tag `slideshow`, pushed over the library or over the viewer, whichever
started it, and popped to leave ([slideshow-playing](mockups/gnome/slideshow-playing.png)).
Its tree:

- an `AdwToolbarView` whose content runs under its header bar
  (`extend-content-to-top-edge`), as the viewer's does;
- its top bar, [the header](#the-slideshows-header);
- its content, a `GtkOverlay`: a `GtkStack` of two slides beneath, and over it the
  [control bar](#the-slideshows-controls), the spinner and the state pages.

It has no details pane, no side buttons, no zoom box, no page count, no version
control and no item menu.

- **It is always dark**, by the viewer's own colours and classes
  ([The viewer](#the-viewer)): the page carries `hoard-viewer` as well.
- **It starts fullscreen** ([decision
  0190](../decisions/0190-a-slideshow-plays-on-a-page-of-its-own.md)): pushing the
  page makes the window fullscreen, and leaving the page puts the window back as it
  was, fullscreen if it was. F11 and the bar's button leave fullscreen and the show
  plays on in the window; that choice lasts until the page is left and is not
  remembered.
- **A slide** is a `GtkPicture` fitted whole into the page, never enlarged past its
  own size and never cropped, on black. A video's is its player's paintable. A sound
  shows the viewer's page for a sound: its cover or the tinted square, with its
  title under it.
- **An animation** plays as in the viewer ([gnome.md](gnome.md#images)), which
  repeats it for as long as it shows. Its slide is over at the first return to its
  first frame after the interval has passed. It is made ready at its first frame and
  begins when its transition ends; through the transition that takes it away it
  rests on the frame it had.
- **The stack** holds the slide shown and the slide that follows, and turns from one
  to the other by its own transition (`GtkStackTransitionType`):

  | Transition | Is | Lasts |
  |---|---|---|
  | None | `none` | |
  | Crossfade | `crossfade` | 600 ms |
  | Slide | `slide-left` going on and `slide-right` going back | 400 ms |

  With the desktop's animations turned off (`gtk-enable-animations`) every transition
  is None, whatever the setting, as GTK itself does.
- **The slide that follows** is made ready while the one shown counts: a picture is
  fetched and decoded into the hidden child; a video is opened and held at its first
  frame, and plays when the transition begins. A video that leaves keeps its last
  frame through the transition. A slide's time is counted from the end of the
  transition that brought it, or from when its file shows if that is later.
- **A wait** of more than a second for a slide that is not ready shows the
  `AdwSpinner` over the slide before it, as the viewer waits.
- **The screen stays awake** while the show plays: the application inhibits idling
  (`GtkApplication::inhibit` with `IDLE`) from the first slide, and lets go while the
  show is paused, on a state page, and when the page is left.
- **The library's actions are off** while the page is open, as under the viewer:
  Alt+Up, Alt+Right, Ctrl+F, Shift+Ctrl+F, Ctrl+R, Shift+Ctrl+N, Ctrl+O, Ctrl+V, the
  view options and the tile size, so that the grid under the show never changes.
- **A dialog over the page** (Preferences on Ctrl+comma, Keyboard Shortcuts on
  Ctrl+?, the soundtrack's chooser) pauses the show, the soundtrack with it, and it
  goes on when the dialog closes, if it was playing.
- **The window hidden or closed** ends the show: the page is popped and both players
  stop, as [playback stops](#background-and-quitting).

### The slideshow's header

An `AdwHeaderBar` over the top of the slide, with the viewer's gradient
([slideshow-playing](mockups/gnome/slideshow-playing.png) (1, 2)):

| Part | Widget | Icon, tooltip, copy |
|---|---|---|
| Back | A button of the page's own | `go-previous-symbolic`, "Back" |
| Title | `AdwWindowTitle` | What is played: the place's name ("All", "Inbox", a tag's or a collection's name); "Search" for a search; "Selection" for a selection. Under it the item's place in the show, "12 of 1204", digits ungrouped; nothing while the source is read |
| Window controls | The header bar's own; hidden in fullscreen | |

### The slideshow's controls

An `osd` bar at the bottom, centred, as wide as its buttons
([slideshow-playing](mockups/gnome/slideshow-playing.png) (3 to 8)):

| Part | Widget | Icon, tooltip |
|---|---|---|
| Previous | Button | `media-skip-backward-symbolic`, "Previous Slide" |
| Play or pause | Button | `media-playback-start-symbolic` "Play", `media-playback-pause-symbolic` "Pause" |
| Next | Button | `media-skip-forward-symbolic`, "Next Slide" |
| Volume | The viewer's: a `GtkMenuButton` with the mute toggle and the scale | As in the viewer; "Volume" |
| Slideshow Options | `GtkMenuButton` with [a popover](#slideshow-options) | `emblem-system-symbolic`, "Slideshow Options" |
| Fullscreen | Button | `view-fullscreen-symbolic` "Fullscreen", `view-restore-symbolic` "Leave Fullscreen" |

- Next is unavailable on the source's last slide in a show that does not repeat.
  Previous is unavailable on the source's first slide, until the show has gone round
  once: after that it goes from the first slide to the last of the pass before. A
  show started from the viewer in the middle of its grid steps back to the items
  before the one it began at, and its count says where in the grid it is.
- **Hiding.** The header, the bar and the pointer fade after three seconds without
  the pointer moving, by the viewer's rule and timer, over every kind of slide, a
  sound included. They stay while the show is paused, while the pointer is over one
  of them, while a popover is open and while keyboard focus is on one of them. A
  key that acts on the show does not bring them back; pointer movement and Tab do.
- **The volume** is one, for the slide's sound and the soundtrack together. It
  starts as the viewer's volume of this session and changes it.
- While a video or a sound plays, a thin line along the bar's lower edge fills with
  how much of it has played (7). It takes no pointer and seeks nothing.

### Slideshow Options

A `GtkPopover` from the bar's button, opening upwards, 340 sp wide: one boxed list of
rows ([slideshow-options](mockups/gnome/slideshow-options.png) (1 to 8)). Every
change applies at once and is kept ([gnome.md](gnome.md#settings)); the show plays
on behind it.

| Row | Widget | Values, and the default in a new install |
|---|---|---|
| Seconds per Slide (1) | `AdwSpinRow` | 1 to 600 in steps of 1; 5 |
| Shuffle (2) | `AdwSwitchRow` | Off |
| Repeat (3) | `AdwSwitchRow` | On |
| Transition (4) | `AdwComboRow` | "None", "Crossfade", "Slide"; Crossfade |
| Play Item Sound (5) | `AdwSwitchRow`, subtitle "The sound of videos and sounds" | On |
| Longest Video or Sound (6) | `AdwComboRow` | "No Limit", "30 Seconds", "1 Minute", "5 Minutes"; No Limit |
| Soundtrack (7) | `AdwActionRow` with the collection's name, or "None", as its subtitle and `go-next-symbolic` at its end; it opens [the chooser](#the-soundtracks-chooser) | None |

- A new interval counts from the slide shown, from when it was shown: a shorter one
  that has already passed moves on at once.
- Shuffle turned on or off keeps the slide shown, and what follows is as
  [the shared rules](interaction.md#a-slideshow) say. Transition changes the next
  turn. Play Item Sound off silences a video that is playing and moves on from a
  sound; on, it is heard from where it is.
- The popover scrolls when the window is too low for it.
- It ends with "Edit Layout…" ([Edit Layout](#edit-layout)), and for someone who
  may manage slideshows "Save Slideshow…" beneath it
  ([Saving a show](#saving-a-show)).
- When [a saved slideshow](#a-slideshows-page) plays, the rows start from its values,
  its transition and its soundtrack among them, and what is changed lasts for that
  playing alone and is not kept. A saved soundtrack that holds no sounds plays none,
  with the toast, and the slideshow is not altered.

### The soundtrack's chooser

The Soundtrack row closes the popover and opens [the chooser](#the-chooser) of
collections over the page ([slideshow-options](mockups/gnome/slideshow-options.png)
(9 to 12)). The show pauses while it is open and goes on when it closes, if it was
playing.

- Its title is "Soundtrack", its suggested button "Choose", and its first row, before
  the tree, is "No Soundtrack" (10), picked when there is none. The collection in use
  is picked and shown when it opens (12). There is no New Collection… here.
- **Smart collections are listed too**, unlike in the chooser's other uses, each
  where it is in the tree with `folder-loupe-symbolic` (11)
  ([decision 0195](../decisions/0195-a-smart-collection-can-be-a-soundtrack.md)): a
  saved search for sounds is a soundtrack that keeps itself. It plays in its saved
  sort, and a regular one in its own order, whatever order its grid was last given.
- Every collection is listed, whatever it holds: the app does not know
  which hold sounds. Choosing one that holds none plays no soundtrack, and a toast
  on the page says "“Hands” has no sounds to play" for five seconds; the row then
  reads "None", nothing is kept, and the chooser next opens on No Soundtrack.
- Choosing starts the soundtrack from its first sound when the show goes on.
  Choosing the one in use changes nothing, and No Soundtrack fades it out.
- **The soundtrack** plays through a second player with no picture
  ([gnome.md](gnome.md#video-and-audio)). It fades in over a second when the show
  starts and out over half a second when the page is left; under a slide's own
  sound it goes to a fifth of the volume over half a second and comes back up the
  same way ([decision
  0194](../decisions/0194-the-soundtrack-ducks-under-an-items-own-sound.md)).
  Whether a video has sound is what its player reports: one without plays over the
  soundtrack at its full volume.
- The soundtrack is the library's as this person sees it: a sensitive sound plays
  only for someone who is shown sensitive items here.

### Pointer and keys in a slideshow

| Do this | With |
|---|---|
| Pause or resume | Space; a click on the slide; the bar's button |
| The next slide, the one before | Right, Left; Page Down, Page Up; the bar's buttons |
| The first slide of the source | Home |
| Fullscreen, or leave it | F11; F; a double-click on the slide; the bar's button |
| Louder, quieter; mute | Up, Down, a tenth each; M |
| Leave the show | Escape; Alt+Left; the header's Back; the mouse's back button; the navigation view's back swipe |

- **Escape**, in order: closes an open popover; otherwise leaves the show. It does
  not stop at leaving fullscreen: the page leaves and the window is put back as it
  was.
- When the page opens, keyboard focus is on the slide, so every key works at once.
  Tab reaches the header and the bar. While the options or the volume are open the
  keys are theirs, but Escape and F11.
- A click pauses on the press, and the second press of a double-click resumes, so a
  double-click leaves the show playing as it was, as on a video in the viewer.
- The scroll wheel does nothing over the slide.
- Delete, Ctrl+M, Ctrl+C, F9, Ctrl+G, Ctrl+E and the viewer's other keys do nothing
  here: a show changes nothing and shows no details. Ctrl+Z still presses a toast's
  Undo.

### Leaving a slideshow

The page is popped and the window's fullscreen put back as it was.

- **Started from a grid**, played in the grid's order and not yet gone round: the
  grid is scrolled to the item last shown and the focus is on its tile, as after the
  viewer. Shuffled, after a repeat, or played from a collection's menu or a
  selection: the grid is as it was.
- **Started from the viewer**, played in the grid's order and not yet gone round:
  the viewer is at the item last shown (`GridModel::open` at its position), at its
  first page. Otherwise: the item it showed.
- **Repeat off**, after the last slide's time: the same as leaving by hand.
- Nothing is asked, and nothing offers to save the show here
  (`design-gnome-saved-slideshows`).

### States of a slideshow

([slideshow-states](mockups/gnome/slideshow-states.png)) Each is on the page in the
slide's place, an `AdwStatusPage` but for the first, with the header shown and the
bar hidden. The soundtrack is paused under each.

| State | Shows | Offers |
|---|---|---|
| The source is being read, for more than a second | An `AdwSpinner` alone (1) | Back |
| Nothing to play (2) | `image-x-generic-symbolic`, "Nothing to Play", body "“Hands” holds no items" for a collection that is empty, "There is nothing here to play" otherwise: an empty source, or one gone through with every slide passed over (sounds alone with Play Item Sound off, say) | Back |
| The source cannot be read, or three slides in a row could not be shown (3) | `dialog-warning-symbolic`, "Slideshow Paused", body the reason ([Reasons in words](#reasons-in-words)); for slides, "Some items could not be shown" | "Try Again", which reads the source again and goes on from the item it was at |
| The right to view is gone | The page is popped with everything else the role took | |
| A saved slideshow whose source is gone or whose search has mistakes, played from its sidebar menu or by a double-click | "Nothing to Play", with the line [its page](#states-of-a-slideshows-page) gives | Back |

- One slide that cannot be shown is passed over without a word.
- No sound device, or a soundtrack's sound that will not play: the show plays on
  without that sound, and nothing is said.

### A slideshow in a narrow window

([slideshow-narrow](mockups/gnome/slideshow-narrow.png)) The page is the same at
every width: the bar's six buttons fit 360 sp (1), and so does the options' popover
(2), which scrolls where the window is too low for it. The chooser is a sheet from
the bottom, as it is everywhere in a narrow window. Under 500 sp Play Slideshow is
in View Options (3) ([Starting one](#starting-one)), and under 700 sp the action
bar's Play is its icon alone.

### In Keyboard Shortcuts

The Library and Viewer sections gain "Play Slideshow" (F5), and Library's "Reload"
is Ctrl+R alone. For someone who may manage slideshows, Library gains "Rename the
Focused Slideshow" (F2) and "Delete the Focused Slideshow" (Delete) beside the
collections' own. A section Slideshow lists "Pause or Resume" (Space), "Next Slide"
(Right), "Previous Slide" (Left), "First Slide" (Home), "Fullscreen" (F11), "Volume Up"
(Up), "Volume Down" (Down), "Mute" (M) and "Stop" (Escape).

### Starting copy of a slideshow

"Play Slideshow", "Play Slideshow (F5)", "Play", "Pause", "Previous Slide", "Next
Slide", "Volume", "Mute", "Slideshow Options", "Fullscreen", "Leave Fullscreen",
"Back", "Search", "Selection", "Seconds per Slide", "Shuffle", "Repeat",
"Transition", "None", "Crossfade", "Slide", "Play Item Sound", "The sound of videos
and sounds", "Longest Video or Sound", "No Limit", "30 Seconds", "1 Minute",
"5 Minutes", "Soundtrack", "No Soundtrack", "Choose", "“Hands” has no sounds to
play", "Nothing to Play", "“Hands” holds no items", "There is nothing here to play",
"Some items could not be shown",
"Slideshow Paused", "Try Again", "Pause or Resume", "First Slide", "Volume Up", "Volume Down", "Stop".

### Saved slideshows

Pictures: [slideshows-sidebar](mockups/gnome/slideshows-sidebar.png),
[slideshows-save](mockups/gnome/slideshows-save.png),
[slideshows-one](mockups/gnome/slideshows-one.png),
[slideshows-source](mockups/gnome/slideshows-source.png),
[slideshows-states](mockups/gnome/slideshows-states.png),
[slideshows-narrow](mockups/gnome/slideshows-narrow.png). Designed by
`design-gnome-saved-slideshows` on 2026-12-29 and not built
([interaction.md](interaction.md#a-saved-slideshow),
[data-model.md](data-model.md#slideshows), decisions
[0196](../decisions/0196-a-saved-slideshow-is-the-librarys.md) to
[0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)).
"Someone who may manage slideshows" has the capability `manage_slideshows`
([auth.md](auth.md#users-and-roles)); what such a person alone is offered is absent
for everyone else.

#### The sidebar's Slideshows

A third section of the sidebar, "Slideshows", after Collections
([slideshows-sidebar](mockups/gnome/slideshows-sidebar.png) (1)).

- It holds a row for each saved slideshow, in order of name as names sort
  everywhere, with `slideshow-symbolic`. The section and its heading are absent while
  the library has no slideshow: there is nothing to add here, since a slideshow is
  saved from a show that plays. The heading has no button.
- **A click, or Enter on the focused row,** shows [the slideshow's page](#a-slideshows-page)
  as a visit, and the row is selected while that page is shown.
- **A double-click plays it at once**
  ([decision 0198](../decisions/0198-a-saved-slideshow-has-a-page-and-a-double-click-plays-it.md)),
  as its page's Play does; one with nothing to play shows
  [Nothing to Play](#states-of-a-slideshow). The first click has already shown the page, so leaving the
  show returns there. **F5** with the focus on a row plays that row's slideshow.
- **A row's menu** (2), on a right-click, a long press, Shift+F10 or the Menu key:

  | Item | For | Does |
  |---|---|---|
  | Play Slideshow | Anyone | Plays it, without showing its page |
  | Rename… (F2) | Someone who may manage slideshows | [Its dialog](#renaming-and-deleting-a-slideshow) |
  | Delete… (Delete) | The same, in a section of its own | [Its question](#renaming-and-deleting-a-slideshow) |

  F2 and Delete act on the focused row.
- Nothing is dropped on a row, and a row is not dragged: the order is the names'.
- A name too long for its row is cut with an ellipsis and shown whole in a tooltip,
  as a collection's is. The section scrolls with the sidebar.
- When another device deletes the slideshow whose page is shown, All is chosen, as
  for a collection.

#### Saving a show

([slideshows-save](mockups/gnome/slideshows-save.png)) For someone who may manage
slideshows, [Slideshow Options](#slideshow-options) ends with a button across the
popover's foot, "Save Slideshow…" (1). It closes the popover and opens a dialog over
the page; the show pauses while the dialog is open, as under any dialog.

**The dialog** (2) is an `AdwDialog`, 400 sp wide, with the heading "Save Slideshow":

| Part | Is |
|---|---|
| Name | An `AdwEntryRow`, "Name", where the focus starts, its text selected. It starts as the name of what plays: the place's, the tag's or the collection's; the query for a search; "Selection" for a selection |
| What is saved (3) | A line under it, dimmed: "Plays “Reference”, shuffled", "Plays the search “kind:video rating:>=4” in All, by Date Taken", "Plays the Inbox". The order is named only when it is not the source's own |
| Buttons | "Cancel" (Escape) and the suggested "Save" (Enter), unavailable while the name is empty or only spaces |

- **A selection** (4): the line reads "The 12 selected items will be put in a new
  collection, “Selection”, which the slideshow plays", the collection's name
  following the entry. Saving makes the collection at the top level, files the items
  into it in the selection's order and saves the slideshow. For someone who may not
  make a collection or file into one, Save Slideshow… is unavailable while a
  selection plays, with the tooltip "Saving a selection makes a collection, which you
  can't do in this library"; and while more are selected than can be filed at once
  ([Filing items without a drag](#filing-items-without-a-drag)), with "Too many
  items are selected to put in a collection". The name is checked against the
  slideshows there are before the collection is made. A collection made by a save
  that then failed keeps its name when the slideshow is saved under another.
- **A name a slideshow already has** is refused (5): a line in the error colour
  under the entry says "There is already a slideshow called “Evening wall”", the
  entry takes the `error` style until it is edited, and the dialog stays. Nothing
  here replaces a slideshow (owner, 2026-12-29). When a saved slideshow plays, Save
  Slideshow… saves another one: the saved one is changed on
  [its page](#a-slideshows-page), and its views in [Edit Layout](#edit-layout).
- **Save** puts an `AdwSpinner` in the button until the library has answered. Then
  the dialog closes, the show goes on, its header's title is the slideshow's name,
  and a toast on the page says "Slideshow saved" for five seconds.
- **Any other refusal** shows there too and the dialog stays: the reason for a name
  that is not valid; "There is already a collection called “Selection”" when a
  selection's collection cannot be made, which another name mends; "This library
  holds as many slideshows as it can"; "Couldn't save the slideshow. The library
  didn't answer", which can be tried again. When the collection was made and filing
  or saving then failed, the line says "The collection “Selection” was made, but
  the slideshow couldn't be saved", and Save tried again uses that collection.
- **The order saved** is Shuffled when Shuffle is on; the grid's sort when the grid
  was not in its place's own order when the show began; and otherwise the source's
  own ([interaction.md](interaction.md#a-saved-slideshow)).
- There is no Save Slideshow… anywhere but here: not in a grid, a menu or the
  sidebar ([decision
  0186](../decisions/0186-a-slideshow-is-a-thing-of-its-own.md): saving is a
  deliberate step).

#### A slideshow's page

([slideshows-one](mockups/gnome/slideshows-one.png)) A place of the library's page,
the core's `Place::Slideshow`: it has its row in the sidebar, its turn in Back and
Forward, and is where the app reopens when it was left there.

**The content header** holds, in place of a grid's:

| Part | Widget | Icon, tooltip, copy |
|---|---|---|
| Sidebar button, only under 700 sp | As everywhere | |
| Title | `AdwWindowTitle` | The slideshow's name |
| Play (1) | `GtkButton`, suggested, with `media-playback-start-symbolic` and the label "Play"; under 500 sp the icon alone | "Play Slideshow (F5)" |
| Slideshow menu (2) | `GtkMenuButton`, for someone who may manage slideshows | `view-more-symbolic`, "Slideshow Menu": Rename… (F2), and in a section of its own Delete… |
| Window controls | The header bar's own | |

There is no Add button, search entry, Select Items or View Options. Files are still
added by Ctrl+O, a drop and a paste, and go where they go from All. Typing and
Ctrl+F and Shift+Ctrl+F do nothing here, as in the tag manager. F2 renames the
slideshow, for someone who may manage slideshows.

**The body** is an `AdwPreferencesPage` in the content, its groups clamped to 560 sp:

- **Plays** (3): one row for the source, with its icon (`view-grid-symbolic` for
  All, `inbox-symbolic`, `tag-symbolic`, `collection-symbolic`,
  `folder-loupe-symbolic`, `system-search-symbolic` for a search), its name (a
  search's query), and under it what it is and how many items it has now: "Collection
  · 1204 items", "Tag · 86 items", "Search in All · 312 items", "Inbox · 12 items".
  Under the row, in the same card, a strip of the first seven items' thumbnails in
  the order it will play, a shuffled one's in its source's own (4), or as many as
  there are. The row and the strip go to
  the source's own place, as a visit; a search's goes to that search.
  For someone who may manage slideshows the row ends with a flat button, "Change…"
  (7), which opens [the chooser of what it plays](#choosing-what-a-slideshow-plays).
- **Playing** (5): the rows of [Slideshow Options](#slideshow-options) with the
  same widgets and values, but that Order takes Shuffle's place:

  | Row | Widget | Values |
  |---|---|---|
  | Order | `AdwComboRow` | "As in Its Source", "Shuffled", "Sorted" |
  | Sort By, only while Order is Sorted (6) | `AdwComboRow` | The fields a grid of the source can be sorted by, as [View Options](#view-options) lists them, without Random and Collection Order; a hidden field ([Fields](#fields)) only while the slideshow is sorted by it |
  | Direction, only while Order is Sorted | `AdwComboRow` | The two directions, worded for the field as View Options words them |
  | Seconds per Slide, Repeat, Transition, Play Item Sound, Longest Video or Sound, Soundtrack | As in Slideshow Options | |

  Choosing Sorted starts on Date Added, newest first.
- **Each change saves itself**, for someone who may manage slideshows: the row shows
  the new value at once, and when the library refuses or does not answer it goes
  back and a toast says "Couldn't change the slideshow" with the reason, for five
  seconds. For anyone else the rows show their values and cannot be changed, and
  Soundtrack opens nothing.
- **Play** (F5 with the focus anywhere on the page) plays it: [a show](#the-slideshows-page)
  like any other, begun with this order and these settings, its header's title the
  slideshow's name. It is unavailable while the slideshow has no source, while its
  source has no items, and until the page has loaded.
- **Slideshow Options in that show** start from the saved values, with Shuffle on
  when the order is Shuffled. What is changed there lasts for that playing: it does
  not alter the slideshow and is not kept as this computer's last settings either
  ([decision
  0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)).
  Leaving the show returns to this page, unchanged.
- The page follows the slideshow as the library holds it: a change from another
  device shows in place, and the count and the strip are read again when the source's
  grid may have changed and the page is shown.

#### Choosing what a slideshow plays

([slideshows-source](mockups/gnome/slideshows-source.png)) "Change…" on the Plays
row opens an `AdwDialog`, 420 sp wide and 560 sp high at most, an
`AdwNavigationView` of two pages
([decision 0197](../decisions/0197-a-saved-slideshows-source-is-a-reference.md)).

**Its first page** (1) has the header "Cancel" (Escape), the title "Plays" and a
suggested "Change", and one boxed list of five rows, each with a radio button at
its start; the row of the present source is picked when it opens:

| Row | Is |
|---|---|
| All | The whole library |
| Inbox | |
| Tag (2) | Its second line is the tag picked, with its path, or "None chosen". Picking the row, and pressing it again, pushes the page that picks one |
| Collection | The same, for a collection |
| Search (3) | While picked, an `AdwEntryRow` "Search" follows it in the list, with the query, checked as it is typed and completed as [the search entry](#search) completes one. Under the list, dimmed: "Searches in All", or "Searches in “Reference”" when the slideshow's search has that scope, which is kept |

- **The page that picks a tag** (4) has a back button, the title "Tag", a
  `GtkSearchEntry` ("Search tags") where the focus starts, and the tree of tags as
  [the Tags page](#tags) lists it, narrowed flat by typing as the collections'
  chooser is. A click, or Enter, on a tag picks it and goes back.
- **The page that picks a collection** is [the chooser](#the-chooser)'s list in the
  same place, titled "Collection", with smart collections in it as for a soundtrack
  and no New Collection….
- **Change** is unavailable until what is picked differs from the present source
  and is whole: a tag or a collection chosen, a query that is not empty and has no
  mistakes. A query's first mistake shows under the entry as it does under the
  search entry. It puts an `AdwSpinner` in the button until the library has
  answered, then the dialog closes and the page shows the new source, its count and
  its strip. A refusal shows in a line at the foot of the page and the dialog stays:
  "The tag was deleted", "The collection was deleted", "Couldn't change the
  slideshow. The library didn't answer".
- **The order is kept.**
- A search with another scope than All is made by saving a show of that search; here
  a new search is in All.
- In a narrow window the dialog is a sheet from the bottom.

#### Renaming and deleting a slideshow

- **Rename…** (F2) opens the dialog of [New Collection](#making-a-collection) with
  the heading "Rename Slideshow", the name in the entry and selected, and a
  suggested "Rename", unavailable while the name is empty, only spaces or unchanged.
  A refusal shows under the field and the dialog stays: "There is already a slideshow
  called “Holiday 2026”". Nothing follows but the name changing wherever it shows,
  and the row taking its new place in the list.
- **Delete…** asks first ([slideshows-states](mockups/gnome/slideshows-states.png)
  (4)): an `AdwAlertDialog`, heading "Delete “Evening wall”?", body "Only the
  slideshow is deleted. What it plays stays in the library. This can't be undone.",
  with "Cancel", the default and Escape's, and "Delete" in the `destructive` style,
  its keys guarded as [Delete Permanently](#delete-permanently)'s are. No toast
  follows. When its page was shown, the app shows All, as a visit. Its page left in
  Back or Forward shows "This Slideshow No Longer Exists" when it is gone back to,
  as a collection's does.
- A failure of either says so in a toast for five seconds, with the reason:
  "Couldn't rename the slideshow", "Couldn't delete the slideshow".

#### States of a slideshow's page

([slideshows-states](mockups/gnome/slideshows-states.png))

| State | Shows |
|---|---|
| Loading, for more than a second | An `AdwSpinner` in the body's place |
| It cannot be read | An `AdwStatusPage`, `dialog-warning-symbolic`, "Couldn't Load the Slideshow", the reason, and "Try Again" |
| It was deleted, and is gone back to | An `AdwStatusPage`, `slideshow-symbolic`, "This Slideshow No Longer Exists"; the header has no Play and no menu |
| Its source is gone (1) | The source's row holds `dialog-warning-symbolic` and "Nothing to play", with "The collection it played was deleted" or "The tag it played was deleted" under it, and no strip. Play is unavailable. The other rows work, and Change… gives it a source again. A search whose scope was deleted keeps its query in the row, with "The place it searched in was deleted" |
| Its search has mistakes now (2) | The row holds the query, with "This search no longer works" under it, and no strip; the row still goes to the search, which says what is wrong. Play is unavailable. A smart collection whose query has mistakes shows its name with "This collection's search no longer works", and its row goes to the collection |
| Its source has no items (3) | The row as always, "Collection · No items", and in the strip's place the dimmed line "Nothing to play yet". Play is unavailable |
| The count is not yet known | The row's second line ends "· …" |

#### Saved slideshows in a narrow window

([slideshows-narrow](mockups/gnome/slideshows-narrow.png)) The sidebar slides over
the page as over a grid, and choosing a slideshow puts it away. The page's groups
take the window's width with 12 sp at each side (1); the strip shows as many
thumbnails as fit at 64 sp each. Under 500 sp Play is its icon. The Save dialog (2)
and the chooser of what it plays are sheets from the bottom.

#### Starting copy of saved slideshows

"Slideshows", "Play Slideshow", "Rename…", "Delete…", "Save Slideshow…", "Save
Slideshow", "Name", "Selection", "Plays “Reference”", "Plays “Reference”, shuffled",
"Plays the search “kind:video” in All, by Date Taken", "Plays the Inbox", "The 12
selected items will be put in a new collection, “Selection”, which the slideshow
plays", "Saving a selection makes a collection, which you can't do in this library",
"There is already a slideshow called “Evening wall”", "Save", "Cancel", "Slideshow saved", "There is already a collection called
“Selection”", "This library holds as many slideshows as it can", "Couldn't save the
slideshow. The library didn't answer", "The collection “Selection” was made, but the
slideshow couldn't be saved", "Play", "Slideshow Menu", "Plays", "Collection · 1204
items", "Tag · 86 items", "Search in All · 312 items", "Inbox · 12 items", "All ·
5210 items", "Playing", "Order", "As in Its Source", "Shuffled", "Sorted", "Sort
By", "Direction", "Change…", "Plays", "Change", "All", "Inbox", "Tag", "Collection",
"Search", "None chosen", "Searches in All", "Searches in “Reference”", "Search
tags", "The tag was deleted", "The collection was deleted", "Couldn't change the
slideshow. The library didn't answer", "Couldn't change the slideshow", "Rename Slideshow", "Rename",
"Delete “Evening wall”?", "Only the slideshow is deleted. What it plays stays in the
library. This can't be undone.", "Delete", "Couldn't rename the slideshow",
"Couldn't delete the slideshow", "Couldn't Load the Slideshow", "Try Again",
"Nothing to play", "The collection it played was deleted", "The tag it played was
deleted", "This search no longer works", "This collection's search no longer works", "The
place it searched in was deleted", "This Slideshow No Longer Exists", "Too many
items are selected to put in a collection", "Collection · No items", "Nothing to play
yet".

### Layouts

Pictures: [slideshow-layout-playing](mockups/gnome/slideshow-layout-playing.png),
[slideshow-layout-edit](mockups/gnome/slideshow-layout-edit.png),
[slideshow-layout-saved](mockups/gnome/slideshow-layout-saved.png),
[slideshow-layout-states](mockups/gnome/slideshow-layout-states.png),
[slideshow-layout-narrow](mockups/gnome/slideshow-layout-narrow.png). Designed by
`design-gnome-slideshow-layouts` on 2026-12-29 and not built; built after
slideshows of one view ([interaction.md](interaction.md#a-layout),
[data-model.md](data-model.md#slideshows), decisions
[0200](../decisions/0200-a-layout-is-views-split-in-two-with-overlays.md) to
[0203](../decisions/0203-an-overlays-opacity-is-its-own.md)). How it is drawn is in
[gnome.md](gnome.md#in-a-layout).

#### A layout that plays

([slideshow-layout-playing](mockups/gnome/slideshow-layout-playing.png))
[The slideshow's page](#the-slideshows-page) with more than one view differs from
one view's in this:

- **The tiles** (1) fill the page, each in its share of it, with a line of 2 sp of
  the page's black between them. Each is a stack of two slides of its own and turns
  by the slideshow's transition when its own time comes.
- **An overlay** (2) is drawn over its view, or over the whole page, at its opacity,
  above the tiles and beneath the header and the controls. Overlays over the same
  thing lie in the order they were added. An overlay takes no click.
- **A picture fills its view** as the view says: Fit shows it whole, with the page's
  black beside it; Fill covers the view and crops what does not fit, evenly from
  both sides. A video does the same. A sound shows its artwork or its glyph, sized
  to the view.
- **The header** (3) has the saved slideshow's name as its title, or "3 Views" for
  an unsaved one of three, and no line of counting.
- **The control bar** (4) is the same, without the line of a video's progress.
  Previous, Pause and Next, and their keys, act on every view at once: each view
  steps in its own order. Home takes every view to its first slide.
- **Sound.** Every view whose Play Item Sound is on is heard, mixed, at the bar's
  one volume ([decision
  0201](../decisions/0201-every-view-of-a-layout-may-be-heard.md)). The soundtrack is
  at a fifth while any of them is heard.
- **A click** anywhere pauses or resumes the show, as with one view; nothing picks a
  view outside [Edit Layout](#edit-layout).
- **[Slideshow Options](#slideshow-options)** holds what is the slideshow's: Repeat,
  Transition and Soundtrack. The rows that are a view's (Seconds per Slide, Shuffle,
  Play Item Sound, Longest Video or Sound) are shown while the show has one view and
  are in [a view's options](#a-views-options) when it has more.
- **Leaving** returns to where the show was started, as it was then: a show of
  several views does not move the grid or the viewer.
- With Repeat off a view that has played its last slide stays on it, and the show
  ends when every view has.

#### Edit Layout

([slideshow-layout-edit](mockups/gnome/slideshow-layout-edit.png)) A mode of the
slideshow's page ([decision
0202](../decisions/0202-a-layout-is-changed-while-it-plays.md)). It is entered by
"Edit Layout…", a button at the foot of Slideshow Options above Save Slideshow…,
there for everyone and for every show, and by "Edit Layout…" on
[a saved slideshow's page](#a-saved-slideshows-page-with-a-layout), which plays the
slideshow and enters the mode at once. The views go on playing in it, and a show
that was paused stays paused.

| Part | Is |
|---|---|
| The header (1) | Shown for as long as the mode lasts, above the views, which take the room beneath it: "Cancel" (Escape), the title "Edit Layout", and a suggested "Done" |
| A view's frame (2) | Every view has a line of 1 sp around it and a label at its top start corner: its number and its source's name ("2 · Wallpapers"; a search's query; "12 selected items"; for an overlay "4 · Overlay · textures"). Labels that would share a corner stack downward, the lowest view's first. The picked view's line is 3 sp in the accent colour. One view is always picked: the first when the mode is entered |
| A divider (3) | Between the two halves of a split, a handle 8 sp wide with a grip, in place of the 2 sp line; the pointer over it is the resizing one |
| The toolbar (4) | In the control bar's place and in its style, never hidden: Split Side by Side, Split Top and Bottom, Add Overlay, View Options, Remove View, and at its end, dimmed, "4 of 8 views" (8) |

- **Picking.** A click on a view picks it. Where overlays lie over the place
  clicked, the topmost is picked, and a click on the picked view picks the one
  beneath it, round to the top again. Tab and Shift+Tab pick the next and the
  previous view by number, then the dividers. An overlay that is picked has a dashed
  line in the accent colour (7). A double-click is two clicks. F6 moves the focus
  between the views, the toolbar and the header.
- **Split Side by Side** and **Split Top and Bottom** (`view-dual-symbolic` and a
  glyph of two rows, "Split Side by Side", "Split Top and Bottom") halve the picked
  tile. The new view is the second half, at the end or beneath, a copy of the picked
  one in source and options, playing from its source's start, and it becomes the
  picked view. Both are unavailable for an overlay, when the slideshow has eight
  views (tooltip "A slideshow holds at most eight views"), and when a half would be
  under 160 sp wide or high ("This view is too small to split"). The first half is
  at the start, or on top.
- **Dragging a divider** moves the line between its two halves, each kept to a tenth
  of the two at least and to 160 sp. A divider takes the focus by Tab after the
  views; Left and Right, or Up and Down, move it by a fiftieth.
- **Add Overlay** (`list-add-symbolic`, "Add Overlay", Shift+Ctrl+L) is unavailable
  at eight views, with the same tooltip. It is a menu (5): "Over This
  View", unavailable while an overlay is picked, and "Over Everything". The overlay
  is a copy of the picked view at 50 percent, becomes the picked view, and its
  options open at once, since what an overlay is for is another source.
- **View Options** (the glyph Slideshow Options has, "View Options", Enter) opens
  [the picked view's options](#a-views-options).
- **Remove View** (`user-trash-symbolic`, "Remove View", Delete) removes the picked
  view at once. A tile's room goes to the other half of its split, and the overlays
  over that tile go with it. The view picked next is the one that took the room, or
  for an overlay what it lay over. It is unavailable for the only tile.
- **Numbers** are the tiles' in reading order, then the overlays' in the order they
  were added, and are counted again after each change. Overlays are not reordered
  and a tile is not moved to another place (issue #428).
- **The show's controls** are away in the mode, the pointer is always shown, and
  Space still pauses and resumes, and the volume's keys and F11 work as in the
  show. Left, Right and Home do nothing outside a focused divider. The show does not
  end while the mode is open, and a show with nothing to play shows each view's room
  here, not the page's Nothing to Play.
- **Done** leaves the mode with the layout as it is.
  - A saved slideshow, for someone who may manage slideshows: the layout and every
    view's source and options, as they stand in the show, are written to the
    slideshow, over whatever it held. With nothing changed nothing is written and no
    toast follows. Done holds an
    `AdwSpinner` until the library has answered, and a toast on the page says "Layout
    saved" for five seconds. A failure leaves the mode open with a toast, "Couldn't
    save the layout" and the reason.
  - Any other show, and a saved one for someone who may not manage slideshows: the
    layout lasts for this playing. Save Slideshow… keeps it.
- **Cancel** (Escape) puts the layout, the sources and the options back as they were
  when the mode was entered; views that were not changed go on from where they are,
  and one put back starts from its source's start.
  When anything was changed it asks first: an `AdwAlertDialog`, "Discard Layout
  Changes?", with "Keep Editing", the default and Escape's, and "Discard" in the
  `destructive` style.
- Leaving the page from the mode (Alt+Left, closing the window) is Cancel, and asks
  the same.
- What Slideshow Options changed outside the mode is not written by Done: it is that
  playing's alone ([decision
  0199](../decisions/0199-a-change-while-a-saved-slideshow-plays-is-that-playings-alone.md)).

#### A view's options

A `GtkPopover` over the toolbar's View Options button, 360 sp wide (6), with one
boxed list:

| Row | Widget | Values |
|---|---|---|
| Plays | A row that opens [the chooser of what it plays](#choosing-what-a-slideshow-plays), its second line the source: "Collection · Wallpapers" | The chooser's suggested button reads "Choose", and choosing starts the view from the new source's start |
| Order | `AdwComboRow` | "As in Its Source", "Shuffled", "Sorted", with Sort By and Direction while Sorted, as on [a slideshow's page](#a-slideshows-page). A view of the selection has "As Selected" and "Shuffled" alone |
| Seconds per Slide | `AdwSpinRow` | 1 to 600 |
| Scale, while the show has more than one view | `AdwComboRow` | "Fit", which shows the whole picture as large as the view allows, and "Fill". A show of one view is as [the slideshow's page](#the-slideshows-page) says, and a view that becomes the only one is Fit |
| Play Item Sound | `AdwSwitchRow` | |
| Longest Video or Sound | `AdwComboRow` | As in Slideshow Options |
| Opacity, an overlay's only | `AdwActionRow` with a `GtkScale` | 10 to 90 percent in steps of 5, its value beside it ("50%") ([decision 0203](../decisions/0203-an-overlays-opacity-is-its-own.md)) |

- Each change shows in the view at once. The popover closes on a click outside it
  and on Escape, which then does not cancel the mode.
- In a show of a selection the source of a view starts as "12 selected items", and
  the chooser opens with no row picked; once another source is chosen for a view
  the selection cannot be chosen for it again.
- An overlay over a tile that is then split stays over the first half.
- A refusal of the chooser's (a tag or a collection deleted meanwhile, a query with
  mistakes) shows in the chooser, as on a slideshow's page. Nothing is asked of the
  library by any other row until Done.

#### A saved slideshow's page with a layout

([slideshow-layout-saved](mockups/gnome/slideshow-layout-saved.png))
[A slideshow's page](#a-slideshows-page) for a slideshow of more than one view:

- The first group is **Views** (1) in place of Plays. Its card starts with a picture
  of the layout (2), as wide as the card and 9 sixteenths as high: each tile a
  rounded rectangle with its number, each overlay a dashed one over what it covers.
  Then a row for each view: its number, its source's icon and name, and beneath
  them what it is and how it plays: "Collection · 1204 items · 8 seconds", with "·
  Fill" for a view that fills, "· Shuffled" or "· By Date Taken" for an order that is
  not its source's, and for an overlay "Overlay at 50% ·" first. A row goes to its
  source's place. A view with no source reads "Nothing to play" with the reason, as
  [the page's states](#states-of-a-slideshows-page) word it.
- **"Edit Layout…"** (3) is a button in the group's heading, for someone who may
  manage slideshows, on this page and on the page of a slideshow of one view (beside
  "Plays"), available also when Play is not: it is how a slideshow whose views have
  nothing to play is mended. It plays the slideshow and enters [Edit Layout](#edit-layout); Done and
  Cancel there stay in the show, and leaving the show returns here.
- **Playing** (4) holds Repeat, Transition and Soundtrack alone. A view's source and
  options are changed in Edit Layout; this page has no Change… for them.
- Play is unavailable only when no view has anything to play.
- **Save Slideshow…** for a show of several views says "Plays 3 views" in its line,
  and its name starts empty. Once saved, the show is still the show it was: Done in
  Edit Layout afterwards is for that playing, and the saved slideshow is changed by
  playing it.
  Views that play the selection are saved through one new collection, and the line
  says so as for one view.

#### States of a layout

([slideshow-layout-states](mockups/gnome/slideshow-layout-states.png))

| State | Shows |
|---|---|
| A view's source is being read, for more than a second | An `AdwSpinner` in that view's room |
| A view has nothing to play: its source is gone, empty or all passed over (1) | In its room, dimmed, `image-x-generic-symbolic` at 32 sp and "Nothing to play" beneath it; in Edit Layout too, where its options give it a source. The other views play |
| Three slides in a row could not be shown in one view | As the next row |
| A view's source cannot be read (2) | In its room, `dialog-warning-symbolic` and "Couldn't load". It is read again when the library answers again, and when the show is paused and resumed |
| Every view has nothing to play | The page's own [Nothing to Play](#states-of-a-slideshow) |
| No view can be read | The page's own Slideshow Paused, with Try Again for all |
| Cancel after a change (3) | "Discard Layout Changes?" |
| Done could not save | The toast, and the mode stays |
| The slideshow was deleted elsewhere while its layout is edited | Done says "Couldn't save the layout. The slideshow was deleted"; Save Slideshow… keeps the layout as a new one |

A view too small for its words (under 120 sp either way) shows its glyph alone.

#### A layout in a narrow window

([slideshow-layout-narrow](mockups/gnome/slideshow-layout-narrow.png)) A layout is
shares of the page, so it keeps its shape in any window (1). Under 500 sp the
toolbar drops its count, and a view's options are a sheet from the bottom (2).
Splitting stays unavailable where a half would be under 160 sp, so a narrow window
splits less; a layout made in a wider one plays as it is.

#### Keys of a layout

In Keyboard Shortcuts the section Slideshow gains "Edit Layout" (Ctrl+L), which
enters the mode from a show, also from its Nothing to Play. "Add Overlay" is
Shift+Ctrl+L. In the mode: Tab and Shift+Tab (the next and the
previous view), Enter (View Options), Delete (Remove View), Ctrl+D (Split Side by
Side), Shift+Ctrl+D (Split Top and Bottom), Ctrl+Return (Done), Escape (Cancel).

#### Starting copy of layouts

"Edit Layout…", "Edit Layout", "Cancel", "Done", "3 Views", "2 · Wallpapers", "4 ·
Overlay · textures", "Split Side by Side", "Split Top and Bottom", "Add Overlay",
"Over This View", "Over Everything", "View Options", "Remove View", "4 of 8 views",
"A slideshow holds at most eight views", "This view is too small to split", "As
Selected", "Plays", "Choose", "Collection ·
Wallpapers", "12 selected items", "Order", "Seconds per Slide", "Scale", "Fit",
"Fill", "Play Item Sound", "Longest Video or Sound", "Opacity", "50%", "Layout
saved", "Couldn't save the layout", "Couldn't save the layout. The slideshow was
deleted", "Discard Layout Changes?", "Keep Editing", "Discard", "Views",
"Collection · 1204 items · 8 seconds", "Overlay at 50% · Tag · 86 items · 12 seconds
· Fill", "Plays 3 views", "Nothing to play", "Couldn't load".

## The Trash

Pictures: [trash](mockups/gnome/trash.png),
[trash-states](mockups/gnome/trash-states.png),
[trash-viewer](mockups/gnome/trash-viewer.png),
[item-states-narrow](mockups/gnome/item-states-narrow.png).

A place in the sidebar for someone who may triage, the fourth row of the first section
([trash](mockups/gnome/trash.png) (1); owner, 2026-12-23). It holds what was moved to
it until an item is restored, or deleted for good by an admin
([data-model.md](data-model.md#state)).

### Its grid

A flat [grid](#a-grid) like the Inbox's, with these differences:

- **It cannot be searched in M2**: the header shows the title "Trash" where the
  search entry is elsewhere, at every width (2), and Ctrl+F, Shift+Ctrl+F and typing
  in the grid do nothing. M3 gives it the entry
  ([Searching the Trash](#searching-the-trash)). The add button stays: files
  added while the Trash is shown go to the Inbox, as from All.
- **Order:** most recently trashed first. [View options](#view-options) lists "Date
  Trashed" first, with "Newest First" and "Oldest First", then every other order.
- **The row above the grid** (3, 4), 44 sp high as a collection's is: at its start the
  count, dimmed, "214 items"; at its end, for an admin, the button "Empty Trash…". The
  row stays above the place's state pages; the button is absent while the Trash is
  empty.
- **A Trash that holds what its admin does not see** (issue #316, [decision
  0117](../decisions/0117-the-library-tells-an-admin-of-a-trash-they-do-not-see-all-of.md);
  [selection-trash](mockups/gnome/selection-trash.png) (5 to 7)). The library tells an
  admin whether the Trash holds items hidden from them
  ([server.md](server.md#grids)): sensitive ones, which this admin does not see. The
  copy says "hidden items" and not where they are hidden, since an admin who was
  never granted sensitive items sees them on no device. Then the count reads "214
  items, and hidden items" (5). When the admin sees none at all, the count reads
  "Hidden items", the button "Empty Trash…" stays, and the page beneath is "Nothing
  to Show", "The Trash holds only sensitive items, which are hidden", with
  `user-trash-symbolic` (6), in place of "Trash Is Empty". The question before
  emptying then has a second sentence in its body (7): "This includes sensitive
  items, which are hidden." Someone who may not empty the Trash is told none of
  this. The row and the page are as fresh as the grid's last read, and the grid
  reads again when an emptying or a deletion ends ([Empty Trash](#empty-trash)).
  Built (`grid/view.rs`, `navigation.rs`, `item_states.rs`).
- **A tile's menu** (5): Open, Details, Copy, Open in Another App…, Open Original in
  Another App… as anywhere, then Restore and, for an admin, Delete Permanently…
  (Delete).
- **Empty:** "Trash Is Empty" ([States](#states);
  [trash-states](mockups/gnome/trash-states.png) (1)).
- **Selecting** works as in any grid, with the Trash's own actions
  ([A selection in the Trash](#a-selection-in-the-trash)).
- It is a place like any other for Back and Forward, for reopening where the app was
  left, for the New Items pill and for the banner of a library that cannot be reached.

### Restore

On a tile, from its menu; in the viewer, the header's "Restore" and the item menu. It
has no key.

- The item goes back to every place it was in, and to the Inbox if it had not been
  triaged ([data-model.md](data-model.md#state)).
- It behaves as [Move to Trash](#an-items-state) does: the tile dims and the grid
  reloads without it; the viewer shows the next item and the run does not move.
  Stepped back to, a restored item shows as any item does, its header offering Move to
  Trash again.
- Nothing is asked and no toast shows: the item is simply where it was. A Restore that
  fails says "Couldn't restore “hands-ref-07.png”", with Try Again where that can
  help ([When it fails](#when-it-fails)).

### The Trash's viewer

([trash-viewer](mockups/gnome/trash-viewer.png)) The same [viewer](#the-viewer),
stepping through the Trash in its order.

- **The header** has "Restore" (1) where Move to Trash and Mark as Triaged are
  elsewhere: a button with its label, since no icon says it. It shows for each item
  the Trash's viewer has read. A restored item, stepped back to, has Move to Trash in
  its place; one deleted is [This Item Is Gone](#states-1), with no button.
- **The item menu** (2) ends with Restore and, for an admin, Delete Permanently…
  (Delete).
- **The details only show** (3), for everyone, in [the form that takes no
  edits](#details): an item is restored before it is edited (owner, 2026-12-23).
  Ctrl+T does nothing. A chip still goes to its tag or collection.
- Copy, the two Open entries, fullscreen, zoom and playback are as anywhere.

### Delete Permanently

For an admin (`empty_trash`), on an item that is in the Trash and nowhere else
([decision 0082](../decisions/0082-one-trashed-item-can-be-deleted-for-good.md)): the
tile's menu, the viewer's item menu, and Delete on the focused tile or in the viewer.

- **It asks first** ([trash-states](mockups/gnome/trash-states.png) (3)): an
  `AdwAlertDialog`, heading "Permanently Delete “hands-ref-07.png”?", body "It will be
  removed from the library with its files. This can't be undone.", and the responses
  "Cancel", which is the default and Escape's, and "Delete" in the `destructive`
  style. An item with neither title nor file name: "Permanently Delete This Item?".
  Until the person has moved the focus in the question (Tab, Shift+Tab, an arrow), Enter
  and Space answer Cancel whatever has the focus, and a focus that lands on another
  button by itself goes back to Cancel: Enter pressed at once deletes nothing, at any
  width.
  Only "Delete" deletes, and only the item the question named, taken when it was asked,
  whatever the grid or the viewer shows by then. One question is open at a time. A
  window closed or a role lost under it deletes nothing; "Delete" answered by someone
  who may no longer is refused, and says so.
- Then it behaves as the other actions do: the tile dims and the grid reloads without
  it; the viewer shows the next item (if it is still on that one; else it stays), and
  the deleted one, stepped back to, is [This Item Is Gone](#states-1). There is no
  toast and no Undo, and the toast of the move that put the item in the Trash, still
  showing, goes with its Undo.
- A failure says "Couldn't delete “hands-ref-07.png”" ("Couldn't delete the item" for
  one with no name), with Try Again where that can help, which does not ask again. A
  newer command naming the item takes that toast down.

### Empty Trash

For an admin, the button at the end of the row above the Trash's grid. When the button
goes with the keyboard's focus on it, or has gone by the time its question closes, the
focus goes to the grid.

- **It asks first** (4): an `AdwAlertDialog`, heading "Empty the Trash?", body "Every
  item in the Trash will be permanently deleted with its files. This can't be undone.",
  "Cancel" as the default, and "Empty Trash" in the `destructive` style, its keys
  guarded as [Delete Permanently](#delete-permanently)'s are. It gives no
  count: the library also deletes what this user does not see
  ([server.md](server.md#jobs)).
- **The library then empties it in the background**, a batch at a time
  ([server.md](server.md#trash)). While it does, the row shows progress where the
  button was (2): an `AdwSpinner` and "Deleting… 500 of 2140", or "Deleting…" until the
  first batch is counted. The grid reloads, in place, as each batch goes. With a
  viewer open over the Trash nothing moves, as for any change then: an item deleted
  meanwhile is [This Item Is Gone](#states-1) when stepped to, and the grid offers
  its pill once the viewer is closed.
- The progress is shown in the Trash and nowhere else (owner, 2026-12-23), to everyone
  who sees the Trash, whichever device asked: the core follows the library's job
  ([core.md](core.md#an-items-state)). It cannot be cancelled. Restore and Delete
  Permanently… keep working meanwhile, and an item restored before its batch is kept.
- **When it ends** the row is as before: the button again if anything is left (an item
  trashed after the emptying began), and "Trash Is Empty" beneath the row otherwise.
  Nothing says that it worked. The grid reloads in place when it ends
  ([A selection in the Trash](#a-selection-in-the-trash)).
- **When it fails:** a request the library did not take says "Couldn't empty the
  Trash" in a toast, with Try Again where that can help, which does not ask again, and
  which goes when the Trash is being emptied after all. An
  emptying that began and then failed says "Some items in the Trash could not be deleted"
  in a toast to an admin, with no button; the row has Empty Trash… again.
- Quitting Hoard while the Trash is emptied stops the library between two batches.
  The emptying is not given up: the library goes on with it when it next starts
  ([server.md](server.md#jobs)), asking nothing, and the row shows it again.

### The narrow window

([item-states-narrow](mockups/gnome/item-states-narrow.png)) Nothing is added for a
narrow window.

- **The Trash** (1): in M2 the header's title is already what a narrow header shows; M3 gives it the search button ([Searching the Trash](#searching-the-trash)). In the
  row above the grid the count gives way to the button or the progress when both do
  not fit.
- **The viewer's header** (2) keeps its buttons at every width; the title is what is
  cut, with an ellipsis.
- **The two dialogs** stay centred over the window (3): an `AdwAlertDialog` floats at
  every width and is never a sheet from the bottom. Their two buttons sit one above
  the other when they do not fit side by side, the destructive one on top. There
  libadwaita 1.10.0 gives the focus to the destructive one by itself, which the
  [guard of the question's keys](#delete-permanently) answers.
- A toast is as wide as the window allows, and its title is cut before its button is.

## Adding

Pictures: [add-menu](mockups/gnome/add-menu.png),
[add-drop](mockups/gnome/add-drop.png), [add-dialog](mockups/gnome/add-dialog.png),
[add-progress](mockups/gnome/add-progress.png),
[add-progress-narrow](mockups/gnome/add-progress-narrow.png),
[add-finished](mockups/gnome/add-finished.png),
[add-close](mockups/gnome/add-close.png), [add-more](mockups/gnome/add-more.png),
[narrow-dialogs](mockups/gnome/narrow-dialogs.png).

Adding is absent for a role that cannot add: no add button, no drop target, no paste.

### The add button and its menu

An `AdwSplitButton` ([add-menu](mockups/gnome/add-menu.png)).

| Part | Does |
|---|---|
| The plus (1), Ctrl+O | Add Files: the system's file chooser (`GtkFileDialog`, several files, titled "Add Files", accept button "Add"), offering pictures, video and sound by default with All Files as its other filter (the library judges each file: [interaction.md](interaction.md#adding-files)), opening at the folder last added from while Hoard runs (owner, 2026-12-16) |
| The arrow (2) | A menu: Add Files… (Ctrl+O); Add Folder… (3); Add With Options… (Shift+Ctrl+O) (4); under a separator, New Collection… (Shift+Ctrl+N) (5). M3 adds [Add From an Address…](#add-from-an-address) above the separator (designed, not built) |
| Add Folder… | The system's chooser for folders, several at once, titled "Add Folder". One chooser cannot offer files and folders together, which is why this is its own item |

What is chosen starts uploading at once. A folder is read through to the files inside
it, at any depth; hidden files and hidden folders are passed over; the folder itself
makes nothing in the library.

### Drop and paste

- **Drop:** one `GtkDropTarget` over the whole window, the viewer included (but, as
  designed and not built, the viewer's details, where a drop
  [attaches](#attachments)), for files
  and folders dragged in from outside the app. While such a drag is over the window an
  overlay covers it ([add-drop](mockups/gnome/add-drop.png)): `upload-symbolic` and
  "Drop to Add 12 Files", or "Drop to Add" when the count is not known. Dropping adds
  them at once.
- **Paste:** Ctrl+V with focus anywhere but a text field adds the files on the
  clipboard, or a copied picture, which becomes a PNG named for the local date and time as
  GNOME's Screenshot names its files, "Pasted Image 2026-12-16 14-03-22.png" (owner,
  2026-12-16). Text on the clipboard does nothing in M2; from M3 a web address opens
  [Add From an Address](#add-from-an-address).
- An open dialog takes neither, except Add With Options, which gathers what is dropped
  or pasted onto it, and, as designed, [Add Version](#versions), which takes one
  dropped file as its file.
- From M3 a collection under the pointer takes the files, and the overlay is a bar at
  the content's foot ([Dragging](#dragging)).

### Where they go

Every new item arrives in the Inbox. Added while a regular collection is shown, by any
of the ways above, the items join that collection too. Each appears there, and in All,
once it is ready ([Progress](#progress)). A smart collection, a tag, All
and the Inbox add nothing of their own.

### Add With Options

An `AdwDialog`, 460 sp wide, a sheet from the bottom in a narrow window
([narrow-dialogs](mockups/gnome/narrow-dialogs.png) (1)). It opens first and gathers
the files itself. The numbers below are [add-dialog](mockups/gnome/add-dialog.png)'s.

- **Header:** "Cancel" at the start (Escape), the title "Add With Options", and a
  suggested "Add" at the end (Ctrl+Enter), unavailable until something is gathered (2).
  Add starts the uploads and closes the dialog at once. Cancel with files gathered
  closes without asking: nothing was done yet.
- **What to add** (1, 3): a row that reads "No Files Chosen", "Choose them, or drop or
  paste them here" until there is something, then the first three as thumbnails,
  "12 files" and their size (the thumbnails are left out in the narrow sheet). "Files…" and "Folder…" open the system's choosers; each
  choice, drop or paste adds to what is gathered. A click on the row pushes a second
  page inside the dialog (an `AdwNavigationView`), "Files to Add": a list of rows, one
  for each file or folder gathered, with its name, its size or "Folder, 31 files", and
  a flat `window-close-symbolic` button, tooltip "Remove"
  ([add-more](mockups/gnome/add-more.png) (1)).
- **Tags** (4, 5): a custom field, chips in an `AdwWrapBox` followed by a text entry.
  Typing suggests tags as [search](#suggestions) does, tags only, in a popover hung
  from the field at its start edge and width. Its placeholder, while there is no chip,
  is "Add tags". Enter or a comma makes a chip of the suggestion chosen, or of the text
  typed. A name no tag has yet is offered last, as "New tag “gestur”"; its chip carries
  a plus until Add makes the tag, so cancelling makes nothing. For a role that may not make
  tags (`create_tags_and_collections`) the offer is absent, and a name no tag has makes
  no chip (owner, 2026-12-16). Each chip has a small
  `window-close-symbolic` button, tooltip "Remove"; Backspace in an empty entry removes
  the last chip.
- **Collections** (6, 7): a plus, then chips of the regular collections to file into,
  each with its path; the plus comes first so that it and its popover stay put while
  chips are added (owner, 2026-12-17). The plus opens a popover: a field, placeholder
  "Search collections", that narrows by name over the tree of regular collections; a click ticks or unticks
  one. The tree is loaded as the popover opens: an `AdwSpinner` if that takes more than
  a second, and "Couldn't load the collections" with "Try Again" if it fails. Opened
  while a regular collection is shown, that collection is already there, and can be
  taken out.
- The gathered row counts a folder by the walk an add reads folders with (`measure_paths`,
  run off the main thread as paths arrive): "…" and "Counting…" show until it answers.
  A path already gathered is not gathered twice.
- Under them, dimmed: "New items arrive in the Inbox"
- Focus starts on "Files…". M3 adds [Add as One Item](#add-as-one-item).

#### Add as One Item

([pages-add](mockups/gnome/pages-add.png)) Designed by `design-gnome-pages` on
2026-12-28 and not built ([interaction.md](interaction.md#adding-files-as-one-item),
decisions
[0167](../decisions/0167-add-as-one-item-makes-one-item-of-everything-gathered.md) and
[0169](../decisions/0169-a-new-item-is-made-of-the-files-that-are-fine.md)).

- **The switch** (1): an `AdwSwitchRow` in a group of its own under Collections,
  "Add as One Item", subtitle "The files become the pages of one item". It is off
  each time the dialog opens, and unavailable until two files are gathered, a
  folder counting by its files.
- **While it is on**, the row of what to add counts pages, "12 pages" and their
  size (2), the line under the groups reads "The new item arrives in the Inbox",
  and the tags and collections are the one item's.
- **The order** is that of the files' names, without regard to case and with
  numbers as numbers, so "page 2.png" is before "page 10.png"; a folder's files stay
  together, in the same order among themselves, where the folder's own name falls
  among the names beside it. What a later choice, drop or paste gathers goes after
  what is there, in its own order.
- **"Pages to Add"** (3) is what the second page is titled while the switch is on. It
  lists every file, a folder's files in place of the folder, each row with a drag
  handle at its start (`list-drag-handle-symbolic`), its number, its name and size,
  and Remove at its end. A row is dragged by its handle to another place (4), or
  moved with Ctrl+Shift+Up and Ctrl+Shift+Down while it has the focus; the numbers
  follow. A button in the page's header, "Sort by Name", puts the whole list back in
  the order of the names (5).
- **More files than an item holds pages:** the switch's row takes the `error` style
  with the note "An item holds at most 2000 pages" under it, with the library's
  number, and Add is unavailable until the switch is off or files are removed.
- **Add** sends the files one after another, as always, each with its row in the
  upload list. The item is made when the last of them is sent. A file whose sending
  failed holds the item back, and its row says so, until it is tried again or
  cancelled; cancelling a file takes it out of the item to be, and Cancel All makes
  no item.
- **Then every row says Processing** until the library has judged them all
  ([Progress](#progress)). The rows of the files that are fine turn to Added
  together, when the item is ready and appears, and a click on one shows the item at
  that page. A file the library refused is a failed row with its reason, never with
  Try Again, and is not a page of the item (6). When none is fine there is no item.
- **No file is "Already in the library"**: several files always make a new item.
- The batch's toast counts the item, "1 item added", with Show; its failures are in
  the list, as always.

### Add From an Address

Designed by `design-gnome-moving-in` on 2026-12-30 from
[interaction.md](interaction.md#adding-from-an-address), and **not built**.
Pictures: [moving-address](mockups/gnome/moving-address.png).

**Add From an Address…** in [the add menu](#the-add-button-and-its-menu), under Add
With Options…, opens an `AdwDialog`, 460 sp wide, a sheet from the bottom in a narrow
window. It has no key.

- **Header:** "Cancel" at the start (Escape), the title "Add From an Address", and a
  suggested "Add" at the end (Ctrl+Enter, and Return in the row), unavailable while
  the row is empty (1).
- **The address** (2): an `AdwEntryRow`, "Address", with a flat `edit-paste-symbolic`
  button, tooltip "Paste". A web address on the clipboard when the dialog opens is
  filled in already; the clipboard is read then and at Paste. Under the group: "The
  address of one picture, video or sound. The library fetches the file itself, not a
  page that shows it. The address, up to any “?”, is kept as the item's source."
- **Tags and Collections** (3): the two rows of [Add With Options](#add-with-options),
  filled in as that dialog fills them for the place being shown.
- **Add** (4) closes the dialog at once and the fetch is a row of
  [the list of files being added](#progress).
- **Refused in the dialog**, under the row, which takes the `error` style, with the
  dialog left open (5): "That isn't a web address"; "Only http and https addresses
  can be fetched"; "Hoard doesn't sign in to fetch a file. Download it and add it as
  a file." for an address with a name or a password in it; "That address is too
  long".
- **Text pasted or dropped on the window** that is one web address, and a link
  dragged from a browser, open this dialog with it filled in; nothing is fetched
  until Add. Text that is anything else does nothing.

**In the list** (6) a fetch is a row like a file's: its name is the address until
the library says the file's, then the file's; under it "Fetching… 12 MB of 40 MB", or
"Fetching… 12 MB" when the address does not say how large the file is, and then what
a file's row says. The batch's bar counts a fetch's bytes when its size is known, and
the time left is left out while one of unknown size is fetched. The row's button
stops it. The library fetches, so a paired library's fetch goes on when Hoard is
closed and its row is there again when Hoard opens, as is one the same person asked
for on another device, while it runs. A fetch of the library on this computer goes on
only while that library runs: [closing](#closing-while-files-are-being-added) counts
it among the files not yet added, and quitting stops it.

**When it fails** (7) the row says why, after "Couldn't be added:" as a file's row
does (the mockup leaves that out), with Try Again where trying again can help:

| What happened | The row says | Try Again |
|---|---|---|
| A home-network or tailnet address, and the person is no admin; or a public address that redirects to one, for anyone | Only an admin can add from an address on the home network | |
| An address of the library's own computer | Hoard doesn't fetch from the library's own computer | |
| No answer: no such name, no connection, or a certificate that does not hold | No answer from example.org | Yes |
| The address answered with an error | example.org says the file isn't there (404); otherwise "example.org refused (403)", with the number it gave | Yes |
| A page, not a file | That address is a web page, not a file | |
| Nothing arrived for a minute | example.org stopped sending | Yes |
| The library's disk is nearly full | The library's disk is nearly full | Yes |
| Too many redirects | That address leads in circles | |
| The library stopped while it fetched | The fetch was interrupted | Yes |
| Anything else | The library couldn't fetch it | Yes |
| The library does not take the file | What a file's row says | |

For a paired library the dialog is the same; the fetch is made from where that
library is.

### Progress

The numbers here are [add-progress](mockups/gnome/add-progress.png)'s unless another
picture is named.

- **Foot of the sidebar** (1): custom, a flat button holding "Adding 7 of 12", dimmed
  "40 seconds left", and a `GtkProgressBar` for the whole batch. The time left is the
  upload list's estimate; the line is left out until there is one. The bar counts
  bytes only: the batch's bytes sent, a file being processed counting all of its.
  "Adding 7 of 12" counts a file once its item is ready. When every byte is sent and
  files are still being processed (the upload list's `finishing`), the line reads
  "Finishing up…" in place of the time left, and the bar pulses instead of sitting full.
  When a folder's walk passed files over, that dimmed line ends with how many: "40
  seconds left · 5 skipped", "Finishing up… · 5 skipped", or "5 skipped" alone while there
  is no estimate (owner, 2026-12-24).
  The foot is there only while files are waiting, uploading or being processed, or a
  failure has not been looked at; then
  it reads `dialog-warning-symbolic` "2 files couldn't be added"
  ([add-finished](mockups/gnome/add-finished.png) (2)).
- **Under 700 sp**, where the sidebar is hidden, a header button, tooltip "Adding
  Files", with a small ring that fills with the batch's progress (and turns, full, while
  finishing up; the tooltip then reads "Finishing up…") takes its place
  ([add-progress-narrow](mockups/gnome/add-progress-narrow.png) (1)), with
  `dialog-warning-symbolic` in place of the ring for a failure
  ([add-more](mockups/gnome/add-more.png) (2)).
- **The list** (2): a `GtkPopover` from either, 390 sp wide, or the window's width less
  24 sp where that is smaller
  ([add-progress-narrow](mockups/gnome/add-progress-narrow.png) (2)). Its head is
  "Adding 12 Files" and "Cancel All" while anything is unfinished. Once done it is "12
  Files Added", "10 Files Added, 2 Failed" when some failed, and "2 Files Couldn't Be
  Added" when every file did; a file already in the library counts as added (owner,
  2026-12-29). While anything is unfinished the count is the running batch's files, the
  figure the sidebar's foot counts out of, though rows left from an earlier batch stay
  listed under it until cleared; once done it is the rows listed (owner's choice,
  2026-12-18, with `vm-formats`). Under it a scrolling list, a row per file: its kind's icon, name,
  a second line, and what can be done. Once a file's item is ready, its row, Added or
  Already in the library, shows the item's thumbnail in the icon's place (owner,
  2026-12-29): 32 px square, cropped to fill, corners of 5 px. Items are read only while
  the list is open, one at a time, in the list's order. The icon stays when the item has
  no thumbnail or it cannot be fetched, which is tried again the next time the list opens.
  (Before the item is ready there is no thumbnail: it would need the file's path, which
  the core's row does not carry.)

| State | Second line | At the row's end |
|---|---|---|
| Waiting | Waiting | `window-close-symbolic`, tooltip "Cancel" (6) |
| Uploading | 86.0 MB of 131.0 MB | An `AdwSpinner`; the same Cancel |
| Being processed: from its commit until its item is ready, a file a processing item already holds included | Processing; while the library converts the file, Converting with its progress ("Converting, 40 %", whole percent rounded down) | An `AdwSpinner` |
| Added | Added | `object-select-symbolic`; a click on the row shows the item, unless the item was purged before it was ready, when the row does nothing |
| Added as a page (M3: [Add as One Item](#add-as-one-item), [Adding pages](#adding-pages)) | Added; for a page added to an item that was there, "Added to “Sketchbook 4”" | The same; the click shows the item at that page |
| Attached, or added as a version (M3: [Attachments](#attachments), [Versions](#versions)) | "Attached to “Night Drive”"; "Added as a version of “Poster”", once the version has joined, and until then what a file being processed shows | The click shows the item, with the details open for an attachment and at that page and version for a version |
| Already in the library (3), once that item is ready | Already in the library | Show |
| Failed (4) | Couldn't be added: the reason. For a file the library refused: "Couldn't be added: Hoard takes pictures, video and sound" or "Couldn't be added: the library couldn't read or convert it" | Try Again, when trying again can help; never for a refused file |

- Cancel All stops everything unfinished at once, without asking. What was already
  added stays. A cancelled file leaves the list.
- Show on a file already held opens that item by itself in the viewer.
- Closing the list with nothing unfinished forgets the finished rows, and the line at
  the sidebar's foot leaves.
- The foot's words, the rows' and the toast's are in `progress.rs`, which has no
  widgets and is tested.
- A new item appears in the Inbox, and in any place shown that it belongs to, once it
  is ready, when its row turns to Added (5); until then it is in no grid
  ([interaction.md](interaction.md#places)).

### When a batch has finished

([add-finished](mockups/gnome/add-finished.png))

- **Window in front:** an `AdwToast`, "10 items added", with the button "Show", which
  opens the Inbox (1). "1 item added" for one. Files that were already in the library
  are not counted; a batch of nothing but those says "Already in the library". A batch
  that was cancelled, or that added nothing because every file failed, has no toast. Files a
  folder's walk passed over are said at the end of the toast, "10 items added, 5 files
  skipped"; when nothing was added, the batch was not cancelled and the "Already in the
  library" toast does not apply (failures or not), the toast is
  "5 files skipped: Hoard takes pictures, video and sound", with no button
  (owner, 2026-12-24, over a line that stays in the foot).
- **Window closed, hidden or behind another:** a desktop notification in its place
  (`GNotification`), once per batch: "12 Items Added", "They are in the Inbox", with the
  button "Show", which brings the window up at the Inbox (3). A click on the notification
  itself does the same. A batch of nothing but files already in the library says "Already
  in the library", with the same button.
- **With failures** the notification is "2 Files Couldn't Be Added", "10 items were
  added" (no body when none were), with "Show Details", which brings the window up
  with the list open (4). In the window, the foot of the sidebar, or the header's
  button, already says so, and the toast counts what was added.
- **Files skipped** are said in the notification too (owner, 2026-12-24): its body ends
  with "5 files were skipped", after a full stop where something stands before it ("They
  are in the Inbox. 5 files were skipped"). When nothing was added, failed or already in
  the library, it is "5 Files Skipped", "Hoard takes pictures, video and sound", with no
  button; a click brings the window up. A cancelled batch that added nothing has none.
- A notification is withdrawn when the window next comes to the front.

### Closing while files are being added

| Closing the window when | Does |
|---|---|
| Hoard stays in the background: Run in Background is on and the system allows it | Hides the window. The files go on being added; Background Apps says "Adding 5 files" |
| Closing quits Hoard: Run in Background is off, or the system refuses it | Asks first, if anything is waiting or uploading ([add-close](mockups/gnome/add-close.png)). With nothing unfinished it quits without a word |
| Ctrl+Q, or the close button in Background Apps | The same question; asked from Background Apps, the window comes up to ask it ([Not confirmed](#not-confirmed)) |

The question is an `AdwAlertDialog`: "Stop Adding Files?", "5 of 12 files have not been
added yet. Closing Hoard now stops them, and they will have to be added again.", with
"Keep Open", the default and what Escape does, and the destructive "Stop and Close".
Until the person has moved the focus in it, Enter and Space keep Hoard open, as in the
[question before a delete](#delete-permanently): in a narrow window the focus is on the
destructive button by itself.
The count is of the files waiting or uploading. A file being processed is not asked
about: it is committed, and the server finishes it (the bundled server at its next
start), when it appears in the library.

**Nothing unfinished is kept when Hoard quits** (owner, 2026-12-08). Files already
committed stay, those being processed included; the rest are dropped, and nothing
resumes them when Hoard is next opened. The upload list is in memory only.

## Making a collection

Pictures: [new-collection](mockups/gnome/new-collection.png). In M2 a collection can be
made and filled ([decision 0031](../decisions/0031-gnome-design-changes-three-points.md));
renaming, moving, deleting and reordering are designed under
[Collections](#collections), and smart collections by `design-gnome-search-building`.

- **From the sidebar's plus:** always a top-level collection.
- **From the add menu, or Shift+Ctrl+N:** inside the regular collection being shown; at
  the top level from anywhere else.
- Either opens a small `AdwDialog` laid out as an alert (1 to 3): the heading "New
  Collection"; under it where it will be, "In Reference › Anatomy" or "At the top
  level"; an `AdwEntryRow` "Name", where focus starts; "Cancel" (Escape) and a
  suggested "Create" (Enter), unavailable while the name is empty or only spaces. It
  is not an `AdwAlertDialog`, which closes on any answer and could not stay open for a
  refusal.
- While the library is asked, Create shows an `AdwSpinner`. If the library refuses,
  the dialog stays and the reason appears under the field.
- Then the app shows the new collection (4), whose empty page says "Drop files here,
  or add them, to put them in Hands". A collection made at the top level appears in
  the sidebar, selected; one made inside another appears among its parent's folder
  tiles, and the sidebar keeps the top-level one it is under selected (5).
- Both ways in are absent for a role that cannot make a collection.
- If the dialog is closed while the library is asked, the collection is still made and
  is not shown. Inside a collection whose own name is not read yet, the line under the
  heading says "In this collection".

## Collections

Pictures: [collections-page](mockups/gnome/collections-page.png),
[collections-drag](mockups/gnome/collections-drag.png),
[collections-reorder](mockups/gnome/collections-reorder.png),
[collections-chooser](mockups/gnome/collections-chooser.png),
[collections-dialogs](mockups/gnome/collections-dialogs.png),
[collections-select](mockups/gnome/collections-select.png),
[collections-details](mockups/gnome/collections-details.png),
[collections-narrow](mockups/gnome/collections-narrow.png).

Filling, arranging, renaming and deleting collections. The rules every app shares are
in [interaction.md](interaction.md#collections) (owner, 2026-12-28, decisions
[0129](../decisions/0129-a-selection-is-filed-from-the-action-bar-through-a-chooser.md)
to [0142](../decisions/0142-the-chooser-of-collections-can-make-one.md)). **Designed by
`design-gnome-collections`, and not built**: nothing here has been seen with the real
widgets, and [Not confirmed](#not-confirmed) lists what the design leans on without a
source. [Making a collection](#making-a-collection) is M2's and built.

| What | Who |
|---|---|
| Filing items into a regular collection, taking them out, reordering them | May edit items (`edit_items`) |
| Renaming, moving, nesting, reordering and deleting collections, and selecting them | May arrange collections (`arrange_collections`) |
| Making a collection, from the chooser too | May make one (`create_tags_and_collections`) |

Today an editor and an admin may do all three and a viewer none; each part below is
absent for a role that may not do it.

A smart collection is renamed, moved, reordered and deleted as a regular one is. It
holds no collection and takes no item: nothing is dropped on it or filed into it, and
it is not in the chooser, but where the chooser picks
[a soundtrack](#the-soundtracks-chooser). Making one and changing its search are
`design-gnome-search-building`'s.

### The Collections page

([collections-page](mockups/gnome/collections-page.png)) The top level of collections
is a place of the window from M3
([decision 0134](../decisions/0134-the-top-level-collections-have-a-page.md)): a grid
of folder tiles, one for each top-level collection, in the library's order, and no
items (3, 4). It is the core's `Place::Collections`.

- **The way there** is the sidebar's "Collections" heading (1): a click on it shows
  the page. While the page is shown no sidebar row is selected, and the heading is
  drawn as a selected row is. `AdwSidebar` draws a section's heading as a label that
  takes no click ([Findings](#findings-this-rests-on)), so the heading is to be a flat
  button of the app's own in the section's `suffix`, beside the plus, with the
  section's own title left empty. **Nobody has seen that lay out.** The slice that
  builds the page confirms it first; where it cannot be done cleanly the way there is
  a first row of the section, "All Collections" with `collection-symbolic`, and the
  slice comes back to the owner.
- **The path bar** of every collection begins with "Collections", which goes to the
  page, and Alt+Up from a top-level collection goes there too. On the page the row
  above the grid holds "Collections" alone at its start and "6 collections" at its end
  (2).
- **The header** is the content header of any place. A search started here looks
  everywhere and has no scope switch
  ([interaction.md](interaction.md#places)). View Options offers the tile size alone:
  the order is the library's.
- **With no collections** the page is an `AdwStatusPage`, `collection-symbolic`: "No
  Collections", "Collections group items in an order you choose", and for someone who
  may make one a pill button "New Collection…".
- The sidebar keeps its rows for the top-level collections: they are the quick way to
  each, and the page is where they are dragged.

### A collection's menu

One menu, in three places: a sidebar row
([collections-page](mockups/gnome/collections-page.png) (5)), a folder tile, and the
path bar ([collections-dialogs](mockups/gnome/collections-dialogs.png) (3)).

| Item | Where | Does |
|---|---|---|
| Open | A folder tile | The same as a click |
| Play Slideshow | All three, for anyone | Plays the collection's own items ([Starting one](#starting-one)) |
| Rename… (F2) | All three | [Its dialog](#rename-move-to-and-delete) |
| Edit Search… | All three, on a smart collection | [Changes its saved search](#changing-a-saved-search) |
| Move To… | All three | [The chooser](#the-chooser) |
| Move Up, Move Down (Ctrl+Shift+Up, Ctrl+Shift+Down) | A sidebar row | One place among the top-level collections. The one that cannot be done is unavailable |
| Move to Start, Move to End (Ctrl+Shift+Home, Ctrl+Shift+End) | A folder tile | To the start or the end of its siblings |
| New Collection Inside… | All three, on a regular collection, for someone who may make one | [The New Collection dialog](#making-a-collection), for that collection |
| Delete… (Delete) | All three, in a section of its own | [Its question](#rename-move-to-and-delete) |
| Select | A folder tile, last | Selects the tile ([Selecting collections](#selecting-collections)) |

- **A sidebar row's menu** is the section's `menu-model`, set up for the row it opens
  on (`AdwSidebar::setup-menu`): a right-click, a long press, Shift+F10 or the Menu
  key. The rows of the first section (All, the Inbox, Tags, the Trash) have no menu.
- **A folder tile's menu** is the tile's menu of M2, which held Open alone. A tag's
  folder tile has [a tag's menu](#a-tags-menu).
- **The path bar's last part**, when the place shown is a collection
  ([decision 0140](../decisions/0140-the-collection-shown-has-its-menu-on-the-path-bar.md)):
  a flat `GtkMenuButton` with the collection's name and `pan-down-symbolic`, tooltip
  "Collection Menu", whose menu has Play Slideshow, Rename…, Move To…, New Collection
  Inside… and Delete…, and for a smart collection Edit Search… in New Collection Inside…'s place. A right-click on any other part that is a collection opens the same menu
  for that one. For someone who may neither arrange nor make collections the menu
  holds Play Slideshow alone. While selecting the last part is the plain label it
  was, for everyone: the mode's actions are the selection's.
- **The keys** act on the focused folder tile or the focused sidebar row. F2 and
  Delete on an item's tile are not these: Delete there moves the item to the Trash.

### Rename, Move To and Delete

([collections-dialogs](mockups/gnome/collections-dialogs.png))

- **Rename…** (1) opens the dialog of [New Collection](#making-a-collection) with the
  heading "Rename Collection", the name in the entry and selected, and a suggested
  "Rename", unavailable while the name is empty, only spaces or unchanged. A refusal
  shows under the field and the dialog stays: "“Reference” already has a collection
  called “Hands”", "There is already a collection called “Hands”" at the top level, or
  "A collection's name can't contain “/”". Nothing follows a rename but the name
  changing wherever it shows. A saved search that names the collection by `in:` no
  longer finds it and says so in its own place
  ([search-and-viewing.md](search-and-viewing.md#values); issue #212).
- **Move To…** opens [the chooser](#the-chooser). A collection moved goes to the end
  of its new siblings. A toast follows, with Undo, for five seconds (4): "“Hands” moved
  to “Reference”", or "“Hands” moved to the top level". The app goes on showing what it
  showed; a collection that is shown keeps its place in Back and its path bar follows.
- **Delete…** asks first (2;
  [decision 0132](../decisions/0132-deleting-a-collection-asks-first-and-has-no-undo.md)):
  an `AdwAlertDialog`, heading "Delete “Reference”?", with the body

  | The collection | Body |
  |---|---|
  | Holds other collections | "The 4 collections inside it will be deleted too. Their items stay in the library. This can't be undone." ("The collection inside it will be deleted too. …" for one) |
  | Holds none | "Its items stay in the library. This can't be undone." |
  | Is smart | "Only the saved search is deleted. The items it finds stay in the library. This can't be undone." |

  and the responses "Cancel", the default and Escape's, and "Delete" in the
  `destructive` style, its keys guarded as [Delete Permanently](#delete-permanently)'s
  are. No toast follows. When the place shown was the collection or inside it, the app
  shows its parent, or the Collections page, as a visit; places of it left in Back
  show "This Collection No Longer Exists" when they are gone back to.
- **Failures** are toasts with their five seconds: "Couldn't move “Hands”", "Couldn't
  delete “Hands”", each with Try Again where that can help; "This collection no longer
  exists" when another device deleted it meanwhile; "“Reference” already has a
  collection called “Hands”" for a move the library refuses for the name; and for a
  role that no longer allows it, "You can no longer arrange collections in this
  library".

### The chooser

([collections-chooser](mockups/gnome/collections-chooser.png)) One dialog picks a
collection. A third use, choosing [a slideshow's soundtrack](#the-soundtracks-chooser),
is described there, with what it changes: smart collections in the list, a first row
"No Soundtrack", and no New Collection…. Its first two uses pick the
collection that something goes into
([decision 0129](../decisions/0129-a-selection-is-filed-from-the-action-bar-through-a-chooser.md)):
Add to Collection… for items (1 to 5), and Move To… for collections (6, 7). An
`AdwDialog`, 420 sp wide and 560 sp high at most, a sheet from the bottom in a narrow
window ([collections-narrow](mockups/gnome/collections-narrow.png) (3)).

| Part | Add to Collection… | Move To… |
|---|---|---|
| Header | "Cancel" (Escape); the title "Add to Collection"; a suggested "Add" (5) | "Cancel"; "Move “Hands”" or "Move 3 Collections"; a suggested "Move" |
| Under it | A `GtkSearchEntry`, placeholder "Search collections", where the focus starts (1) | The same |
| The list (2) | The regular collections as a tree: a row for each with `collection-symbolic`, its name, and an expander when it holds regular collections. Closed at first, but for the way to the collection being shown | The same, under a first row "Top Level" (6). The collections being moved, and everything inside them, are left out; the parent they are in already is shown dimmed and cannot be picked (7) |
| Foot | "New Collection…", a flat button at the start, for someone who may make one (4) | The same |

- **One row is picked** (3): a click, or Up and Down with the focus in the list or in
  the search entry. The suggested button is unavailable until one is. A double-click
  on a row, and Enter, pick it and press the button.
- **Typing narrows** the tree to the collections whose name holds what is typed,
  compared as names are, shown flat, each with its path dimmed beneath its name
  ("Reference › Anatomy"). With no match: "No Collections Found".
- **New Collection…** ([decision
  0142](../decisions/0142-the-chooser-of-collections-can-make-one.md)) pushes a second
  page inside the dialog (an `AdwNavigationView`, as Add With Options has), which is
  the [New Collection](#making-a-collection) form: where it will be ("In Reference ›
  Anatomy" for the row picked, "At the top level" with none), the name, and "Create".
  Then the dialog is back at its list with the new collection shown and picked. It is
  made whether or not the chooser is then cancelled.
- The tree is read when the dialog opens (`collection_tree`,
  [core.md](core.md#collections)): an `AdwSpinner` if that takes more than a second,
  "Couldn't load the collections" with "Try Again" if it fails. A library with no
  regular collection shows "No Collections" and, for someone who may make one, only
  New Collection… to press.
- The list is a `GtkListView` over a `GtkTreeListModel`, each row a `GtkTreeExpander`.
  Right opens a row and Left closes it, as in any tree.

### Filing items without a drag

For someone who may edit items, in every grid but the Trash's
([collections-select](mockups/gnome/collections-select.png) (5 to 7),
[collections-reorder](mockups/gnome/collections-reorder.png) (4)).

| Entry | Where it is | Offered |
|---|---|---|
| Add to Collection… | The action bar, at its start, after Mark as Triaged where that is: `folder-new-symbolic`, labelled at 500 sp and wider (5). The menu of a selected tile. The menu of a tile that is not selected, after Copy and the Open entries, for that one item | In every grid but the Trash's |
| Remove From Collection | The action bar, after Add to Collection…: `list-remove-symbolic`, labelled at 700 sp and wider (6). The menu of a selected tile, and of one that is not | In the grid of a regular collection, and not in a search of it: a search there also finds what is in the collections beneath, which this one does not hold |

Neither has a key.

- **Add to Collection…** opens [the chooser](#the-chooser). Its "Add" files every
  selected item into the collection picked, at its end, in the order they have in the
  grid. An item already there is passed over.
- **The selection stays** after an add ([decision
  0131](../decisions/0131-filing-keeps-the-selection-and-taking-out-ends-it.md)): the
  mode goes on, nothing dims, and the items can be filed again or acted on. A toast
  says what was done, with the number the library changed, and has Undo (7); it stays
  as [a selection's toast](#what-follows-a-selections-action) does.
- **Remove From Collection** acts at once and ends the mode, as Move to Trash does:
  the tiles dim, the grid reloads in place without them, and the toast has Undo, which
  puts each item back where it was in the collection's order. The items stay in the
  library and in every other collection.

| What was done | Toast | Its button |
|---|---|---|
| A selection added | "12 items added to “Wallpapers”"; "1 item added to “Wallpapers”" | Undo |
| A selection removed | "12 items removed from “Hands”" | Undo |
| One item, from a tile's menu out of the mode | "“hands-ref-07.png” added to “Wallpapers”"; "“hands-ref-07.png” removed from “Hands”", for five seconds | Undo |
| The library changed nothing: every item was there already, or is gone | "No items were changed", for five seconds | |

- **More items than have an Undo** asks first, as
  [every action of a selection does](#more-items-than-have-an-undo): "Add 250000
  Items to “Wallpapers”?", "Remove 250000 Items From “Hands”?", and its toast has no
  Undo. A selection picked by hand of more items than a request can name gets that
  section's toast and nothing is changed.
- **A failure** changes nothing and the tiles are no longer dimmed: "Couldn't add the
  selected items to “Wallpapers”", "Couldn't remove the selected items from “Hands”",
  or for one item "Couldn't add “hands-ref-07.png” to “Wallpapers”", each with Try
  Again where that can help. "This collection no longer exists" when the collection
  was deleted meanwhile, and "You can no longer edit items in this library" for a role
  that no longer allows it. An Undo whose collection was deleted since changes
  nothing and says "Couldn't undo that", with no button.
- A name in a toast is shown as text, never read as markup (issue #328).

### Filing from the details

([collections-details](mockups/gnome/collections-details.png)) The Collections section
of [the details' editing form](#editing-the-details), for someone who may edit items
([decision 0136](../decisions/0136-an-item-is-filed-from-its-details-by-chips-and-a-popover.md)).
It is the Collections field of [Add With Options](#add-with-options), on an item that
exists: each change is saved as it is made.

- **The section is always there** in the editing form: a plus (1), then a chip for
  each regular collection the item is in, by its path (2).
- **The plus** is a flat `GtkMenuButton`, `list-add-symbolic`, tooltip "Add to
  Collection". Its popover (3) is Add With Options': a field, "Search collections",
  over the tree of regular collections, with a tick on each the item is in. A click
  on a row files the item there at once, or takes it out, and the popover stays open
  for the next.
- **A chip** is the tag chip's two buttons in one pill: its path, with
  `collection-symbolic`, goes to the collection as a place, and a small
  `window-close-symbolic`, tooltip "Remove", takes the item out of it at once. The
  chips' keys are the tag chips' ([Tags in the details](#tags-in-the-details)).
- **What is done shows at once**: a chip comes when the library has answered, and one
  removed goes at once and comes back if the library refuses. Nothing says that it
  worked and nothing undoes it, as for a tag: the collection is ticked or unticked
  again.
- **A failure** is a toast: "Couldn't add this item to “Wallpapers”", "Couldn't remove
  this item from “Wallpapers”", with Try Again where that can help.
- Only regular collections are listed. A smart collection that finds the item is a
  search, not somewhere the item was filed, so the details never show one and no chip
  needs a second icon (issue #241).
- The form that only shows, and an item in the Trash, keep the chips without the plus
  and the ×, as in M2.
- An item filed or taken out here, while the viewer was opened from that collection's
  grid, stays in the run being viewed
  ([interaction.md](interaction.md#editing-in-the-details)).

### Dragging

([collections-drag](mockups/gnome/collections-drag.png)) With a mouse or a touchpad. A
touch screen has no drag here: a drag there scrolls, and a long press opens the
tile's menu.

**What is dragged.**

- **A drag that begins on an item's tile selects it, and carries the selection**
  ([decision 0133](../decisions/0133-a-drag-from-a-tile-selects-it.md)). Out of the
  mode that begins selecting, with that one item; in the mode, a tile that was not
  selected joins what is. The drag begins when the pointer has moved the desktop's
  drag threshold with the button down; a press and release without it is the click it
  always was, and selects nothing by itself out of the mode.
- **A drag that begins on a collection's folder tile** does the same for collections
  ([Selecting collections](#selecting-collections)), for someone who may arrange them.
  A tag's folder tile is dragged [to move the tag](#moving-a-tag), and carries no
  selection.
- **The picture under the pointer** (1) is the thumbnails of up to three of the
  dragged items, stacked, 64 sp across, with a badge of the count when there is more
  than one ("12"); for collections, `collection-symbolic` on a card with the name, or
  the count.
- **For someone who may not edit items** an item's tile begins no drag, and for
  someone who may not arrange collections a folder tile begins none. A tile in the
  Trash's grid begins none for anyone ([decision 0143](../decisions/0143-what-takes-no-drop.md)): an
  item there is not edited, and Restore is the way out.
- **The drag is the app's own.** It carries what the core named
  (`Selected`, [core.md](core.md#collections)), in a form no other app takes: nothing
  can be dragged out of Hoard.
- **A selection the app is still learning** (a range over tiles not loaded) can be
  dragged at once; the drop waits for it. A selection picked by hand of more items
  than a request can name is dragged too, and its drop gets
  [that toast](#more-items-than-have-an-undo).
- Escape while dragging ends the drag and changes nothing. The selection stays.

**Where items are dropped.**

| Dropped on | Does |
|---|---|
| A regular collection: its sidebar row (2), its folder tile (3), its part of the path bar | Adds the items to it, at its end |
| The same, with Shift held, when the items were dragged out of a regular collection's own grid | Moves them: adds them to it and takes them out of the collection they came from ([decision 0130](../decisions/0130-a-drop-on-a-collection-adds-and-with-shift-moves.md)) |
| The Trash's sidebar row (4) | Moves them to the Trash ([decision 0141](../decisions/0141-the-trash-takes-dropped-items.md)), with [its toast](#what-follows-a-selections-action) |
| Between the tiles of the regular collection shown, in its own order | [Reorders them](#reordering), or, when they came from another place, adds them at that position, those already in the collection staying where they are; with Shift, out of a regular collection's own grid, moves them there |
| The tiles of a regular collection shown in another order, when the items came from another place | Adds them to it, at its end |
| Anything else: the collection whose grid the items were dragged out of (its sidebar row and its part of the path bar, with Shift or without; [decision 0143](../decisions/0143-what-takes-no-drop.md)), All, the Inbox, Tags, a tag's tile, a smart collection, the grid the items came from in any order but a collection's own | Nothing: no target shows, and the drop is refused |

- **A target shows it would take the drop**: the sidebar row, folder tile or part of
  the path bar under the pointer is drawn with the accent ring GTK gives a drop
  target, one at a time (the picture rings three to show each kind). A collection's
  folder tile is dimmed while items are selected and takes no click, and takes the
  drop all the same.
- **The pointer says which**: the cursor for a copy while a drop would add, and for a
  move while it would move or reorder. Shift held where there is nothing to take the
  items out of (they came from All, the Inbox, a tag, a search or a smart collection)
  is an add like any other.
- **Resting opens** ([decision
  0137](../decisions/0137-a-drag-resting-on-a-collection-opens-it.md)): a drag held
  over a sidebar row, a folder tile or a part of the path bar for 500 ms shows that
  place, as a click would, and the drag goes on over it. The sidebar does this itself
  (`drag-motion-activate`, on from M3) for every row, All, the Inbox and Tags
  included; for a folder tile and the path bar the timer is the app's, begun again
  when the pointer moves on to another target. Under 700 sp a drag resting on the
  sidebar button slides the sidebar in. The place the drag began in is one step Back.
- **Leaving the place ends the selecting**, as it always does
  ([Entering and leaving](#entering-and-leaving)). The drag keeps what it carried.
- **The grid scrolls** while a drag is within 30 sp of its top or bottom edge, which
  `GtkGridView` does by itself.

**What follows a drop** is what follows the same done without a drag:

| Drop | Then | Toast, with Undo, staying |
|---|---|---|
| Added | The selection and the mode stay where the grid is still shown | "12 items added to “Wallpapers”" (5) |
| Moved, with Shift | The tiles dim and leave the grid; the mode ends | "12 items moved to “Wallpapers”" (6). Its Undo takes them out of the one and puts them back in the other, each where it was |
| On the Trash | As Move to Trash | "12 items moved to Trash" |

- **One item dragged is a selection of one** ([decision 0143](../decisions/0143-what-takes-no-drop.md)):
  the mode began with the drag, the item stays selected after an add, and the toast,
  "1 item added to “Wallpapers”", has Undo and stays.
- A drop that the library changed nothing for says "No items were changed".
- More items than have an Undo asks first, when the items are dropped: "Add 250000
  Items to “Wallpapers”?", "Move 250000 Items to “Wallpapers”?".
- Failures are [filing's](#filing-items-without-a-drag), and for a move "Couldn't move
  the selected items to “Wallpapers”".

**Where collections are dropped**, for someone who may arrange them:

| Dropped on | Does |
|---|---|
| A regular collection: its folder tile, its sidebar row, its part of the path bar | Nests them in it, at the end of what it holds |
| "Collections" in the path bar | Moves them to the top level, at its end |
| Between the folder tiles of the place shown | [Reorders them](#reordering) among their siblings; from another place, moves them here at that position |
| Themselves, a collection inside one of them, the collection they are directly inside already (and "Collections" for top-level ones; [decision 0143](../decisions/0143-what-takes-no-drop.md)), a smart collection, a tag, anything else | Nothing: no target shows |

- A toast follows a nesting, with Undo, staying: "“Hands” moved to “Reference”", "3
  collections moved to “Reference”", "3 collections moved to the top level". Undo puts
  each back in the collection and at the place it was in.
- Collections are never copied: Shift and Ctrl change nothing.
- The mode ends when collections are moved out of the grid shown.

**Files from outside the app** ([collections-drag](mockups/gnome/collections-drag.png)
(7)):

- M2's one drop target over the whole window stays, and a regular collection's sidebar
  row, folder tile and part of the path bar are targets inside it. Dropped on one of
  those, the files are added to the library and filed into that collection; dropped
  anywhere else they go [where M2 puts them](#where-they-go).
- M2's overlay covered the window, and would hide the rows and tiles a drop can now
  aim at. In M3 it is a bar at the foot of the content, where a toast shows:
  `upload-symbolic` and "Drop to Add 12 Files", and with a collection under the
  pointer "Drop to Add 12 Files to “Wallpapers”".
- Resting opens here too. Shift means nothing, and the Trash's row takes no file.

### Reordering

([collections-reorder](mockups/gnome/collections-reorder.png)) A regular collection
keeps its items in an order of its own, and collections keep theirs among their
siblings.

- **Items are reordered only where the grid shows the collection's own order**
  (Collection Order in [View options](#view-options)), with no search. Under any
  other order, and during a search, the keys do nothing, the menu's entries are
  absent, and a drop between tiles is refused.
- **Collections are always in their own order**, so their folder tiles are reordered
  wherever they show: on the Collections page and in a collection.

| Do this | With |
|---|---|
| Move what is dragged to a place between two tiles | A drop there. A bar 2 sp wide in the accent colour, the height of a tile, shows in the gap where it would go (1) |
| Move the focused tile, or with tiles selected the selection, one place earlier or later | Ctrl+Shift+Left, Ctrl+Shift+Right |
| Move it to the start or the end | Ctrl+Shift+Home, Ctrl+Shift+End; Move to Start and Move to End in the tile's menu (4) |
| Move the focused sidebar row up or down | Ctrl+Shift+Up, Ctrl+Shift+Down; Move Up and Move Down in its menu |

- **Where a drop lands.** Over the first half of a tile's width the place is before
  that tile, over the second half after it; in a gap, between the two tiles beside
  it; beneath the last row, at the end. Items land among items and collections among
  collections: an item dragged over the folder tiles lands before the first item. A
  place inside a run of the tiles being dragged is the place after that run.
- **Several move together.** Dropped or stepped, the selected tiles end up side by
  side, in the order they had among themselves, wherever in the collection they
  were. A step earlier gathers them before the tile that precedes the first of them,
  and a step later after the tile that follows the last of them; with the first of
  them at the start, or the last at the end, such a step changes nothing (owner,
  2026-12-31).
- **The focus follows** a tile moved by a key, and the grid scrolls to keep it in
  view. The keys repeat while held. The selection and the mode stay.
- **A drop is followed by a toast with Undo** ([decision
  0139](../decisions/0139-a-drop-that-reorders-has-an-undo-and-a-key-has-none.md)),
  "Order changed" (3), which stays as a selection's does and puts everything moved
  back where it was. A key and a menu entry say nothing: the opposite key is the way
  back.
- **It shows at once.** The tiles take their new places when the key is pressed or
  the drop made, and go back if the library refuses, with the toast "Couldn't change
  the order".
- **Everything in the grid** (Select All) is not reordered: the keys and a drop
  between tiles do nothing while it is selected.
- A sidebar row cannot be dragged, and nothing is dropped between rows: `AdwSidebar`
  has neither ([Findings](#findings-this-rests-on)). The top-level collections are
  dragged on [their page](#the-collections-page).

### Selecting collections

([collections-select](mockups/gnome/collections-select.png) (1 to 4)) For someone who
may arrange collections, on the Collections page and in a collection
([decision 0138](../decisions/0138-folder-tiles-of-collections-can-be-selected.md)).
It is [the selecting mode](#selecting), holding collections where it holds items.

- **A selection holds items or collections, never both.** What is selected first
  decides, and the tiles of the other kind are then dimmed to half their opacity and
  take no click, as folder tiles were for a selection of items. With nothing selected
  yet, both kinds can be clicked.
- **Every way into the mode works on a folder tile**: Ctrl+click, Shift+click, Space,
  Shift with a movement key, the menu's Select, a drag, and a click once the mode is
  on. A range and a rubber band select the tiles of the kind that the selection
  holds, and with nothing selected yet the items they cover, or the collections when
  they cover no item.
- **Select All and Ctrl+A** select everything of the kind selected: every collection
  shown, when collections are; otherwise every item, and in a place that has no items, as
  the Collections page has none, every collection.
- **A selected folder tile** shows the mark and the ring an item's tile does (1).
- **The header's title** counts them (2): "3 Collections Selected", "1 Collection
  Selected". The Select Items button is on the Collections page too.
- **The action bar** (4) has Move To… at its start (`folder-symbolic`) and Delete… at
  its end, in the `destructive-action` style; both keep their labels at every width.
  The menu of a selected folder tile has the same two.
- **Move To…** opens [the chooser](#the-chooser), "Move 3 Collections". **Delete…**
  asks, "Delete 3 Collections?", with the body "The 7 collections inside them will be
  deleted too. Their items stay in the library. This can't be undone.", the number
  being what the selected ones hold between them, or, when they hold none, "Their
  items stay in the library. This can't be undone." Both end the mode; the move's
  toast has Undo and the deletion has none. Their failures are
  [one collection's](#rename-move-to-and-delete), worded "Couldn't move the selected
  collections" and "Couldn't delete the selected collections".
- **The number is read before the question shows**, for one collection and for
  several. When it cannot be read nothing is asked, and the toast is the deletion's
  failure.
- **The keys** act on the selection while collections are selected: Delete opens the
  question, and Ctrl+Shift with a movement key reorders.
- **There are no details** of a selection of collections: F9 and Ctrl+T do what they
  do out of the mode, and the action bar has no Details button.
- A tag's folder tile is not selected: several tags are selected in
  [the tag manager](#the-tag-manager) alone.
- A library has few collections beside its items, so everything selected is always a
  set of collections the app holds by name: none of what a selection of items does
  for a size beyond one request applies. The set stops at the number of IDs a request
  can name ([core.md](core.md#collections)), which no library's collections reach.

### Collections in a narrow window

([collections-narrow](mockups/gnome/collections-narrow.png)) At 360 sp:

- **The Collections page** (1) is two folder tiles to a row at the medium size, under
  the header with the place's name. The sidebar, slid over the grid by its button, has
  the heading that leads here.
- **The action bar** over items (2) holds icons: Mark as Triaged where it is, Add to
  Collection…, Remove From Collection where it is, then Move to Trash, Details and
  More Actions; five at the most in any one grid, which fit. Over collections it holds
  "Move To…" and "Delete…" with their labels.
- **The chooser** (3) and the Rename dialog are sheets from the bottom; the question
  before a deletion floats, its buttons one above the other when they do not fit.
- **The path bar** folds its first parts as it always does; "Collections" is among
  what folds, and the last part keeps its menu.
- **Dragging** works at any width with a pointer. The sidebar is away under 700 sp, so
  a drag rests on the sidebar button to reach its rows.

## Tags

Designed by `design-gnome-tags` on 2026-12-28 from
[interaction.md](interaction.md#tags), and **not built**: finding, making, renaming,
moving, merging and deleting tags. Putting tags on items is
[the details'](#tags-in-the-details). What it asks of the library and the core is in
[server.md](server.md#managing-tags) and [core.md](core.md#tags). Pictures:
[tags-manager](mockups/gnome/tags-manager.png),
[tags-dialogs](mockups/gnome/tags-dialogs.png),
[tags-move](mockups/gnome/tags-move.png), [tags-place](mockups/gnome/tags-place.png)
and [tags-narrow](mockups/gnome/tags-narrow.png).

Who sees what follows the roles ([auth.md](auth.md#users-and-roles)): someone who may
create tags (an editor, an admin) gets New Tag; someone who may manage them (an admin)
gets the rest. For anyone else none of it shows: no Manage Tags, and a tag's menu is
Open alone.

### The tag manager

([tags-manager](mockups/gnome/tags-manager.png)) Manage Tags is a page of the window
([decision 0145](../decisions/0145-the-tag-manager-is-a-page-of-the-window.md)): the
whole tag tree, with no items. It is where a tag nobody uses is found, and where
several are tidied at once.

- **The ways there**: Manage Tags in [the main menu](#the-main-menu), above
  Preferences, and a flat button "Manage Tags" at the end of the row above the grid at
  the top level of Tags, before the count, at 500 sp and wider. Both are there for
  someone who may create or manage tags.
- **It is a visit like a place's**: the sidebar stays with Tags selected, Back leaves
  it, and coming back to it by Back finds the rows that were open, the scroll and the
  selection as they were. A click on the Tags row shows the top level of Tags, as
  choosing the row already selected does anywhere.
- **The header** (1) has the title "Manage Tags"; at its start, under 700 sp, the
  sidebar button, then New Tag, a `GtkButton` with `list-add-symbolic`, tooltip "New
  Tag" (Ctrl+N), for someone who may create tags; at its end a `GtkToggleButton` with
  `system-search-symbolic`, tooltip "Search Tags" (Ctrl+F). The add button, Select
  Items and View Options are not here: the page has no items. Files dropped on it go
  where they go from the top level of Tags.
- **The tree** (2) is a `GtkListView` over a `GtkTreeListModel` with a
  `GtkMultiSelection`, in an `AdwClamp` of 800 sp. A row, 44 sp high, holds a
  `GtkTreeExpander`, the tag's name, its other names dimmed after it, in name order
  ("doodle, drawing", ellipsized at the end, whole in the tooltip) (3), at the end the number of
  items carrying it or a tag beneath it, dimmed, with the accessible label "214
  items", and a flat `GtkMenuButton` with `view-more-symbolic`, tooltip "Tag Menu".
- **In the library's order**, which is by name; nothing here is reordered by hand.
- **Read whole.** The top level is read when the page opens and a tag's children when
  it is first opened, in pages, with an `AdwSpinner` in the row meanwhile. A list that
  cannot be read shows a row in its place, "Couldn't load these tags", with Try
  Again.
- **Right opens a row and Left closes it**, as in any tree; a click on the expander
  does the same.
- **A double-click on a row, and Enter**, open [Edit Tag](#edit-tag) for someone who
  may manage tags
  ([decision 0151](../decisions/0151-a-double-click-on-a-tags-row-opens-edit-tag.md)),
  and do nothing for anyone else.
- **With no tags** the page is an `AdwStatusPage`, `tag-symbolic`: "No Tags", "Tags
  describe items, and a tag can hold other tags", and for someone who may create one
  a pill button "New Tag…".
- **When tags change**, from this window or another device, the lists the page shows
  are read again in place: open rows stay open, and a selected tag that is still there
  stays selected. The counts are as of that read; tagging items does not read them
  again, and Ctrl+R does (F5 too until M3).
- The keys of a grid that have nothing to act on here do nothing: Shift+Ctrl+F, and
  the view options'. Ctrl+O, Shift+Ctrl+O, Shift+Ctrl+N and Ctrl+V do what they do at
  the top level of Tags.

**Searching tags.** Ctrl+F, the header's button, or typing with the focus in the tree
shows a `GtkSearchBar` under the header with a `GtkSearchEntry`, placeholder "Search
tags" (4).

- The tree is replaced by the tags whose name or other name matches what is typed, as
  [a typed tag is completed](#tags-in-the-details): at the start of the name or of a
  word in it. They are shown flat, in name order, each with its path dimmed beneath
  its name ("anatomy › hand"; nothing beneath a top-level tag's) and, when another
  name matched, that name alone after the tag's name, where a row lists them all.
- Every action of a row works on a result. The results start with none selected.
  Escape, or emptying the entry, brings the tree back as it was, with the rows that
  were selected in it and are still there; Escape again selects none.
- With no match: an `AdwStatusPage`, `system-search-symbolic`, "No Tags Found", "Try
  another name".

**Selecting rows**
([decision 0148](../decisions/0148-several-tags-are-selected-in-the-managers-tree.md)).
The list's own selection, with no selecting mode and no action bar:

| Do this | With |
|---|---|
| Select one row, and no other | A click; Up and Down |
| Add a row to the selection, or take it out | Ctrl+click; Ctrl+Space |
| Select a range | Shift+click; Shift+Up and Shift+Down |
| Select every row shown | Ctrl+A |
| Select none | Escape, when the search bar is not shown |

- Ctrl+A selects the rows the tree shows: tags inside a closed row are not among
  them.
- A menu opened on a selected row acts on every selected row (5); opened on a row
  that is not selected, it selects that row alone first. For someone who may not
  manage tags nothing acts on several: the menu selects the row it was opened on and
  is that row's.
- **More tags than a request can name**
  ([core.md](core.md#tags)) can be selected and not changed together: the toast is
  "Too many tags are selected to change at once", and nothing is changed.
- **A tag selected with a tag above it** moves with that one and stays inside it;
  merged or deleted, each is.
- A tag's folder tile is never selected: this is the manager's alone.

### A tag's menu

One menu, in three places
([decision 0144](../decisions/0144-a-tags-actions-are-in-the-manager-and-on-its-tile.md)):
a row of the manager ([tags-manager](mockups/gnome/tags-manager.png) (5)), opened by
its menu button, a right-click, a long press, Shift+F10 or the Menu key; a tag's
folder tile, in the Tags place and in a tag
([tags-place](mockups/gnome/tags-place.png) (1)); and the last part of a tag's path
bar (2), which is a flat `GtkMenuButton` with the tag's name and `pan-down-symbolic`,
tooltip "Tag Menu", as [a collection's](#a-collections-menu) is, and a plain label
while selecting. A right-click on any other part of the path that is a tag opens the
same menu for that tag.

| Item | Where | For | Does |
|---|---|---|---|
| Open | A folder tile | Everyone | The same as a click |
| Show Items | A row of the manager | Everyone | Goes to the tag as a place |
| New Tag Inside… | All three | Create | [New Tag](#new-tag), inside this tag |
| Rename… (F2) | All three | Manage | [Edit Tag](#edit-tag), with the name focused |
| Other Names… | All three | Manage | Edit Tag, with the row that adds a name focused |
| Move To… | All three | Manage | [The chooser of tags](#moving-a-tag) |
| Merge Into… | All three | Manage | [The chooser, then the question](#merging) |
| Delete… (Delete) | All three, in a section of its own | Manage | [Its question](#deleting-a-tag) |

- The path bar's menu has neither Open nor Show Items: the tag is the place shown.
- **With several rows selected** the menu holds Move To…, Merge Into… and Delete…
  alone, and each acts on them all.
- An item that the role does not allow is absent, not unavailable. The path bar's
  last part is the plain label it was for someone the menu would hold nothing for.
- F2 and Delete act on the focused folder tile of a tag, and on the selected rows of
  the manager (F2 with one row selected).

### New Tag

([tags-dialogs](mockups/gnome/tags-dialogs.png) (1)) From the manager's header (at
the top level, or inside the one row selected), from New Tag Inside…, and from the
empty page's button. The dialog of [New Collection](#making-a-collection), for a tag:
an `AdwDialog` titled "New Tag", saying where it will be ("In anatomy › hand", "At the
top level"), with an `AdwEntryRow` "Name", "Cancel" and a suggested "Create", which is
unavailable while the name is empty or only spaces.

- Made, the tag shows where it belongs: in the manager its parent's row opens and the
  new row is selected and scrolled to; in the Tags place its tile appears. The app
  goes nowhere.
- **A name a tag has** is refused under the entry, which takes the `error` style:
  "“sketch” is already a tag", or "“doodle” is another name of “sketch”".
  Nothing is offered: the tag wanted exists.
- A name over 128 characters cannot be typed past its limit. A failure says "Couldn't
  create the tag" under the entry, and the dialog stays.

### Edit Tag

([tags-dialogs](mockups/gnome/tags-dialogs.png) (2, 3)) One dialog for a tag's name
and its other names
([decision 0152](../decisions/0152-a-tags-name-and-other-names-are-one-dialog.md)), an
`AdwDialog` 420 sp wide titled "Edit Tag", with "Cancel" (Escape) and a suggested
"Save" in its header.

| Part | Is |
|---|---|
| Name | An `AdwEntryRow`, "Name", holding the present name, selected when the dialog was opened by Rename… or a double-click |
| Other Names | An `AdwPreferencesGroup` with that title and the description "Typing any of these finds this tag". A row for each other name, in name order, with a flat `GtkButton` at its end, `edit-delete-symbolic`, tooltip "Remove" |
| Add | The group's last row, an `AdwEntryRow`, "Add another name", with its apply button: Enter or the button puts the name in the list and empties the row |

- **Nothing is saved until Save**, which sends the whole change as one. Save is
  unavailable while nothing differs, or the name is empty or only spaces. Closing the
  dialog with changes made asks nothing and drops them.
- **A name swapped with another name**: typing one of the tag's own other names as
  its name makes that the name, and the dialog moves the old name into the list,
  where it can be removed.
- **A name another tag has**
  ([decision 0150](../decisions/0150-a-rename-to-a-taken-name-offers-to-merge.md))
  is refused when Save is pressed, on the row it was typed in, which takes the
  `error` style (3):

  | The name typed | Under the row | Offer |
  |---|---|---|
  | As the name, and it is the tag “sketch” | "“sketch” is already a tag" | "Merge Into “sketch”…" |
  | As the name, and it is another name of “sketch” | "“doodle” is another name of “sketch”" | "Merge Into “sketch”…" |
  | As another name, and it is the tag “doodle” | "“doodle” is already a tag" | "Merge “doodle” Into This Tag…" |
  | As another name, and it is another name of “sketch” | "“doodle” is another name of “sketch”" | None |

  The offer is absent where the library would refuse the merge
  ([decision 0153](../decisions/0153-a-tag-is-not-merged-into-a-tag-beneath-it.md)):
  when the tag that would go away has the other beneath it. It is a flat button
  under the message, and asks [the merge's
  question](#merging); when that is answered with Merge and the tag being edited is
  the one merged away, the dialog closes and its other changes are dropped with it.
  When another tag was merged into this one, the dialog stays, with the name now in
  its list.
- **Another name that is the tag's own name, or one already listed,** is not added:
  the row empties and the list stays.
- A name is checked when Save is pressed, by the library: nothing is refused while
  typing but a name that is too long.
- A failure says "Couldn't save the tag" in an `AdwBanner` at the dialog's top, with
  Try Again; "This tag no longer exists" closes the dialog as a toast.
- **What a rename breaks.** A saved search that names the tag by its old name no
  longer finds it, unless that name is kept as another name, and says so itself
  ([search-and-viewing.md](search-and-viewing.md#the-line-with-validation)). The dialog does not keep
  the old name by itself.

### Moving a tag

([tags-move](mockups/gnome/tags-move.png)) A tag moves with everything beneath it
([decision 0149](../decisions/0149-a-tag-is-moved-by-a-drag-and-by-move-to.md)).

**Move To…** opens the chooser of tags (1), which is
[the chooser of collections](#the-chooser) with tags in it:

| Part | Is |
|---|---|
| Header | "Cancel"; "Move “hand”" or "Move 3 Tags"; a suggested "Move" |
| Under it | A `GtkSearchEntry`, "Search tags", where the focus starts, which narrows as [the manager's search](#the-tag-manager) does |
| The list | The tags as a tree under a first row "Top Level", each with `tag-symbolic`, its name and an expander when it holds tags; a tag's children are read when it is opened. The tags being moved, and every tag beneath them, are left out; a tag that is the parent of every tag being moved is dimmed and cannot be picked (2) |

There is no "New Tag…" at its foot.

**Dragging**, with a mouse or a touchpad, for someone who may manage tags:

- **A row of the manager** is dragged with the rows selected with it; a row that is
  not selected is selected alone first. **A tag's folder tile** is dragged by itself:
  it is never selected. The picture under the pointer is `tag-symbolic` on a card with
  the name, or the count ("3 tags").
- **Dropped on a tag** (a row (3), a folder tile, a part of the path bar) the tags
  move inside it. Dropped on "Tags" in the path bar, or in the manager on the strip
  "Move to Top Level" that shows above the tree while a tag is dragged (4), they move
  to the top level.
- **No target shows** for a tag being dragged, a tag beneath one, the parent a
  dragged tag is in already, a collection, or anything else
  ([decision 0143](../decisions/0143-what-takes-no-drop.md)). Tags are in name order:
  nothing is dropped between two.
- **Resting opens**: a drag held for 500 ms over a closed row opens it, and over a
  folder tile or a part of the path bar shows that place, as
  [for collections](#dragging).
- Escape ends the drag and changes nothing.

**What follows a move**, dragged or chosen: the toast "“hand” moved to “anatomy”",
"“hand” moved to the top level" or "3 tags moved to “anatomy”", with Undo, for five
seconds, which puts each tag back under the parent it had. In the manager the new
parent's row opens and the moved rows stay selected. The app goes on showing what it
showed; a tag that is shown keeps its place in Back and its path bar follows.

- A tag implies the tags above it, so a move changes at once what a search for the
  old and the new parents finds. Nothing asks first: the move has an Undo.
- An Undo the library refuses, the old parent being gone or now beneath the tag,
  changes nothing and says "Couldn't undo that", with no button.
- Failures are toasts: "Couldn't move “hand”" or "Couldn't move the selected tags",
  with Try Again where that can help; "This tag no longer exists"; and for a role
  that no longer allows it, "You can no longer manage tags in this library".

### Merging

([tags-dialogs](mockups/gnome/tags-dialogs.png) (4)) Merge Into… puts one tag, or
several, into another
([decision 0146](../decisions/0146-a-merged-tags-names-become-other-names.md)): every
item that carried a merged tag carries the tag it went into, the merged tag's name and
other names become other names of that tag, the tags inside it move inside that tag,
and the merged tag is gone.

- **The chooser** is Move To…'s, titled "Merge “sketchs” Into" or "Merge 3 Tags Into",
  with the suggested button "Merge…" and no "Top Level" row. Nothing is dimmed: a tag
  is merged into its parent like any other. The tags being merged and
  every tag beneath them are left out
  ([decision 0153](../decisions/0153-a-tag-is-not-merged-into-a-tag-beneath-it.md)).
- **Then it asks**, an `AdwAlertDialog`:

  | Merging | Heading | Body |
  |---|---|---|
  | One tag | "Merge “sketchs” Into “sketch”?" | "The 214 items tagged “sketchs” will be tagged “sketch”, and “sketchs” becomes another name for it. This can't be undone." With tags inside it, after the first sentence: "The 2 tags inside it move into “sketch”." |
  | Several | "Merge 3 Tags Into “sketch”?" | "Items tagged with them will be tagged “sketch”, and their names become other names for it. Tags inside them move into “sketch”. This can't be undone." |

  The responses are "Cancel", the default and Escape's, and "Merge" in the
  `destructive` style, its keys guarded as
  [Delete Permanently](#delete-permanently)'s are. "The 214 items" is the number that
  carry the tag itself, as the person sees them: "1 item"; with none that the person sees
  but some they do not, "Items tagged “sketchs” will be tagged “sketch”, and …"; and
  with none at all, "No items are tagged “sketchs”. It becomes another name for
  “sketch”."
- **Afterwards** a toast, for five seconds, with no button: "“sketchs” merged into
  “sketch”", "3 tags merged into “sketch”". In the manager the row of the tag merged
  into is selected and scrolled to. When the place shown was a merged tag, the
  app shows the tag it went into, as a visit, and places of the merged tag left in
  Back show "This Tag No Longer Exists" when they are gone back to. A tag that was
  inside it is still there: shown, it stays, and its path bar follows.
- Failures are toasts: "Couldn't merge “sketchs”", "Couldn't merge the selected
  tags", with Try Again where that can help, and the two a move has.
- A saved search that named a merged tag goes on finding its items: the name is
  still one of the tag's.

### Deleting a tag

([tags-dialogs](mockups/gnome/tags-dialogs.png) (5)) Deleting a tag takes it off
every item; the tags inside it move up to its parent, or to the top level.

- **Delete… asks first**
  ([decision 0147](../decisions/0147-deleting-a-tag-asks-first-unless-nothing-uses-it.md)),
  an `AdwAlertDialog`:

  | Deleting | Heading | Body |
  |---|---|---|
  | One tag | "Delete “sketchs”?" | "It will be removed from 214 items. This can't be undone." With tags inside it, after the first sentence: "The 2 tags inside it move up to “anatomy”." or "… move up to the top level." |
  | One tag that only items the person does not see carry | The same | "It will be removed from the items that carry it. This can't be undone." |
  | One tag that no item carries and that holds tags | The same | "No items carry it. The 2 tags inside it move up to “anatomy”. This can't be undone." |
  | Several | "Delete 3 Tags?" | "They will be removed from the items that carry them. Tags inside them move up. This can't be undone." |

  with "Cancel", the default and Escape's, and "Delete" in the `destructive` style,
  guarded as above.
- **A tag nothing uses is deleted without the question**: one that no item in the
  library carries and that holds no tags. Several are, when that is so of each.
- **No toast follows** and there is no Undo. In the manager the selection goes to the
  row that followed. When the place shown was the tag, the app shows its parent, or
  the top level of Tags, as a visit; places of it left in Back show "This Tag No
  Longer Exists" when they are gone back to.
- **The library says whether to ask.** Delete… first asks it to delete the tags only
  if nothing uses them; its refusal carries the numbers the question shows, and
  "Delete" then deletes them whatever uses them. So a tag that came into use
  meanwhile is asked about, not lost.
- Failures are toasts: "Couldn't delete “sketchs”", "Couldn't delete the selected
  tags", with Try Again where that can help, and "You can no longer manage tags in
  this library". A tag already gone is passed over.
- A saved search that names a deleted tag says so itself
  ([search-and-viewing.md](search-and-viewing.md#the-line-with-validation)).

### Tags in a narrow window

([tags-narrow](mockups/gnome/tags-narrow.png)) At 360 sp:

- **The manager** (1) fills the window, its rows as wide as it is: a row is 56 sp
  high, with the other names on a second line under the name. The count and the menu
  button stay at its end.
- **Selecting** has no Ctrl or Shift on a touch screen: a long press on a row opens
  its menu, and one tag is acted on at a time there.
- **The dialogs and the chooser** (2) are sheets from the bottom, as `AdwDialog` makes
  them.
- **Manage Tags** is in the main menu alone under 500 sp: the row above the grid has
  no room for its button.
- A touch screen has no drag: Move To… is the way.

## Library Settings

Designed by `design-gnome-library-settings` on 2026-12-30 from
[interaction.md](interaction.md#library-settings), and **not built**: the library's
name, a person's own devices and adding one, sharing, people and their roles, invites,
who may see sensitive items, and problems. What it asks of the library and the core is
in [server.md](server.md#library-settings) and [core.md](core.md#library-settings).
Pictures: [settings-library](mockups/gnome/settings-library.png),
[settings-person](mockups/gnome/settings-person.png),
[settings-invite](mockups/gnome/settings-invite.png),
[settings-devices](mockups/gnome/settings-devices.png),
[settings-problems](mockups/gnome/settings-problems.png) and
[settings-narrow](mockups/gnome/settings-narrow.png).

It is of the library being shown, and everyone has it. Who sees what follows the roles
([auth.md](auth.md#users-and-roles)): Sharing, People and Problems, and the editing of
the library's name, are there for someone who may administer and absent for anyone
else, and come and go at once when the role changes while the dialog is open.

### The dialog

([settings-library](mockups/gnome/settings-library.png)) An `AdwPreferencesDialog`
without search, of one `AdwPreferencesPage` titled "Library Settings" (1); everything
deeper is a page pushed onto it (`push_subpage`), with the dialog's own back button.
It has the size libadwaita gives a preferences dialog and, in a narrow window, fills
it ([below](#library-settings-in-a-narrow-window)).

- **The ways there**: Library Settings in [the main menu](#the-main-menu), above
  Preferences, for everyone. Share With Other Devices in the main menu, and
  Preferences' row of that name, open it with [Add a Device](#add-a-device) pushed
  ([decision 0207](../decisions/0207-sharing-and-adding-a-device-are-in-library-settings.md)).
  It has no key.
- **With no library to show**, and for the library on this computer while it is
  stopped or could not start, the menu's items are absent and an open dialog closes,
  as the dialog of M2 does; an automatic restart leaves it open.
- **Escape and the back button** go back a page, and from the first page close the
  dialog. Nothing in it waits to be saved: every row changes the library when it is
  used.
- **What it reads** it reads when it opens and follows after: each group shows an
  `AdwSpinner` row until its list is there, and a row "Couldn't load", with Try
  Again, when it cannot be read.
- **When the library cannot be reached**, an `AdwBanner` across the top of every page
  says "The library cannot be reached", what was read stays, and every control that
  would change the library is unavailable until it is back.
- **Someone who stops being an admin** while the dialog is open, by another admin's
  hand, is taken back to the first page, which loses its admin's groups, with the
  toast "You can no longer change these settings". **When the library no longer
  accepts this device**, or another library becomes the one shown, the dialog closes.
- **A change that fails** puts its control back and says so in a toast of the dialog
  (`AdwPreferencesDialog`'s `add_toast`), in the words of
  [the starting copy](#starting-copy-of-library-settings).

The first page's groups, in order:

| Group | For | Holds |
|---|---|---|
| Library | Everyone | The library's **Name** (2): for an admin an `AdwEntryRow` with its apply button, saved by the button or Enter; for anyone else a row in the `property` style |
| You (3) | Everyone | One `AdwActionRow`: an `AdwAvatar` of 32 sp from the person's name, the name as title, the role as subtitle ("Viewer", "Editor", "Admin", and for the library's owner "Admin · Owner of the library"). For an admin it is activatable and pushes [their own page](#a-persons-page) |
| Your Devices (4) | Everyone | [Below](#your-devices) |
| Sharing (5) | An admin | [Below](#sharing) |
| People (6) | An admin | [Below](#people) |
| Problems (7) | An admin | One row, "Problems", with `go-next-symbolic`, subtitle "Nothing has failed", "1 job failed" or "3 jobs failed", which pushes [Problems](#problems) |

[Fields](#fields) adds its group after People, for someone who may define fields,
and `design-gnome-moving-in` its own after that.

- **The name** is trimmed and, as a person's name is, not empty, at most 64 characters
  and without control characters. The apply button is unavailable while the entry is
  blank; a name the library refuses gives the row the `error` style and the toast
  "That name can't be used". Saved, the sidebar's header and every paired device show
  it.

### Your Devices

([settings-devices](mockups/gnome/settings-devices.png)) The devices paired as the
person looking, as the library lists them: the computer that holds the library first,
then the others, by name.

- **A row** is an `AdwActionRow`: the device's name; as subtitle "This computer" for
  the device in hand (1), "The computer that holds the library" for that one seen
  from elsewhere, and otherwise when it was last seen, "Last seen today", "Last seen
  yesterday", "Last seen 12 December" or "Not seen yet" (2). `last_seen_at` is to
  the minute and the row says the day.
- **This device** has a flat `document-edit-symbolic` button, tooltip "Rename", which
  opens an `AdwAlertDialog` "Rename This Device" with an entry holding the name,
  Cancel and Rename (suggested), as [renaming a collection](#rename-move-to-and-delete)
  does. A refused name keeps the dialog open with the entry in the `error` style and
  "That name can't be used" under it.
- **Any other** has a flat `user-trash-symbolic` button, tooltip "Remove Device" (3),
  which asks ([Removing a device](#removing-a-device)). The computer that holds the
  library has none, and neither has this device: leaving a library from the device in
  hand is [Libraries](#the-main-menu)' (`design-gnome-libraries`).
- **Add a Device** (4) is the group's last row, with `go-next-symbolic`, and pushes
  [its page](#add-a-device).
- A device added or removed anywhere shows at once.

#### Add a Device

A pushed page titled "Add a Device" (5), holding what M2's dialog held in its group of
that name ([Share With Other Devices](#share-with-other-devices)): "Scan this with
Hoard on the device. It becomes one of your devices.", the code as a QR code on a
white rounded square about 250 sp across in a card, "Works once, for the next 10
minutes" counted down by the minute, "Copy Link" and "New Code", with the same
spinner, the same "Couldn't make a code" and the same words for a link too long for a
code. A code is made when the page shows, kept fresh while it shows, and withdrawn
when it is left. **When a device uses it**, the dialog's toast names it, "“Pixel 9”
was added", a new code takes its place, and the device is in Your Devices.

**While the library is not shared** (6) the page is an `AdwStatusPage`:
`phone-symbolic`, "Only This Computer", "The library cannot be reached from the
network. Turn sharing on to add a phone or another computer.", and a pill button
"Share on the Network" (suggested), which turns [sharing](#sharing) on and, once it
is, shows the code. If sharing cannot be turned on, the page stays and the dialog's
toast says "Sharing could not be turned on" with the reason. Only the library's
owner, on the computer that holds it, ever sees this: every other device reaches the
library over the network. A library that is shared and has no address to give is
"Couldn't make a code", as in M2's dialog.

#### Removing a device

An `AdwAlertDialog`: "Remove “Pixel 9”?", "It stops working at once, and must be added
again to reach this library.", Cancel and Remove (destructive); Escape is Cancel and
Enter does nothing. Then the row goes and a toast says "“Pixel 9” was removed". It has
no Undo: the device's token is gone
([auth.md](auth.md#devices-and-tokens)). A device already gone is taken as removed.

### Sharing

([settings-devices](mockups/gnome/settings-devices.png) (7)) For an admin.

- **On the computer that holds the library** it is what M2's dialog held: **Share on
  the Network**, an `AdwSwitchRow`, "Other devices can reach this library while Hoard
  is running", off in a new library; while on, a row in the `property` style for each
  **Address** the library reports, Tailscale's first, with its flat
  `edit-copy-symbolic` button and the toast "Address copied to clipboard", an
  `AdwSpinner` in the address's place until the listener is open; and, when the
  listener could not be opened, the switch back at off and a row "Sharing could not
  be turned on" with the reason until it is tried again or the dialog closed. Turning
  it off closes the listener at once, without asking; paired devices stay paired.
- **On any other device** the group holds the address rows alone, under the
  description "Sharing is turned on and off on the computer that holds the library."
  (8). A switch here could only cut this device off.
- The main window still shows no sign that the library is shared; Background Apps
  and Preferences say it.

### People

([settings-library](mockups/gnome/settings-library.png) (6)) For an admin: everyone in
the library, the owner first, then by name, and after them the invites that are
waiting.

- **The group's header** has, at its end, a flat button "Invite…" with
  `list-add-symbolic` (8), which pushes [Invite Someone](#invite-someone).
- **A person's row** is an `AdwActionRow`: an `AdwAvatar` of 32 sp, the name, the role
  as subtitle, with "Owner" before it for the library's owner and "You" after it for
  the person looking ("Owner · Admin · You"), and `go-next-symbolic`. It pushes
  [the person's page](#a-persons-page).
- **A waiting invite's row** (9) has a dimmed avatar, the name it was made for, the
  subtitle "Invited as an editor · runs out in 23 hours" (by the hour; "in less than
  an hour" at the end) and a flat button "Withdraw". Withdraw does not ask: the row
  goes and a toast says "The invite for Mira was withdrawn". A row whose invite is
  used becomes the person's; one that runs out goes. Withdrawing one that was used a
  moment before says "Mira has already joined" instead.
- Another admin's changes show at once.

### A person's page

([settings-person](mockups/gnome/settings-person.png)) Pushed from People, titled with
the person's name (1).

- **Name** (2), an `AdwEntryRow` with its apply button. A name another person has is
  refused: the row takes the `error` style and the toast says "Someone else in the
  library has that name"; any other refusal says "That name can't be used".
- **Role** (3), an `AdwComboRow` of "Viewer", "Editor" and "Admin", under the group's
  description: "A viewer looks and searches. An editor also adds, edits and
  organises. An admin also manages tags, people and these settings, and empties the
  Trash." Choosing one changes the role at once; the row is unavailable until the
  library has answered. For the library's owner it is a row in the `property` style
  that reads "Admin", with the subtitle "The owner of the library is always an admin"
  (7).
- **Giving up one's own admin role** asks first, in an `AdwAlertDialog`: "Stop Being
  an Admin?", "You won't be able to change these settings any more. Only another
  admin can make you one again.", Cancel and Change Role (destructive). Then the page
  pops and the first page loses its admin's groups.
- **May See Sensitive Items** (4), an `AdwSwitchRow`, "They choose on each of their
  devices whether to show them". It is the grant of
  [auth.md](auth.md#sensitive-items); the second switch is the person's own, in
  [Preferences](#preferences).
- **Devices** (5), a group of the person's devices, each row as in
  [Your Devices](#your-devices) with its Remove Device button, the computer that
  holds the library without one. On one's own page this device has none either. For
  a person with no device left the group holds one dimmed row: "No devices. To let
  Mira back in, remove them and invite them again." (owner, 2026-12-30; an admin
  adding a device for someone is issue #439)
- **Remove From Library…** (6), an `AdwButtonRow` in the `destructive-action` style,
  in a group of its own at the foot. Absent for the library's owner and on one's own
  page. It asks, in an `AdwAlertDialog`: "Remove Mira?", "Their 2 devices stop
  working at once. What they added stays in the library. This can't be undone." (for
  one device "Their device stops", for none the sentence is left out), Cancel and
  Remove (destructive). While the devices are not read, the sentence about them is
  left out too. Then the page pops and a toast says "Mira was removed".
- **A person removed from elsewhere** while their page is open: the page pops with
  the same toast.

### Invite Someone

([settings-invite](mockups/gnome/settings-invite.png)) A pushed page titled "Invite
Someone".

- **First** (1) a group of two rows, **Name**, an `AdwEntryRow`, and **Role**, an
  `AdwComboRow` that starts at "Viewer", under the description "They join under this
  name with the device they open the invite on.", and a pill button "Create Invite"
  (suggested), unavailable while the name is blank. Enter in the name does the same.
  A name a person has is refused in the row, as on a person's page.
- **Then** the page shows the invite (2), titled "Invite for Mira": "Send this to
  Mira, or let them scan it with Hoard. It works once, for the next 24 hours.", the
  code as a QR code in the card of [Add a Device](#add-a-device), "Copy Link" (toast
  "Link copied to clipboard"), and under it, dimmed, "This is the only time the link
  is shown." There is no New Code: an invite is made on purpose, one at a time.
- **Going back** leaves the invite waiting in [People](#people) (3). Its link cannot
  be shown again: the library keeps only its hash
  ([decision 0208](../decisions/0208-every-admin-sees-the-invites-that-are-waiting.md)).
- **When it is used while the page shows** (4), the card gives way to an
  `AdwStatusPage`: `emblem-ok-symbolic`, "Mira Joined", "With “Pixel 9”." and a
  button "Done" that goes back. Used after the page was left, the dialog's toast
  says "Mira joined with “Pixel 9”" to the admin who made it, while the dialog is
  open.
- **Withdrawn by another admin, or run out, while the page shows**: the card gives
  way to an `AdwStatusPage`, `dialog-warning-symbolic`, "Invite Withdrawn" or "Invite
  Ran Out", "Mira can no longer use it.", with "Done".
- **While the library is not shared** the page is the status page of
  [Add a Device](#add-a-device), with the same button, and then the form.
- **If the invite cannot be made** a toast says "Couldn't make the invite" and the
  form stays as it was.

### Problems

([settings-problems](mockups/gnome/settings-problems.png)) A pushed page titled
"Problems": the library's jobs that failed for good, newest first
([interaction.md](interaction.md#library-settings)).

- **A row** (1) is an `AdwExpanderRow`. Its title says what the job was doing:

  | Job | Title |
  |---|---|
  | `probe` | Couldn't read a file |
  | `convert` | Couldn't convert a file |
  | `thumbnails` | Couldn't make a thumbnail |
  | `purge` | Couldn't finish deleting from the Trash |
  | `reconcile` | Couldn't check the library's files |
  | Any other | "A job failed", with the library's name for the kind after it |

  Its subtitle is the item's title, or its file's name where it has none, and when:
  "IMG_2041.jpg · 2 days ago". For an item the person does not see it reads "An item
  you don't see", for one that is gone "An item that is gone", and a job that is of
  no item has the time alone. The time is "2 hours ago" within a day, "2 days ago"
  within a week, and the day after that, "12 December", with the year for another
  year. A kind added later brings its title with its slice.
- **At the row's end** (2) are two flat buttons: `view-refresh-symbolic`, tooltip "Try
  Again", absent where the library says the job cannot be run again, and
  `window-close-symbolic`, tooltip "Dismiss". A file the library refused is gone with
  its item, so most problems of reading and converting have Dismiss alone
  ([server.md](server.md#library-settings)).
- **Opened** (3), the row shows the error in the library's own words, as selectable
  text in the `monospace` and `caption` styles, with a flat `edit-copy-symbolic`
  button, tooltip "Copy", toast "Error copied to clipboard". It is not translated.
- **Try Again** takes the row away and says "Trying again" in a toast. The job runs
  as a new one does; if it fails for good again it is a problem again. A thumbnail
  made so appears on its tile in place.
- **Dismiss** takes the row away without a toast. **Dismiss All** (4), a flat button
  at the end of the group's header, takes every one away and says "5 problems
  dismissed". Neither asks and neither has an Undo: a dismissed problem is only
  forgotten, and what it was about is as it was.
- **Read in pages** of 100 as the list is scrolled, the latest to fail first; a
  change keeps the scroll where it is. Dismiss All takes those not yet read too, up
  to the moment the list was last read. A problem that another admin
  dismisses or tries again, one the library forgets after 30 days, and a new one
  show at once.
- **With none** (5) the page is an `AdwStatusPage`: `emblem-ok-symbolic`, "No
  Problems", "Nothing the library tried has failed."

#### The sign outside

([settings-problems](mockups/gnome/settings-problems.png) (6);
[decision 0206](../decisions/0206-an-admin-sees-a-sign-of-failed-jobs-outside-library-settings.md))
While the library holds a problem, an admin sees:

- **A dot on the main menu's button**, 8 sp across in the `warning` colour, at its top
  end corner, drawn by a `GtkOverlay` over the button's icon. The button's tooltip and
  accessible name become "Main Menu, the library has problems". In a window under
  700 sp, where the sidebar is behind its button in the content header, that button
  carries the dot too.
- **The count on the menu's item**: Library Settings is followed by the number in a
  small pill in the `warning` style, a custom child of the `GtkPopoverMenu`.
- **The Problems row's subtitle**, on the first page.

It is one number for the library, not for the person: when any admin dismisses the
last problem it goes for all. Nobody who is not an admin sees any of it.

### Fields

Designed by `design-gnome-fields` on 2026-12-30 from
[interaction.md](interaction.md#fields), and **not built**. Pictures:
[fields-page](mockups/gnome/fields-page.png), [fields-one](mockups/gnome/fields-one.png)
and [fields-narrow](mockups/gnome/fields-narrow.png). What it asks of the library and
the core is in [server.md](server.md#managing-fields) and [core.md](core.md#fields).

For someone who may define fields, the first page of Library Settings has a group
**Fields** after People: one row, "Fields", with `go-next-symbolic` and the subtitle
"3 custom fields" ("1 custom field", "No custom fields"), followed by ", 1 hidden"
when built-in fields are hidden. It pushes the Fields page.

#### The Fields page

([fields-page](mockups/gnome/fields-page.png)) A pushed page titled "Fields", of two
groups.

- **Built-in** (1), under the description "Hide the ones this library doesn't use.
  Their values are kept.": an `AdwSwitchRow` each for Rating, Artist, Album, Source
  and Created, in that order, on while the field is shown. A switch changes the
  library at once and is unavailable until it has answered; a change that fails puts
  it back with the toast "Couldn't change which fields are shown".
- **Custom** (2), with a flat button "New…" with `list-add-symbolic` at the end of its
  header (3), which pushes [New Field](#a-fields-page): a row for each custom field in
  the library's order, an `AdwActionRow` with a `list-drag-handle-symbolic` handle at
  its start (4; the mockups draw it as three dots), the field's name, its type as subtitle ("Text", "Number", "Date",
  "Web address", "Single choice", "Yes or no"), and `go-next-symbolic`. A row pushes
  [the field's page](#a-fields-page). A field of a type this version does not know
  shows the library's word for the type, and its page offers the name, the key and
  Delete alone.
- **With no custom field** the group holds one dimmed row: "No custom fields. A
  field adds a row to every item's details."
- **Putting them in order** (5): a row is dragged by its handle, the others parting
  to show where it would go, as [a collection is reordered](#reordering); and with
  the focus on a row Ctrl+Shift+Up and Ctrl+Shift+Down move it one place, the keys the
  [pages of an item](#putting-pages-in-order) use across. Each move is saved as it
  is made; one that fails puts the row back with "Couldn't move the field".
- A field made, changed, moved or deleted elsewhere shows at once.

#### A field's page

([fields-one](mockups/gnome/fields-one.png)) Pushed from a field's row, titled with
the field's name; New Field is the same page, titled "New Field", with a pill button
"Add Field" (suggested) at its foot (1) and nothing saved until it is used.

- **Name** (2), an `AdwEntryRow`, with its apply button on a field that exists.
- **Name in Searches** (3), an `AdwEntryRow` holding the key, with the group's
  description under it: "Find items by it with medium:oil", written with the key as
  it stands and a sample of the type: `medium:oil` for a choice (its first) or
  text, `price:>100` for a number, `bought:2026` for a date, `link:example.org` for
  a web address, `signed:yes` for a yes or no. On New Field it follows the name as
  it is typed, as the core makes it ([core.md](core.md#fields)): lowercase; a run of
  what a query cannot write becomes one `_`; none at the ends, and no `-` at the
  start; at most 64 characters; and `_field` after a word that is a built-in
  field's, the query language's or a sort's, so "Rating" gives `rating_field`. A
  name with nothing a query can write leaves it empty. A key another field has is
  offered as it is, and refused when the field is added. It stops following once it
  is edited by hand. On a field that exists it changes only by hand,
  with its apply button.
- **Type** (4), an `AdwComboRow` of the six types, starting at "Text" on New Field.
  On a field that exists it is offered while no item has a value; otherwise it is a
  row in the `property` style with the subtitle "214 items have a value, so the type
  can't change" (5), read again whenever fields change and when a change is
  refused. Choosing "Single choice" shows the Choices group with one empty row, and
  the type is saved with the first choice, when that is applied. Choosing another
  type for a choice field takes its choices away with it, without asking: no item
  has one.
- **Choices** (6), a group shown for Single choice: a row for each choice in its
  order, an `AdwEntryRow` with a drag handle at its start and a flat
  `user-trash-symbolic` button, tooltip "Remove Choice", at its end; and a last row
  "Add Choice" with `list-add-symbolic`, which adds an empty row with the focus in
  it. A choice is renamed in its row, applied by Enter or its apply button; reordered
  by its handle or Ctrl+Shift+Up and Down. On New Field the group starts with one
  empty row, and Add Field is unavailable until the name, the key and, for a choice
  field, one choice are filled.
- **Removing a choice** that no item has takes the row away. One that items have is
  refused: the dialog's toast says "12 items have “Oil”, counting the Trash and any
  you don't see. Give them another choice first." The last choice has no Remove
  button.
- **Refusals** show in the row, with the `error` style, and a toast: "Another field
  is called Medium"; "Another field is found by medium"; "A search can't write that
  name" for a key with a space, a quote, a colon or a bracket, one that starts with
  `-` or is over 64 characters, or one that is a built-in field's, a word of the
  query language or a sort's; "Two choices can't have the same name"; "That name
  can't be used" for a name or a choice that is blank, too long or holds a control
  character.
- **Delete Field…** (7), an `AdwButtonRow` in the `destructive-action` style in a
  group of its own at the foot, on a field that exists. A field no item has a value
  for is deleted at once: the app asks the library to delete it only if that is so,
  and the library's refusal, with its count, brings the question instead. Otherwise
  an `AdwAlertDialog` asks: "Delete “Medium”?", "214 items lose their value for it,
  counting the Trash and any you don't see. This can't be undone.", Cancel and Delete
  (destructive) (8). Then the page pops and a toast says "“Medium” was deleted".
- **A field deleted from elsewhere** while its page is open pops the page with the
  same toast.

#### Where fields show

- [The details](#details) and [the details of a selection](#the-details-of-a-selection)
  leave out a hidden built-in field's row and list the custom fields in the
  library's order. A row leaves while it is being edited only once its edit is saved
  or thrown away.
- [View Options](#view-options) leaves a hidden field out of Sort, but for the one
  the place is in, and lists the custom fields in the library's order; a slideshow's
  [Sort By](#a-slideshows-page) does the same.
- [Suggestions](#suggestions) leave a hidden field's key and values out.

#### Fields in a narrow window

([fields-narrow](mockups/gnome/fields-narrow.png)) The pages fill the window with the
rest of Library Settings. A row's drag handle stays; with no pointer, the keys move
it.

### Export and Import

Designed by `design-gnome-moving-in` on 2026-12-30 from
[interaction.md](interaction.md#export-and-import), and **not built**. Pictures:
[moving-export](mockups/gnome/moving-export.png),
[moving-import](mockups/gnome/moving-import.png) and
[moving-narrow](mockups/gnome/moving-narrow.png): in a narrow window Add From an
Address is a sheet from the bottom ((1) there) and the two pages fill the window with
the rest of Library Settings ((2) there).

A group "Export and Import" at the foot of the first page (1), for someone who may
administer, only while the library shown is the one on this computer: two rows, each
with a chevron.

- **Export** pushes [its page](#the-export-page). Its subtitle is "Write the whole
  library to a folder"; while one runs, "Exporting… 25%"; after one, "Exported
  yesterday" or "The last export did not finish", for as long as the library
  remembers its last export: one cut short by the library stopping is said so at
  the next start, and any is forgotten at the start after.
- **Import** pushes [its page](#the-import-page). Its subtitle is "Bring in a library
  that was exported". While the library is not empty the row is unavailable and its
  subtitle is "Only a new, empty library can take an import" (2).

#### The Export page

([moving-export](mockups/gnome/moving-export.png)) Pushed, titled "Export".

- **What it will hold** (3): a line at the top, "12,304 items, about 48 GB", read as
  the page opens, and under it "Everything in the library, sensitive items and the
  Trash included. Nothing in an export is encrypted."
- **"Folder"** (4), an `AdwActionRow` whose subtitle is the folder chosen, or "None
  chosen", with the button "Choose…", which opens the system's chooser for a folder
  (`GtkFileDialog`, "Choose a Folder"). The export is a new folder inside it, named
  for the library and the day.
- **"Include People and Devices"** (5), an `AdwSwitchRow`, off: "So that paired
  devices keep working after a move. Anyone who has the export can then act as
  them."
- **Export** (6), a suggested pill under the groups, unavailable until a folder is
  chosen. It starts the export and the page shows it running.
- **While it runs** (7) the groups are replaced by a row "Exporting… 3,120 of 12,304
  items" with a `GtkProgressBar` and the button "Cancel". The dialog can be closed
  and Hoard used: the export is of the library as it was when it began. Cancel asks
  nothing and removes what was written.
- **When it ends** (8), a toast in the window and, with the window closed, a
  notification: "Library exported", with "Show Folder", which opens the folder in the
  system's file manager. The page returns to its rows.
- **When it cannot start or stops**, a row in the `error` style above Export says
  why (9): "Not enough room there: 48 GB needed, 31 GB free"; "Hoard can't write to
  that folder", also for one inside the library's own; "Something else is being
  exported or imported"; "The export stopped: the disk filled up"; "The export
  stopped: the folder is gone"; "The export was interrupted", after the library
  stopped during one; "The export stopped" for anything else. What a stopped export wrote is
  left in a folder whose name ends ".incomplete", and the row says so.
- **Closing Hoard** during an export is
  [closing while files are being added](#closing-while-files-are-being-added): with
  Run in Background on it goes on; otherwise the question there names the export,
  "An export is still running. Quitting stops it."

#### The Import page

([moving-import](mockups/gnome/moving-import.png)) Pushed, titled "Import".

- **"Export to Import"** (1), a row with "Choose…", the system's chooser for a
  folder. Hoard then reads what the export says of itself, with a spinner in the row.
- **What it holds** (2), a group of rows in the `property` style once it is read:
  "Library" (its name), "Exported" (the day), "Items" ("12,304, 48 GB") and "People
  and Devices" ("3 people, 5 devices", or "Not in this export").
- **"Bring People and Devices"** (3), an `AdwSwitchRow`, there only when the export
  has them, and on: "This library gets the export's people, and their devices keep
  working once they can reach this computer."
- Under the groups: "This library becomes “Home”: its name, tags, collections and
  fields are the export's." and the suggested pill **Import** (4).
- **Refused** (5), in the `error` style under the first row: "That folder isn't a
  Hoard export"; "That export was not finished"; "That export was made by a newer
  Hoard. Update Hoard to import it."; "Not enough room on this computer: 48 GB
  needed, 31 GB free"; "This library is no longer empty".
- **While it runs** (6) the dialog closes and the window shows the import in place
  of the library, as [a starting state](#starting), whose table gains it and the
  button below when this is built: an `AdwStatusPage` with an
  `AdwSpinnerPaintable`, "Importing Home…", "3,120 of 12,304 items", a
  `GtkProgressBar` and the button "Cancel". Add, search and the main menu's Library
  Settings are unavailable. Cancel asks in an `AdwAlertDialog`: "Stop Importing?",
  "What was imported so far is removed, and the library is empty again.", "Keep
  Importing" and the destructive "Stop" (7).
- **When it ends** the window shows the library at All, its items appearing as they
  are made ready, and a toast says "Library imported". **When it fails** the page
  becomes "The Import Stopped", the reason in a sentence, "The library is as it was
  before.", and the button "Close", which shows the empty library.
- **An empty library's first page** ([Starting](#starting), "Add Your First Files")
  gains, under its button, the flat button "Import a Library…" (8) for someone who
  may administer on the library's computer; it opens Library Settings at this page.
- Closing Hoard during an import is as during an export, and stopping the library
  ends the import with the library as it was before.
- While a paired library is the one shown ([Libraries](#libraries)), the window
  stays on it; the library button still switches, and the library on this computer
  shows the import when it is chosen.

### Library Settings in a narrow window

([settings-narrow](mockups/gnome/settings-narrow.png)) Under 450 sp of width the
dialog fills the window, as `AdwDialog` does by itself, and scrolls. Rows keep their
shape; a long name ellipsizes at its end; the QR code's card keeps 250 sp, which a
window of 360 sp holds. Questions are `AdwAlertDialog`s, which become sheets from the
bottom ([narrow-dialogs](mockups/gnome/narrow-dialogs.png)).

### Starting copy of Library Settings

| Where | Copy |
|---|---|
| A failed change of a role | Couldn't change Mira's role |
| Of the grant | Couldn't change what Mira may see |
| Of a name | Couldn't rename Mira; Couldn't rename the library; Couldn't rename this device |
| Removing | Couldn't remove Mira; Couldn't remove “Pixel 9” |
| Withdrawing | Couldn't withdraw the invite; Mira has already joined |
| A problem | Couldn't try again; Couldn't dismiss the problem |
| Someone not allowed any more | You can no longer change these settings |
| Fields | Couldn't add the field; Couldn't rename the field; Couldn't change its name in searches; Couldn't change the type; Couldn't change the choices; Couldn't move the field; Couldn't delete the field; That field is gone |
| A type that items took a value for meanwhile | 3 items have a value now, so the type can't change |
| Add From an Address | Add From an Address…; Address; Add; and the sentences of its two tables |
| Export and Import | Export and Import; Export; Write the whole library to a folder; Import; Bring in a library that was exported; Include People and Devices; Bring People and Devices; Choose…; Library exported; Show Folder; Library imported; Importing Home…; Stop Importing?; The Import Stopped |

## Share With Other Devices

What M2 built, and what the app shows until `gnome-settings-devices` is built: the
switch and the code then live in [Library Settings](#library-settings), as its
[Sharing](#sharing) group and its [Add a Device](#add-a-device) page, this dialog goes,
and the menu's item and Preferences' row open Library Settings instead
([decision 0207](../decisions/0207-sharing-and-adding-a-device-are-in-library-settings.md)).

Pictures: [share](mockups/gnome/share.png). An `AdwDialog` from the main menu, 520 sp
wide and as tall as its content, scrolling only in a window too short for it (1), a
sheet from the bottom in a narrow window
([narrow-dialogs](mockups/gnome/narrow-dialogs.png) (2)). Only an admin of the library sees
the menu item; the owner of the bundled library is one ([auth.md](auth.md)).

- **Share on the Network**, an `AdwSwitchRow` with the subtitle "Other devices can
  reach this library while Hoard is running", off in a new library. Off, the rest of
  the dialog is an `AdwStatusPage`: `phone-symbolic`, "Only This Computer", "The
  library cannot be reached from the network. Turn sharing on to add a phone or another
  computer."
- **On** (2): the server opens its network listener. A row in the `property` style
  under the switch gives the **Address** (3), with a flat `edit-copy-symbolic` button,
  tooltip "Copy", and the toast "Address copied to clipboard". There is one such row
  for each address the server reports, Tailscale's first
  ([server.md](server.md#listening)); the code under them holds them all. Until the listener is open the row holds an
  `AdwSpinner` in the address's place.
- Turning it off closes the listener at once, without asking. Paired devices stay
  paired and work again when it is back on.
- **If the listener cannot be opened** (7) the switch returns to off and a row under
  it says "Sharing could not be turned on" with the reason, such as "Port 4673 is
  being used by another app", until the switch is tried again or the dialog is closed.
- **Add a Device**, a group shown while sharing is on: "Scan this with Hoard on the
  device. It becomes one of your devices." Under it the code as a QR code on a white
  rounded square about 250 sp across, quiet zone included, in a card that follows the
  light or dark style, so a dark desktop shows no other white (4), then "Works once,
  for the next 10 minutes", counted down by the minute (5), then "Copy Link" (toast
  "Link copied to clipboard") and "New Code", which throws the code away for a fresh
  one. The card keeps the code's height whatever it holds. While a code is being made
  it holds an `AdwSpinner`; if one cannot be made it holds "Couldn't make a code", the
  reason, and "Try Again", and Copy Link is unavailable. A link too long for a QR code
  shows "This link is too long for a code. Copy it instead." where the code would be, with
  Copy Link and New Code under it (owner, 2026-12-22, issue #164).
- A code is made when the group first shows, and again by itself whenever one runs
  out or is used. **When a device uses it**, a toast in the dialog names the device,
  "“Pixel 9” was added", and a new code takes its place (6), so devices can be added
  one after another. The dialog does not close.
- **If the library stops or cannot start**, the dialog closes, and it cannot be opened (the
  menu's item and Preferences' row are gone) until the library is being started again. An
  automatic restart leaves it open (owner, 2026-12-23).
- The main window shows no sign that the library is shared (owner, 2026-12-08).
  Background Apps and Preferences say it.
- Focus starts on the switch. Escape closes the dialog; sharing stays as it was set.

## Libraries

Designed by `design-gnome-libraries` on 2026-12-30 from
[interaction.md](interaction.md#several-libraries), and **not built**: the libraries
this computer is paired with beside its own, switching between them, pairing by a
link, managing and forgetting them, and what a paired library shows when it cannot be
reached. Where their tokens are kept and how a link reaches the app are in
[gnome.md](gnome.md#tokens); what it asks of the core is in
[core.md](core.md#libraries-on-gnome). Pictures:
[libraries-switch](mockups/gnome/libraries-switch.png),
[libraries-pair](mockups/gnome/libraries-pair.png),
[libraries-manage](mockups/gnome/libraries-manage.png),
[libraries-states](mockups/gnome/libraries-states.png) and
[libraries-narrow](mockups/gnome/libraries-narrow.png).

The library on this computer is always there and always first, and the app still
opens with nothing asked. Until another library is paired, all that shows of this
section is the library button and the main menu's Libraries.

Paired libraries do not wait for the library on this computer (owner, 2026-12-30):
while that one is starting, upgrading or could not start, the library button, pairing
and every paired library work, and it shows its own [starting states](#starting) when
it is the one shown ([core.md](core.md#libraries-on-gnome)). A paired library that was
the one last shown is shown from the start.

### The library button

([libraries-switch](mockups/gnome/libraries-switch.png)) The title of the sidebar's
header is a flat `GtkMenuButton` (1) in place of the word "Hoard": the name of the
library shown, cut with an ellipsis when it is long, and `pan-down-symbolic` after
it. Its tooltip is "Libraries". It has no key. It opens a `GtkPopover` (2) that holds
a `GtkListBox` and, under a separator, two buttons:

- **A row for each library** (3), the one on this computer first, then the paired
  ones in the order they were paired: the library's name and, under it in the
  `caption` and `dim-label` styles, "On This Computer", or who this computer is
  there, "Robin · Editor" ("Admin", "Editor", "Viewer"; the name alone for a role
  the app does not know). A library that needs pairing again, because its token is
  gone from this computer or because it stopped accepting this computer, has "Needs
  pairing again" there in the `warning` style (4). The library shown has
  `object-select-symbolic` at the end of its row (5). Two libraries of one name are
  told apart by that second line.
- **Choosing a row** closes the popover and [shows that library](#switching).
  Choosing the one shown only closes it.
- **Pair with Another Library…** (6) opens [pairing](#pairing-with-a-library).
- **Manage Libraries** (7) opens [the Libraries dialog](#the-libraries-dialog).
- Focus starts on the row of the library shown. The arrow keys move through the rows
  and the two buttons, Return chooses, Escape closes.

### Switching

- The sidebar, the grid, the counts, the collections and the slideshows become the
  new library's, at the place and scroll position it was left, or at All the first
  time. While it is read the content shows what
  [a paired library's states](#a-paired-librarys-states) say, or for the library on
  this computer its [starting states](#starting).
- The button is in the library page's sidebar, so no viewer and no slideshow is open
  when it is used. A selection and a search being typed are dropped, and Back's
  history starts again in the new library.
- **Files being added go on** (8), and each library's are a batch of their own
  (owner, 2026-12-30): the progress, the time left, the summary, the list and its
  Cancel All of [Progress](#progress) count one library's files. The upload line at
  the sidebar's foot, and the header's button of a narrow window, are of the library
  shown. While the library shown adds nothing and another does, they are that one's
  and say so, "Adding 12 files to Atelier" in the line and in the button's tooltip
  (of two such libraries, the first in the list's order); a click shows that library
  with its list of files open. A batch that ends in a library not shown names it in
  its toast and notification, "12 files added to Atelier", and their Show shows that
  library at its Inbox. What failed there waits in that library's list.
  [Closing while files are being added](#closing-while-files-are-being-added) counts
  the files of every library, and the rule that Hoard quits when the library on this
  computer is stopped ([Background and quitting](#background-and-quitting)) holds only
  while nothing is being added to another.
- **Library Settings**, the sign of problems, Manage Tags and every other item of the
  main menu are of the library shown.
  [Preferences](#preferences) is of this computer: its Library group's Status and
  Location and its Background group are about the library on this computer whichever
  is shown, the Library group's Share row is there only while that library is shown,
  as that section says, and Show Sensitive Items, which a library keeps for this
  device, is the shown library's.
- With the window closed and Run in Background on, Hoard goes on adding to whichever
  library it was adding to.

### Pairing with a library

([libraries-pair](mockups/gnome/libraries-pair.png)) An `AdwDialog`, 440 sp wide,
holding an `AdwNavigationView` of two pages. It is opened from the library button,
from the Libraries dialog, from Pair Again, and by a link opened in another app.

1. **The link** (1), titled "Pair with a Library". An `AdwPreferencesGroup` with the
   description "Paste the pairing link you were sent. To use a library of your own
   from here, make a link on a device that has it: Library Settings, Add a Device,
   Copy Link." and one `AdwEntryRow`, "Pairing Link", with a flat
   `edit-paste-symbolic` button at its end, tooltip "Paste" (2). The header has
   "Cancel" at its start and the suggested "Continue" at its end (3), unavailable
   while the row is empty. A Hoard pairing link that is on the clipboard when the
   dialog opens is filled in already; the clipboard is read then and at Paste, and
   never otherwise. Return in the row is Continue. Continue asks the library what
   the code carries, which uses nothing up, and shows an `AdwSpinner` in the button's
   place meanwhile.
2. **Confirmation** (4), pushed, titled "Pair with Atelier?". A group of three
   `AdwActionRow`s in the `property` style: "Library", "Address" (the one that
   answered) and "You Will Be", which reads "Robin, an editor" ("an admin", "a
   viewer"). Under them, as the group's description: "This computer becomes one of
   Robin's devices in that library." For an invite the third row is "You Will Join
   As" and the line "Atelier gets a new person, and this computer is their first
   device." Then an `AdwEntryRow`, "This Computer's Name" (5), filled in with the
   computer's host name, and under it "How the library lists this computer among its
   devices." The header has the page's back button and the suggested "Pair" (6),
   unavailable while the name is empty; Pair uses the code and shows a spinner in its
   place. When this computer is already paired with that library, a line above the
   name says "This computer is already paired with Atelier. Pairing again replaces
   that." (7).
3. The dialog closes, the window shows the new library at All, and a toast says
   "Paired with Atelier".

- **A link opened in another app** (`hoard://pair`,
  [gnome.md](gnome.md#pairing-links)) brings Hoard's window up, starting Hoard or
  showing its window when it ran without one, and opens the dialog with the link
  filled in and Continue already pressed. While another dialog is open the link
  waits until that one closes, and a second link that arrives meanwhile takes the
  first one's place. With the pairing dialog itself open, the link replaces what the
  row held and the dialog starts again from step 1, once a Pair that is under way
  has ended. A `hoard://pair` address the core does not read as a pairing link opens
  the dialog all the same, with "This isn't a Hoard pairing link" under it. Over the viewer or a slideshow
  the dialog opens as over anything else, and pairing closes them.
- **Cancel, Escape and the back button**: back goes from the confirmation to the
  link; Cancel and Escape close the dialog and leave the library that was shown.
  Nothing was used.

**What can go wrong** (8) is said in the `error` style under the link's row, which
takes the `error` style too, with the dialog back at step 1 and the link kept; a
refusal of the name alone is said under the name, at step 2.

| What happened | Words |
|---|---|
| Text that is no Hoard link, or a code the library does not know | This isn't a Hoard pairing link |
| The code was used | This link was used already. A link works once. |
| The code has expired | This link has expired. A link works for a short time. |
| No answer at any address | The library did not answer at 100.101.12.7 or 192.168.1.20, port 4673. Check that it is running and shared, and that this computer is on its network. Continue reads "Try Again"; the code is not used up |
| The answer to Pair was lost (no answer, and no address named) | The library stopped answering while pairing. Try the link again; if it was used, ask for a new one. |
| A link of the library on this computer | This link is for the library on this computer, which needs no pairing. |
| The library is newer than the app | Update Hoard to pair. Atelier is newer than this app. |
| The library is older than the app | Atelier needs updating. It runs an older version of Hoard than this app works with. |
| An invite whose name was taken since | Robin is already taken in Atelier. Ask whoever invited you for a new invite. |
| The library does not take the device's name | Under the name: "Atelier can't use that name. Try another." The code is not used up |
| This computer could not keep the pairing | Couldn't pair. This computer couldn't save the pairing, and the link is used up: ask for a new one. |
| Anything else | Couldn't pair, with the reason in a sentence |

Where the library's name is not known yet, "The library" stands for it.

### The Libraries dialog

([libraries-manage](mockups/gnome/libraries-manage.png)) An `AdwPreferencesDialog`
without search, of one page titled "Libraries" (1). It is opened by Manage Libraries
in the library button's popover and by Libraries in [the main menu](#the-main-menu),
under Library Settings. It has no key. It belongs to no library, so it stays open
through a switch.

- **One group, with no title**: a row for each library, in the popover's order and
  with its two lines (2). A paired library's row has a chevron and pushes
  [its page](#a-librarys-page). The row of the library on this computer does nothing:
  what there is to manage of it is in Library Settings and Preferences. The library
  shown has `object-select-symbolic` before its chevron.
- **Pair with Another Library…** (3), a flat button in the group's header with
  `list-add-symbolic`, opens [pairing](#pairing-with-a-library) over this dialog; when
  pairing ends well, both close.
- Switching is not done here: it is the library button's.

#### A library's page

Pushed, titled with the library's name (4).

- **"Signed In As"** (5), an `AdwActionRow` in the `property` style: "Robin · Editor".
- **"Address"** (6): the address in use, or the first one kept while none is. With
  more than one kept it is an `AdwExpanderRow` whose rows are every address the
  library gave, the one in use with `object-select-symbolic`; the text of each can be
  selected.
- **"This Computer's Name"** (7), an `AdwEntryRow` with its apply button, holding the
  name the library has for this computer. Applying saves it to that library, shown or
  not, with a spinner in the button's place. A failure leaves what was typed, puts
  the row in the `error` style and says in the dialog's toast "Atelier did not
  answer", "Atelier can't use that name. Try another." or, for anything else,
  "Couldn't rename this computer". A library that has gone from the list meanwhile
  pops its page."
- **A library that needs pairing again** (8) has, in place of the name's row, a row
  "This computer is no longer paired" with the button "Pair Again…", which opens
  pairing at step 1.
- **Forget This Library…** (9), a button row in the `destructive-action` style in a
  group of its own at the foot, asks in an `AdwAlertDialog`: "Forget Atelier?", "This
  computer will no longer be paired with it. Nothing in the library is deleted. To
  come back you need a new link.", "Cancel" and the destructive "Forget" (10). While
  files are being added to that library the body ends "The 12 files still being
  added to it will not be added."
  - Forgetting pops the page and says in a toast "Atelier forgotten". When the
    library could not be told, the toast says instead "Atelier couldn't be told. This
    computer stays in its list of devices until someone removes it."
  - When the library refuses, nothing is forgotten and the toast says "Couldn't
    forget Atelier". The page follows the list: a library that has gone from it pops
    its page, whatever the answer was.
  - Forgetting needs no token, so it works for a library that needs pairing again
    and while the keyring cannot be read; the library is then not told.
  - Forgetting the library being shown shows the library on this computer, at the
    place it was left.

### A paired library's states

([libraries-states](mockups/gnome/libraries-states.png)) A paired library runs on
another computer, so [the starting states](#starting) are not its own. In their
place:

| State | The content shows |
|---|---|
| Connecting | Nothing for the first second. After that an `AdwStatusPage` with an `AdwSpinnerPaintable` and "Connecting to Atelier…" (1) |
| No answer, with nothing on screen | `AdwStatusPage`, `network-offline-symbolic`: "Can't Reach Atelier", "Nothing answered at 100.101.12.7, port 4673", naming every address that was asked as pairing does, a suggested pill "Try Again" (2). The app goes on trying by itself |
| The connection is lost with a grid on screen | The grid stays under an `AdwBanner`, "Atelier cannot be reached. Trying again…", with no button (3). It goes when the library answers |
| The library no longer accepts this computer | `AdwStatusPage`, `computer-symbolic`: "This Computer Is No Longer Paired", "Atelier stopped accepting it. It may have been removed from the library's devices.", a suggested pill "Pair Again…" and the button "Forget This Library…" (4) |
| This computer no longer holds its token for the library | The same page, with "This computer no longer has its key for Atelier." as its body (5) |
| The keyring cannot be read | `AdwStatusPage`, `dialog-password-symbolic`: "Unlock Your Keyring to Open Atelier", "Hoard keeps its key for Atelier in your keyring, which is locked or cannot be read.", a suggested pill "Try Again" and the button "Forget This Library…" (6) |
| The library refuses the connection otherwise | `AdwStatusPage`, `dialog-warning-symbolic`: "Couldn't Open Atelier", "The library answered in a way Hoard didn't understand". The app goes on trying |

- In every one of them the sidebar keeps its header, so the library button and the
  main menu are in reach. In every one but the banner's, the places are listed as
  far as they were read and are unavailable, as are Add, search and View Options, and
  Library Settings is absent from the main menu, as with any library that cannot be
  shown. Under the banner everything stays as it was, and an open Library Settings
  shows [its own banner](#the-dialog).
- The mark "Needs pairing again" stays on a library that stopped accepting this
  computer after another is shown, until it is paired again or forgotten.
- **Pair Again…** opens [pairing](#pairing-with-a-library). A link of that library
  replaces its pairing and the page gives way to the library. A link of another
  library pairs that one and shows it, and this one stays as it was.
- **Forget This Library…** asks as [its page](#a-librarys-page) does.
- Tiles already loaded stay, and the viewer says "Couldn't Load This Item" for what
  it cannot fetch, as for the library on this computer.

### Libraries in a narrow window

([libraries-narrow](mockups/gnome/libraries-narrow.png)) Under 700 sp the sidebar is
behind its button, and the library button is at the head of it as it is in a wide
window (1); the content's header names the place alone. The popover is the same. In
a narrow window the pairing dialog rises from the bottom as a sheet, as every
`AdwDialog` here does, and the Libraries dialog fills the window (2; the mockup draws
pairing at the window's full height). The status pages are as above.

### Starting copy of Libraries

| Where | Copy |
|---|---|
| The library button's tooltip | Libraries |
| The popover and the dialog | On This Computer; Needs pairing again; Pair with Another Library…; Manage Libraries |
| Pairing | Pair with a Library; Pairing Link; Continue; Pair with Atelier?; Library; Address; You Will Be; You Will Join As; This Computer's Name; Pair; Paired with Atelier |
| A library's page | Signed In As; Address; This Computer's Name; Pair Again…; Forget This Library… |
| The upload line of another library | Adding 12 files to Atelier; 12 files added to Atelier |

Icons this section adds to [Icons](#icons): `pan-down`, `network-offline`, `computer`,
`dialog-password` and `edit-paste`, each `-symbolic`; that the runtime's theme holds
them is checked when they are first used.

## The main menu

([menus](mockups/gnome/menus.png) (1 to 3)) A `GtkPopoverMenu` from the button at the
end of the sidebar's header, F10:

| Item | Opens |
|---|---|
| Share With Other Devices | [Its dialog](#share-with-other-devices) |
| Preferences (Ctrl+comma) | [Preferences](#preferences) |
| Keyboard Shortcuts (Ctrl+?) | [Keyboard Shortcuts](#keyboard-shortcuts-and-about) |
| About Hoard | [About](#keyboard-shortcuts-and-about) |

There is no Quit ([Background and quitting](#background-and-quitting)). M3 adds, above
Preferences, Manage Tags, which shows [the tag manager](#the-tag-manager) for someone
who may create or manage tags, then [Library Settings](#library-settings), for
everyone, and Libraries, which opens [the Libraries dialog](#the-libraries-dialog). With Library Settings built, Share With Other Devices is
there for everyone and opens Library Settings at [Add a Device](#add-a-device), and
for an admin the button and the Library Settings item carry
[the sign of problems](#the-sign-outside).

## Preferences

Pictures: [preferences](mockups/gnome/preferences.png). An `AdwPreferencesDialog` of
one page, without search.

**Background**

- **Run in Background**, an `AdwSwitchRow`, "Keep the library reachable and finish
  adding files when the window is closed", on in a new install (1). On, closing the
  window hides Hoard. Off, closing the window quits Hoard and stops the library.
- **Start at Login**, "Start Hoard without a window when you log in", off in a new
  install (2). It needs Run in Background and is unavailable without it.
- **When the system refuses background running** (6), both switches are off and
  unavailable and a note under them says "Background running is turned off for Hoard
  in Settings › Apps. Closing the window quits Hoard, and other devices cannot reach
  the library until it is opened again." Hoard cannot turn the system's switch back on,
  so it says where it is.

**Viewer**

- **Scroll Wheel**, an `AdwComboRow`: "Previous and Next", the default in a new
  install, or "Zoom" ([the viewer's pointer](#pointer-and-keys); owner, 2026-12-15,
  issue #250). "Previous and Next Item" was cut off in the row, so it is the shorter
  "Previous and Next" (owner, 2026-12-15). The mockup predates this group and does not
  show it.

**Library**

- **Status** (3), a row in the `property` style: "Starting", "Running", or "Stopped"
  with a "Start Again" button ([add-more](mockups/gnome/add-more.png) (3)). A library
  that could not start is "Stopped" too, with Start Again doing what Try Again does
  (owner's choice, 2026-12-10, with `gnome-background`).
- **Location** (4): where the library is kept, with a flat `edit-copy-symbolic`
  button, tooltip "Copy", toast "Location copied to clipboard". It cannot be changed
  here.
- **Share With Other Devices** (5): a row that opens that dialog, with "Off" or the
  address as its subtitle. With [Library Settings](#library-settings) built it opens
  that, at [Add a Device](#add-a-device), and is there only while the library on
  this computer is the one shown: this group is that library's.

**Sensitive items** (built, `preferences.rs` and `application.rs`;
[selection-sensitive](mockups/gnome/selection-sensitive.png) (6))

- **Show Sensitive Items**, an `AdwSwitchRow`, "On this computer", off in a new
  install. The group shows only to someone who has been granted sensitive items
  ([auth.md](auth.md#sensitive-items), [decision
  0116](../decisions/0116-the-switch-that-shows-sensitive-items-is-designed-with-marking-them.md)),
  and comes and goes with the grant at once. Turning it on or off asks the library
  (`PATCH /api/me/device`); when it has answered, every grid reloads and the sidebar's
  counts follow, since they now hold other items. The switch shows what the library
  holds: while it waits it is unavailable, and a change that fails puts it back and
  says "Couldn't change whether sensitive items are shown" in a toast. The app keeps
  what is on its way, so a dialog closed and opened again meanwhile shows the switch
  unavailable, at what was asked.
- Granting is an admin's, on [a person's page](#a-persons-page) of Library Settings.
  Until that is built nothing in the app grants. The library's owner is granted from the
  start ([auth.md](auth.md#sensitive-items), [decision
  0118](../decisions/0118-the-librarys-owner-is-granted-sensitive-items-from-the-start.md)),
  so the group shows on the computer that holds the library, and on the owner's other
  devices.

## Keyboard Shortcuts and About

([menus](mockups/gnome/menus.png) (4, 5))

- **Keyboard Shortcuts** is the stock `AdwShortcutsDialog`, with its own search, built
  in code from the strings catalog and opened by the app's `app.shortcuts` action, on
  Ctrl+? and from the menu (owner's choice, 2026-12-10, with `gnome-window`, over the
  `shortcuts-dialog.ui` libadwaita opens by itself, whose titles would be outside the
  catalog). Its sections are Library, Selection, Search, Viewer, Video and Sound, and General,
  and it lists every key in this file and in
  [interaction.md](interaction.md#gnome-the-m2-flows): the Keyboard table's rows
  (focus, Home and End, Open, Details, the tile's menu on Shift+F10 and Menu, Copy, Back,
  Forward, Up, Reload, tile size, Search here with "Or just start typing" under it,
  Search everywhere), the viewer's and the media keys. For someone who may triage the
  Library and Viewer sections each list "Move to Trash" (Delete) and "Mark as Triaged"
  (Ctrl+M); they are not listed for anyone else. For an admin, "Move to Trash" has
  "In the Trash, Delete Permanently" under it. The section Selection is there for
  someone who may act on a selection: "Select" (Space), "Select a Range" (Shift with an
  arrow key), "Select All" (Ctrl+A) and "Stop Selecting" (Escape). M3 adds to it "Undo" (Ctrl+Z) and, for someone who may edit items, "Details of the Selection" (F9) and "Add Tags to the Selection" (Ctrl+T), and for someone who may reshape, "Combine Into One Item" (Ctrl+J). For [pages](#pages), M3 adds to Viewer "Previous Page" (Left, and Ctrl+Left under it), "Next Page" (Right, and Ctrl+Right) and "All Pages" (Ctrl+G), and a section Pages for [the grid of an item's pages](#an-items-pages): "Show the Page" (Enter) and, for someone who may reshape, "Move Earlier" (Ctrl+Shift+Left), "Move Later" (Ctrl+Shift+Right), "Move to Start" (Ctrl+Shift+Home), "Move to End" (Ctrl+Shift+End) and "Move to Trash" (Delete). Versions and attachments add no keys; [the editor](#editing-a-picture) lists its own, and so does [a slideshow](#in-keyboard-shortcuts). `AdwShortcutLabel` would
  draw Page Up and Page Down as `Page_Up` and `Page_Down`, in whatever spelling they are
  given (seen 2026-12-15, libadwaita 1.10), and an item with no accelerator shows "No
  Shortcut". So a row's subtitle says those two keys (owner, 2026-12-29): "Previous item" is
  Left with "Or Page Up" under it, "Next item" is Right with "Or Page Down", and "Move
  focus" has "Page Up and Page Down move by a screen".
- **About Hoard** is the stock `AdwAboutDialog`: the icon, "Hoard", the version, the
  developer name "The Hoard contributors", links to the website and the issue tracker,
  and the licence. It has no Credits page. Its Troubleshooting
  page carries what Copy Details copies.

## Background and quitting

How the server and the permission behave is [gnome.md](gnome.md#the-bundled-servers-lifetime)'s.
What a person sees of it:

- **Closing the window** hides Hoard when Run in Background is on and the system
  allows it, and quits it otherwise
  ([Closing while files are being added](#closing-while-files-are-being-added)). It quits
  too while the library is stopped or could not start (from M3, unless files are being
  added to [another library](#switching)): nothing runs that is worth keeping,
  and opening Hoard again starts the library afresh (owner, 2026-12-22, issue #149).
  Playback stops either way.
- **Without a window**, Hoard is in GNOME's Background Apps list with one line of
  status, set through the Background portal: "Library stopped" when the library stopped or
  could not start, "Starting the library" while it starts, "Adding 5 files" while files
  are added; otherwise "Shared on the network" while sharing is on; otherwise "Library running".
- **Quitting** is Ctrl+Q, or the close button beside Hoard in Background Apps. Both
  stop the library: the window goes at once, and the app stays alive for up to 15
  seconds while the server drains. An edit to an item's details that is on its way,
  or a change of an item's state, is waited for first, two seconds at most
  ([Saving](#saving)). Opening Hoard meanwhile does nothing. The main menu
  has no Quit (owner, 2026-12-08).
- **Opening Hoard** again from the launcher brings the window back where it was.

## Icons

From the system's theme, adwaita-icon-theme 51: `open-menu`, `list-add`,
`system-search`, `view-sort-descending`, `view-more`, `view-grid`, `sidebar-show`,
`sidebar-show-right`, `go-previous`, `go-next`, `window-close`, `edit-clear`,
`object-select`, `folder`, `text-x-generic`, `user-trash`, `image-x-generic`,
`video-x-generic`, `audio-x-generic`, `image-missing`, `media-playback-start`,
`media-playback-pause`, `media-playlist-repeat`, `audio-volume-high`, `-medium`, `-low`
and `-muted`, `media-view-subtitles`, `view-fullscreen`, `view-restore`, `zoom-in`,
`zoom-out`, `edit-copy`, `dialog-warning`, `emblem-system`, `phone`, `starred`,
`non-starred`, `view-conceal`, for M3's selection `selection-mode` and
`edit-select-all`, for M3's pages `list-drag-handle`, for M3's editor
`object-rotate-left`, `object-rotate-right`, `object-flip-horizontal` and
`object-flip-vertical`, for M3's collections `list-remove`, and for M3's slideshow `media-skip-backward` and
`media-skip-forward`; each with `-symbolic`. M3's
collections also use `folder-new-symbolic` and `pan-down-symbolic`, which are
expected of the theme and [not confirmed](#not-confirmed). From libadwaita's own icons:
`adw-external-link-symbolic`.

Bundled with the app, from GNOME's Icon Development Kit (CC0-1.0), because the theme
has none: `tag-symbolic`, `inbox-symbolic`, `upload-symbolic`, `image-symbolic`,
`collection-symbolic` (a regular collection: the kit's `folder`, renamed so that the
theme's does not win), `folder-loupe-symbolic` (a smart one), and `pages-symbolic`, the
glyph on a tile's badge for an item of several pages (the kit's
`view-paged`), `view-dual-symbolic` and a glyph of two rows for the two splits of
[Edit Layout](#edit-layout), `slideshow-symbolic`, a saved slideshow's row (which glyph of the kit
is [not confirmed](#not-confirmed)), and `versions-symbolic`, the glyph of the version control (the kit's
`copy`, two sheets one behind the other; `design-gnome-files`). They are in the app's GResource ([gnome.md](gnome.md#resources)).

The app draws the progress ring of the narrow header's upload button itself.

The app's own icon is not designed here (issue #46).

## Reasons in words

Wherever this file says "the reason", the core gives a typed reason and the app has
one sentence for it in the strings catalog: what is wrong, in plain words, without a
code and without blame. They are written to the pattern of these:

| Where | For instance |
|---|---|
| A query | Invalid value; No field is called “raiting”; A bracket closes that was never opened |
| Loading a place or an item | The library did not answer |
| Adding a file | The file could not be read; The file is too large for this library; The upload was interrupted |
| Starting the library | The folder it is kept in cannot be written to; Another copy of Hoard is using this library; It was last opened by a newer version of Hoard |
| Sharing | Port 4673 is being used by another app |
| Saving an edit | The library did not answer; You can no longer edit items in this library; This is not a number |
| Changing an item's state | You can no longer change the Inbox and the Trash of this library |

## Not confirmed

What is built as this file says and nobody has yet seen with the real widget, on a
desktop.

- Of [Library Settings](#library-settings), designed and not built, nothing has been
  seen: whether a `GtkOverlay`'s dot on the main menu's `GtkMenuButton` keeps its
  place in both header styles; whether a `GtkPopoverMenu` item with a custom child
  (the count's pill) still activates and reads well to a screen reader;
  `AdwPreferencesDialog` with five pushed pages and its toasts over a pushed page; an
  `AdwEntryRow`'s apply button beside the `error` style; an `AdwExpanderRow` with two
  buttons at its end; and an `AdwBanner` inside a preferences dialog's page.
- Of [Export and Import](#export-and-import) and
  [Add From an Address](#add-from-an-address), designed and not built, nothing has
  been seen: whether the bundled server, in the Flatpak's sandbox, can write to and
  read from a folder the app was given by the system's chooser, which reaches the
  app through the document portal; `OpenDirectory` on such a folder; a
  `GtkProgressBar` in an `AdwStatusPage`; and a link dragged from a browser arriving
  as text the drop target can read; that the free space read at such a folder is its
  disk's, that a folder can be renamed inside it, and that the folder's own name can
  be had for the row; and that a second run of the Flatpak reaches the first one's
  socket, for the wtag tool ([server.md](server.md#wtag-import)).
- Of [Libraries](#libraries), designed and not built, nothing has been seen: a
  `GtkMenuButton` as the title of the sidebar's header, with a long name, in both
  header styles; a `GtkListBox` and buttons in its popover with the keyboard; an
  `AdwDialog` presented over an `AdwPreferencesDialog`; reading the clipboard as a
  dialog opens under Wayland; what the desktop does with a `hoard://` link when the
  Flatpak is installed, and when the development copy is too; and libsecret inside
  the Flatpak, and what it answers for a keyring that is locked
  ([gnome.md](gnome.md#tokens)).
- Of [Fields](#fields), designed and not built: a drag to reorder rows inside an
  `AdwPreferencesGroup` in a dialog, and an `AdwEntryRow` that is also a drag source.
- Of [layouts](#layouts), designed and not built, nothing has been seen: whether
  eight `GstPlay` players with `gtk4paintablesink` play at once without stutter on
  the owner's computer, and what to do when they do not; whether a widget's
  `opacity` over a playing video's paintable costs a copy of each frame; whether
  `GtkPicture`'s `content-fit` of cover crops a video's paintable as it does a
  picture; which glyph of the Icon Development Kit is two rows for Split Top and
  Bottom; and whether a popover over an on-screen-display toolbar opens upward
  with room at 600 sp of height.
- Of [saved slideshows](#saved-slideshows), designed and not built: which glyph of
  the Icon Development Kit is `slideshow-symbolic`; whether a section of `AdwSidebar`
  can come and go with its first and last row; whether a double-click on a sidebar
  row can be told from the click that chooses it (`AdwSidebar` reports an activation,
  and the row's own gesture is the app's to add); and an `AdwPreferencesPage` as a
  place's content beside the grids.
- Of [a slideshow](#a-slideshow), designed and not built, nothing has been seen:
  whether an animation's return to its first frame can be told from glycin's frames;
  whether a `GtkStack` crossfades and slides between a picture and a video's
  paintable smoothly at the size of a 3440 px monitor; whether a video can be held
  at its first frame in a child that is not shown, when a player starts only while
  its window is visible; two GstPlay players sounding at once, and a volume that
  moves in steps fine enough to hear as a fade; whether inhibiting idling from a
  Flatpak keeps the screen awake; and whether fullscreen can be entered as a page is
  pushed without a frame of the page in the window. The slice that builds each says
  what it found.

- Folders through the sandbox: whether a folder that was dropped or pasted, or chosen
  in the chooser, can be read through to its files from inside the Flatpak. Files and
  folders that arrive by drop or paste are readable only for the session, which fits
  uploads that are never resumed.
- A notification sent while Hoard has no window.
- What GNOME Shell does when Hoard is asked to quit from Background Apps and asks its
  question instead of exiting; the Shell's side was read only as far as its spinner.
  If the Shell does not wait, quitting from there stops the uploads without asking.
- Add With Options's second page, an `AdwNavigationView` inside an `AdwDialog`
  (`add_dialog.rs`), as a sheet.
- Not confirmed at a source, and written here as what the app does, whoever has to do
  it: arrow keys moving through the sidebar; a sidebar section's heading staying when
  the section is empty; Escape putting the overlaid sidebar away; the focus ring on a
  tile; and pasting files or a picture from inside the sandbox.
- What [Scrolling](#scrolling) lists as not measured.
- For [the details' editing form](#editing-the-details): how a row tells the focus moving to
  another widget from the window losing the keyboard, built as the window's `is-active`
  at the moment the focus leaves; how an `AdwEntryRow`, an
  `AdwComboRow` and `AdwActionRow`s (the stars, a date, Added and Changed) sit together
  in one list, and how the Description row is drawn to match them; an `AdwEntryRow`
  given a value that has a line break; telling a
  Backspace that is held from one that is pressed; a date's popover and a combo's list
  hung from a row inside `AdwBottomSheet`; the pane scrolling a focused row into view
  (built as a `GtkViewport` with `scroll-to-focus`); the on-screen keyboard with the
  sheet open; and the `error` style on the date's entry.

- For [an item's state](#an-items-state) and [the Trash](#the-trash): whether a toast's
  button can be reached from the keyboard while the focus is on the viewer's media;
  that a toast shown while the viewer's header is faded is still seen (it is the
  window's, not the page's); and a button with a label in the viewer's header beside its
  icon buttons, at 360 px.

- For the fields of [the details of a selection](#the-details-of-a-selection), none of
  which is built or seen: a click on a tile taking the focus from a row of the pane, so
  that the row can go back before the tile toggles; the apply button of an `AdwEntryRow` given a tooltip of the app's own, and the row
  going back when the focus leaves it without the button pressed; an `AdwComboRow`
  showing "Mixed" as its value
  without offering it in its list; and a dimmed label at the end of an `AdwEntryRow`.

- For [collections](#collections), none of which is built or seen: a button of the
  app's own in an `AdwSidebarSection`'s `suffix` standing as the section's heading,
  with the section's title empty, and drawn as selected while no row is; `AdwSidebar`
  with no row selected; its `menu-model` on one section and not the other; its
  `drag-motion-activate` and its per-row drop target beside the window's own drop
  target for files, and which of two nested targets decides the action shown while a
  drag hovers; the keys of a focused sidebar row reaching the app (F2, Delete,
  Ctrl+Shift+Up and Down); a `GtkDragSource` on a tile beside the grid view's rubber
  band, which GTK begins on an item too and Files turns off while an item is pressed;
  a tile's click still arriving when a press does not become a drag; a drag from a
  tile selecting it before the drag's picture is made; a drop target on each tile
  that tells the first half of its width from the second, and the bar drawn in the
  gap; the capture-phase handler taking Ctrl+Shift with a movement key before the
  grid view does; the grid scrolling by itself under a drag; a drag that goes on over
  a grid that was replaced when a place opened under it; a `GtkMenuButton` as the
  last part of the path bar and a right-click on its other parts; a `GtkListView`
  over a `GtkTreeListModel` inside an `AdwDialog`, as a sheet too; that
  `folder-new-symbolic` and `pan-down-symbolic` are in adwaita-icon-theme 51; and the
  bar at the content's foot in place of M2's overlay. The slice that builds each
  confirms it first.
- **Search (M3)**: a flat button and a suggested one at the end of the line above
  the results at 360 sp, beside the count; an `AdwDialog` that pushes the chooser's
  list as a page; that `document-save-symbolic` is in the theme and reads as saving a
  search; the suggestions popover reopening by itself after a key is completed; and
  the search entry in the Trash's header, which M2 built without one. The slice that
  builds each confirms it first.
- **Tags (M3)**, read nowhere but in the documentation: a `GtkListView` over a
  `GtkTreeListModel` with a `GtkMultiSelection` whose rows are a drag source and a
  drop target at once; a drag begun on a selected row carrying every selected row; a
  closed row opened by a drag resting on it; the strip above the tree that shows only
  while a tag is dragged; a `GtkMenuButton` inside a list row beside the row's own
  right-click menu; a `GtkSearchBar` that takes typing from a list view; an
  `AdwEntryRow` with an apply button inside a group whose other rows are removed and
  added while the dialog is open; a flat button under an `AdwEntryRow` in the `error`
  style; that `tag-symbolic` is the icon the Tags row already uses; and the keys
  `GtkTreeExpander` binds by itself (remembered, not read: Shift+Left and
  Shift+Right, plus, minus, and Ctrl+Space), beside which plain Left and Right, the
  Ctrl+Space that toggles a row's selection, and typing that opens the search would
  be the app's to make. The slice
  that builds each confirms it first.

- For [selecting](#selecting), what `gnome-selection-mode` did not see: a selection in a
  grid of 100,000 items (it was seen in one of 42, all loaded); a long press opening the
  menu whose Select begins the mode, and a drag that scrolls, on a touch screen; the
  toast of a range the library changed under; and the tiles' descriptions as a screen
  reader says them. Of what is built: whether
  the close button of an `AdwToast` with no timeout can be reached from the keyboard.
  Confirmed on 2026-12-31 ([Findings](#findings-this-rests-on)): a `GtkSelectionModel` of
  the app's own answers `GtkGridView` from the core with no bitset of its own, and the
  view redraws its tiles when told the selection changed; a `GtkGestureDrag` on the tile
  keeps the rubber band to drags that begin off one; the arrows move the focus and select
  nothing, and the page's own key handler selects with Shift; a tile's `GtkGestureClick`
  sees Ctrl and Shift; and `selection-mode-symbolic`, `edit-select-all-symbolic`,
  `list-remove-symbolic`, `sidebar-show-right-symbolic` and `view-conceal-symbolic` are
  in adwaita-icon-theme 51.

- For [marking sensitive](#marking-sensitive) and its switch, not seen: the badge's
  and the header mark's words as a screen reader says them; the badge over a thumbnail
  at every tile size (the scratch library's tiles mostly showed their kind's icon); a
  grant withdrawn from a second paired device (`hoard-dev` withdrew it over the local
  socket).

- For [pages](#pages), [an item's pages](#an-items-pages) and
  [Add as One Item](#add-as-one-item), none of which is built or seen: a third page
  pushed over the viewer in the window's `AdwNavigationView`, dark by the viewer's
  class, and popped by opening a tile; an `osd` box at the bottom start of the media
  beside a control bar clamped to 680 sp, and moved above it when they would meet; a
  `GtkDragSource` on a tile of a `GtkGridView` together with the view's rubber band
  and the tile's click, a drop target on each tile that tells the first half of its
  width from the second, and a line drawn in the gap, as for
  [collections](#reordering) above and for the reasons under
  [Findings this rests on](#findings-this-rests-on); the view scrolling by itself
  while a drag nears its edge, which `GtkListBase` does; a drag of several selected tiles
  with one picture and a count; a long press that opens the menu where a drag would
  begin on a touch screen; that the next page's picture can be fetched ahead without
  the texture cache of [gnome.md](gnome.md#images) dropping the one shown; rows
  dragged by a handle in a list inside an `AdwDialog`'s second page; an
  `AdwSwitchRow` in the `error` style with a note under it; that
  `list-drag-handle-symbolic` is in adwaita-icon-theme 51; and Ctrl+Left, Ctrl+Right
  and Ctrl+G reaching the viewer's page while the focus is on the media; Ctrl+Shift
  with Left, Right, Home and End moving a page in a `GtkGridView`, which may bind
  those chords itself to extend a selection, in which case the building slice comes
  back to the owner with other keys; and Delete and Ctrl+V acting on the pages'
  page and not on the viewer under it. Of [versions](#versions) and
  [attachments](#attachments): two `osd` boxes side by side at the bottom start
  above a control bar; a radio section with a dim second label in a `gio::Menu`,
  which may need the label written into the item's text; a thumbnail as an
  `AdwActionRow`'s prefix; a radio submenu in a row's menu; a drop target over the
  whole details pane that leaves the tag entry's own drops alone; the player taking
  a subtitle track from a second address while it plays, which the building slice
  finds in the player it has ([gnome.md](gnome.md)); and that
  `mail-attachment-symbolic` is in adwaita-icon-theme 51. Of
  [the editor](#editing-a-picture), all of it: a widget of the app's own that draws
  a picture turned by an angle with a frame, handles and a dimmed surround, and
  takes drags and keys; that turning a large picture each frame of a drag is smooth
  with the texture the viewer holds; H and V as keys beside the viewer's own; Ctrl+R
  meaning Rotate Right here and Reload in a grid; and that the four
  `object-rotate-` and `object-flip-` icons are in adwaita-icon-theme 51. The slices
  that build them confirm these first.

## Findings this rests on

Read on 2026-12-08 at the primary sources: the libadwaita source at tag 1.10.0 and its
documentation, the GTK source at tag 4.24.0, adwaita-icon-theme at tag 51.0, the
source of Files, Loupe, Showtime, Decibels, Papers, GNOME Settings and GNOME Shell on
their main branches, the xdg-desktop-portal documentation, and the GNOME Human
Interface Guidelines. Nothing was run; each is what the source or the page says.

**Writing**

- The HIG's writing style: header capitalisation for headings and short control
  labels, sentence capitalisation for text that runs on; text does not end with a full
  stop unless it is more than one sentence; an ellipsis on a label that needs more
  input before it acts, and none on Preferences. Header capitalisation capitalises
  words of four letters or more, which is why "Share With Other Devices" and "Add With
  Options" have a capital "With"; Loupe's "Open With…" is the same.
- The HIG's buttons page: outside a header bar a button has an icon or a label, not
  both. Tooltips are short, in header capitalisation, and do not repeat a label.

**Layout**

- `AdwOverlaySplitView` and `AdwNavigationSplitView`: the sidebar is 25% of the width,
  between 180 and 280 sp, by default. `AdwOverlaySplitView` hides its sidebar when
  collapsed and shows it over the content.
- An `sp` is a pixel scaled by the text size. A breakpoint needs the window to have a
  `width-request` and `height-request`. `AdwApplicationWindow`'s own minimum is
  360 × 200.
- Files collapses its sidebar at 682 sp, opens at 890 × 550 and goes down to
  360 × 294. Loupe moves its properties under the picture at 590 sp. Papers changes at
  720 and 540 sp.
- `AdwMultiLayoutView` with `AdwBottomSheet` is the documented way to turn a pane at
  the end into a sheet. `AdwBottomSheet` does not adapt by itself.
- `AdwDialog` becomes a sheet from the bottom when the window is at most 450 px wide
  or 360 px high. `AdwAlertDialog` does not: its presentation mode is set to floating
  (`src/adw-alert-dialog.ui` of libadwaita's `main`, read 2026-12-23).
- The HIG asks an app to work at 360 px wide. It advises a maximum width for a grid;
  this grid fills the window because the owner asked for that (2026-12-08).

**The sidebar and the header**

- `AdwSidebar` (1.9) is flat: sections and items, no tree, and no count or badge on an
  item, only a suffix widget. `AdwSidebarSection:suffix` (1.10) puts a widget in a
  section's heading. `drag-motion-activate` is on by default and activates the item a
  drag rests on.
- The HIG: every header-bar control without a label has a tooltip; the main menu's is
  "Main Menu"; one suggested or destructive button to a view; no drop-down list of
  fewer than three items; no Quit in the main menu.
- `AdwToggleGroup` and `AdwWrapBox` are in libadwaita since 1.7.

**The grid**

- `GtkGridView:single-click-activate` also selects the item under the pointer as it
  moves. Its keys: arrows, Home, End and Page keys move and select; Ctrl with them
  moves focus only; Return activates. `max-columns` defaults to 7.
- `gtk_grid_view_scroll_to` (4.12) brings a position into view and has no flag for
  where in the view it lands.
- GTK issues 5793 and 6344 (a list or grid view jumping during a kinetic scroll or a
  scrollbar drag) are open.

**Search**

- `GtkSearchEntry` waits 150 ms (`search-delay`) and can take keys from another widget
  (`key-capture-widget`). `GtkEntry` and `GtkText` take Pango attributes; that
  `GtkSearchEntry` passes them on was not confirmed.
- `GtkEntryCompletion` is deprecated since 4.10. A `GtkPopover` with `autohide` off
  does not take focus, which is how an entry keeps the cursor while a list shows under
  it. Moving through such a list with Up and Down is the app's to do.

**The viewer**

- `AdwNavigationView` pops its page on Escape, Alt+Left, the mouse's back button and a
  swipe (`pop-on-escape` on by default).
- `AdwToolbarView` can run its content under its bars (`extend-content-to-top-edge`)
  and hides and shows them with `reveal-top-bars`. Nothing hides them by itself; an
  app sets the property from a timer, as Loupe does.
- `AdwNavigationView`'s back gesture is a one-finger swipe on a touch screen and a
  two-finger sideways scroll on a touchpad.
- `AdwBottomSheet` is modal by default and does not resize what it lies over.
- The HIG's utility pane shares the window's one header bar. The details pane here has
  a header of its own, because the viewer's header hides over the media and the pane's
  must not; that is this design's choice.
- `AdwAlertDialog` closes when any of its responses is chosen.
- Loupe hides its controls after 3,000 ms without input, fades them in over 200 ms and
  out over 1,000 ms, and hides the pointer with them. Showtime hides after 2,000 ms,
  shows its buffering spinner after 1,000 ms, and does not hide while the pointer is
  over a control or a menu is open. In Showtime a single click only shows the
  controls; a double-click is fullscreen in both.
- libadwaita's dark style is for the whole display (`AdwStyleManager`), not a window
  or a page. Loupe and Showtime ask for dark for the whole app. The HIG allows an app
  for pictures or video to be dark.
- Showtime's speeds are 0.5×, 1×, 1.25×, 1.5× and 2×, and Repeat is in its playback
  menu.

**Adding**

- The file chooser portal opens for files or for folders (`directory`), never both.
  What it returns stays readable across sessions through the documents portal. Files
  that arrive through the file-transfer portal, which carries drops and pastes, do not.
- Files shows operations in progress at the foot of its sidebar only while there are
  any, with a popover of rows that each have a progress bar, a line of detail and a
  cancel button. It shows a notification while operations run with that popover's
  window closed, and a toast on finishing only when its window is active.
- `AdwToast` stays five seconds by default, and until it is dismissed with a `timeout`
  of 0. `AdwAlertDialog` treats Escape as its `close-response`.
- A `GNotification`'s default action and buttons are application actions; in a Flatpak
  it goes through the notification portal.

**Sharing, Preferences, the background**

- GNOME Settings shows a Wi-Fi network's QR code 190 px across on a card in a dialog
  350 × 500, and copies with a flat `edit-copy-symbolic` button, tooltip "Copy", and a
  toast that ends "copied to clipboard".
- The Background portal's `SetStatus` takes one line of at most 96 characters, which
  GNOME Shell shows under the app's name in Background Apps. The close button there
  activates the app's `quit` action. GNOME Settings words the permission "Run in
  Background".
- `AdwPreferencesDialog` has search off by default. `AdwShortcutsDialog` (1.8) is
  opened by Ctrl+? when the app ships a `shortcuts-dialog.ui`.

**Drag and drop**, read on 2026-12-28 for `design-gnome-collections`: libadwaita at tag
1.10.0 (`src/adw-sidebar.c`, `adw-sidebar-item.c`, `adw-sidebar-section.c`), and GTK
(`gtk/gtklistbase.c`, `gtkgridview.c`, `gtkdroptarget.c`, `gtkdragsource.c`), Files
(`src/nautilus-list-base.c`, `nautilus-dnd.c`) and Mutter on their main branches, GTK
not at a 4.24 tag. Nothing was run.

- `adw_sidebar_setup_drop_target` (1.9) puts a drop target on every row; the signals
  `drop`, `drop-enter` and `drop-value-loaded` name the row by its index. The action a
  handler answers is reduced to one, a copy before a move. `AdwSidebar` has no drag
  source, no drop between rows and no public way to a row's widget.
- `drag-motion-activate` selects and activates the row a drag has rested on for
  500 ms. `AdwSidebarItem` has one of its own.
- `AdwSidebar:menu-model`, `AdwSidebarSection:menu-model` and the signal `setup-menu`
  give a row a context menu, opened by a right-click, a long press, Shift+F10 and the
  Menu key.
- A section's heading is a `GtkLabel` in a box with the section's `suffix` after it
  (`create_header`). It shows when the section has a title or a suffix. Nothing makes
  it take a click.
- A section is bound to a model or filled item by item, and has no move: a row moves
  by being removed and put back, and removing the selected row leaves none selected.
- `GtkGridView` has no drop position and no insertion mark, and the function that
  turns a point into a position is private: an app puts a target on each tile and
  reads the pointer's place in it. `GtkListBase` scrolls by itself while a drag or a
  rubber band is within 30 px of its edge.
- The grid view's rubber band (`enable-rubberband`) is a drag gesture on the list
  that claims a drag begun anywhere, on an item too. Files puts a `GtkDragSource` on
  each cell in the capture phase and turns the rubber band off while an item is
  pressed, as a workaround for GTK issue 5670.
- Files opens a folder under a drag that rests for 500 ms (`HOVER_TIMEOUT`), and draws
  the drag's picture as up to four stacked icons with a count.
- A `GtkDragSource` offers a copy alone unless it is given more. With a copy and a
  move offered, Shift asks for the move and Ctrl for the copy, on Wayland (Mutter) and
  on X11, and no modifier gives the copy first.
- An inner drop target is given a drop before an outer one, as in Files, whose view
  and cells both have one. Which decides the action shown while hovering was not
  found.
- The HIG's keyboard page asks that everything a pointer does can be done from the
  keyboard, and its pointer page that Escape cancels a drag. It names no key for
  moving something along a list.

**Selecting**, read on 2026-12-31 for `gnome-selection-mode` in GTK 4.24.1
(`gtk/gtklistbase.c`, `gtkgridview.c`, `gtklistfactorywidget.c`, `gtklistitembase.c`,
`gtklistitemmanager.c`), and seen the same day in the app under a nested compositor:

- The view asks a model `is_selected` for each tile widget it has, when it binds one and
  when `selection-changed` covers it. It asks for the whole list only at the end of a
  rubber band.
- A click, Space and the arrows select through actions that do nothing for a
  `GtkListItem` whose `selectable` is false. The focus still moves, and a click still
  focuses the tile it presses, at the press.
- The rubber band does not look at `selectable`, and asks nothing of the model as it
  sweeps: it sets `GTK_STATE_FLAG_ACTIVE` on the tiles it touches, and on release calls
  `set_selection` once. With no modifier what it swept is to replace the selection, with
  Ctrl or Shift to change it. It then focuses the one selected tile if there is just one.
- It is a child of the view, last of its children, whose CSS name is `rubberband`. GTK
  makes it when the band begins and removes it after the `set_selection` of its release.
  It is allocated whole, the part scrolled away included, so that its bounds in the view
  are the band's, as of the last frame (read, and seen on 2027-01-01).
- A child of the view that lies wholly outside it is hidden
  (`gtk_widget_get_child_visible`) and no longer allocated: its bounds are of where it
  was before (found on 2027-01-01). That is so of a tile GTK keeps while it is off the
  screen, as the focused one, and of the band, when the grid scrolls away from under it
  with the pointer beyond the view's edge. The band takes and tints nothing then.
- The columns are of whole pixels, all of one width, and what remains of the view's is
  left after the last (`column_width`).
- At its release the band focuses a tile only if one alone is selected. After one that
  took more the app puts the focus in the grid itself, if it is elsewhere, on a tile the
  band took.
- What it swept goes by the tiles' cells, a margin of the tile's own included, and leaves out the
  view's `border-spacing`. Released in the room after the last tile, it can name
  positions past the end of the list. One that starts on the first row of pixels under a
  row of tiles takes that row in: GTK passes over a row only when it ends before the
  band's top by `<`, not `<=` (`gtk_grid_view_get_items_in_rect`).
- It begins once the pointer has moved more than `gtk-dnd-drag-threshold` (8) on either axis,
  compared as doubles (`gtk_drag_check_threshold_double`, which is not public). The public
  `gtk_drag_check_threshold` takes whole pixels, so the tile compares by itself
  (`tile::is_drag`).
- A double-click of the primary button on a tile emits the view's `activate` at the second
  press, as Enter does; one of another button does not.

**Icons**

- Every icon listed under [Icons](#icons) as the theme's is in adwaita-icon-theme
  51.0. `tag`, `inbox`, `upload` and `image` are not, and are in the Icon Development
  Kit. Loupe and Showtime bundle the icons their themes lack the same way.
