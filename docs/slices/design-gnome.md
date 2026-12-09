# Slice: design-gnome

- Milestone: M1
- Design areas: [interaction.md](../design/interaction.md),
  [gnome.md](../design/gnome.md), [mockups/](../design/mockups/README.md),
  [auth.md](../design/auth.md), [search-and-viewing.md](../design/search-and-viewing.md);
  a new `docs/design/gnome-screens.md`
- Model: extra large (design sessions are extra large and run on Fable by decision
  0027, which is in an open pull request; this checkout's `CLAUDE.md` and roadmap still
  say large, which is also Fable). The hardest decision is how one window carries the
  sidebar, the grid, search, the viewer and the details pane from 360 px to an
  ultrawide monitor with stock libadwaita widgets. Run on: Fable 5.2

## Goal

Every screen and flow of the basic GNOME app (M2) is written down at the level a slice
builds from (the widget for each part, the layout at narrow, usual and wide widths,
keyboard and pointer, focus, every state, and starting copy) with a rendered mockup of
each, and the owner has approved it.

## Acceptance checks

- [ ] `docs/design/gnome-screens.md` exists and the table in `docs/design/README.md`
  points to it.
- [ ] It covers each part of the M2 app: the window and its sidebar; browsing a grid;
  search; the viewer for images, video and sound; details; adding files (chooser, drop,
  paste, Add with Options, the upload list, the toast); Share with Other Devices and
  Add a Device; the main menu, Preferences, Keyboard Shortcuts and About; and what the
  app shows when it first starts, while the bundled server starts, and when it has
  stopped.
- [ ] For each part it names: the libadwaita or GTK widget of every piece, or says the
  piece is custom and what it is made of; the layout at 360 px, at the default window
  size and on a 3440 px monitor, with the breakpoints between them; pointer and
  keyboard input and where focus goes; every state (loading, empty, error); the icon
  names; and the starting copy.
- [ ] The three points [interaction.md](../design/interaction.md#open) leaves to this
  slice are each answered in the document: narrow windows; closing the window while
  files upload when background running is refused; the sharing dialog's detail.
- [ ] What issue #18 gives the design is in the document: how the grid answers a wheel,
  a touchpad, the keyboard and the scrollbar, and which of that waits for M2's
  measurements.
- [ ] Every GNOME HIG and libadwaita fact the document rests on was read at a primary
  source during this slice and is listed in it with the date.
- [ ] Each screen and state the document describes has a mockup in
  `docs/design/mockups/gnome/`, rendered, with a legend line for every callout; the
  gallery `index.html` is regenerated; `docs/design/mockups/options/` holds nothing.
  The document cites each mockup.
- [ ] `docs/design/interaction.md` says nothing the new document contradicts. A change
  to what it says went through the `pivot` skill and has a decision record; settling
  one of its open points did not need one.
- [ ] `docs/design/README.md`'s open-questions table and `interaction.md`'s Open list
  no longer carry what this slice answered.
- [ ] The owner has said they approve the document; their words and the date are under
  "Decisions made here".
- [ ] `git diff --stat origin/main` lists nothing under `crates/`, `android/`,
  `xtask/` or `strings/`: no app code.
- [ ] `cargo xtask check --for-main` passes.
- [ ] The roadmap's `design-gnome` box is ticked.

## Out of scope

- Any app, view-model or core code, any Blueprint or `.ui` file, and any screen drawn
  by GTK ([decision 0016](../decisions/0016-app-design-before-app-code.md)).
- Strings entering `strings/catalog.toml`. The document gives starting copy; each
  string enters the catalog with the slice that builds its screen
  ([strings.md](../design/strings.md)).
- M3's areas in detail: selection and bulk operations, the tag editor and tag manager,
  the chips builder, collections management, Inbox triage, the Trash, multi-page items,
  slideshows, libraries, library settings. The M2 design leaves room for them as
  [interaction.md](../design/interaction.md#every-area-of-v1) lays them out; their
  detail is M3's design slices'.
- The Android app: `design-android`.
- Cutting M2 into slices. The roadmap does that when M1 finishes; the document is
  ordered by screen so the cut is easy.
- The measurements issue #18 asks for (real input, a touchpad, HiDPI, the long frame
  intervals). They wait for the real grid in M2.
- Packaging, the Background portal's mechanics and the server's supervision, which
  [gnome.md](../design/gnome.md) already fixes. This slice designs only what a person
  sees of them.
- Which interfaces the listener binds and which address a code carries when the
  computer has several: `pairing` (issue #7). The dialog is designed to show whatever
  that slice decides.
- The app icon's artwork. Filed as an issue if the owner wants it tracked.

## Plan

Each round ends in questions to the owner through the question tool, recommended option
first, with mockups of what is being decided (alternatives in
`docs/design/mockups/options/`, deleted once answered). Answers are written into the
document as they come.

1. **Facts.** A research subagent re-reads the GNOME HIG, libadwaita 1.10 and GTK 4.24
   documentation and the source of Files, Loupe and Showtime for what the detail needs
   (breakpoints, `AdwSidebar`, split views, dialogs, the search entry, popovers, grid
   keyboard behaviour, drop targets, toasts, banners, notifications, the Background
   portal's status line, stock icon names). Findings go into the document, dated.
2. **Round 1, the window.** Default, minimum and remembered size; what collapses at
   which width and what a 3440 px window does; the two header bars; back and forward;
   the sidebar's rows; light and dark.
3. **Round 2, the grid and search.** Tile sizes and gaps; focus, hover and tooltips;
   the path bar's row; view options; scrolling by wheel, touchpad, keyboard and
   scrollbar (issue #18); the search entry, suggestions, the mistake line, the scope
   switch and the result line; the states; the New Items pill and the banner.
4. **Round 3, the viewer and details.** Header and controls and how they fade; zoom;
   video and sound controls; fullscreen; the details pane's contents and its narrow
   form; the states.
5. **Round 4, adding.** The add menu, the file chooser, Add with Options, drop and
   paste, the upload list, toasts; closing the window while files upload, in each of
   the background cases; whether a notification says a batch finished. This round asks
   the owner the open point `vm-upload-queue` holds (whether an interrupted upload
   resumes after the app was quit), because what closing says depends on it.
6. **Round 5, everything else.** Share with Other Devices and Add a Device with its
   failures; Preferences (background running, start at login, the server's status);
   the main menu; Keyboard Shortcuts; About; first start, the server starting, the
   server stopped.
7. **The document.** Write `docs/design/gnome-screens.md`; redraw the existing GNOME
   mockups the design changed and draw the new ones; regenerate the gallery and
   publish it to the owner's review page; take their comments.
8. **Independent review** by a subagent on Fable, given the diff and this file; apply
   its findings.
9. **Approval** by the owner, in their words; then the index, the open questions, the
   roadmap and `finish-slice`.

## Decisions made here

All from the owner, through the question tool. Each is written into
`docs/design/gnome-screens.md` as the document is drafted.

- **Plan and model size** (2026-12-08): "Approve (Recommended)". Extra large; this
  session runs on Fable.
- **Where the design lives** (2026-12-08): a new file, `docs/design/gnome-screens.md`;
  `gnome.md` keeps the engineering.
- **Wording and icons** (2026-12-08): the document fixes starting copy and icon names
  and the mockups show them; strings enter the catalog with the slice that builds each
  screen and may be polished there.

- **Round 1, the window** (2026-12-08; pictures `options/r1-*.png`):
  - Narrow, below about 700 px: "A: slides over the grid". The sidebar leaves; a header
    button and F9 bring it over the grid (`AdwOverlaySplitView`), as Files does.
  - Search in a narrow window: "B: a button opens a bar". Below about 500 px the entry
    becomes a search button and the header shows the place's name; searching opens a
    bar under the header with a full-width entry and the scope switch. Between 500 and
    700 px the entry stays and the scope switch sits on the line above the grid.
  - A very wide window: "A, with a fourth, larger tile size". The grid fills the
    window; columns are added.
  - Smallest window: 360 px; everything is designed down to it.
- **Pivot, tile sizes** (2026-12-08): "Confirm; one record for this slice". Tile size
  had three steps in both apps; now the number of steps is each app's own, and GNOME
  has four (small, medium, large, extra large), because a 3440 px monitor wants fewer,
  bigger tiles than three steps give. Android's steps are `design-android`'s. Further
  changes to `interaction.md` in later rounds are confirmed the same way and go into
  the same decision record; the sweep is done once, before approval.

- **Round 2, the grid and search** (2026-12-08; pictures `options/r2-*.png`):
  - Tile sizes: "As drawn, start at medium". Each size is the most a tile may measure:
    128, 192, 256, 384 px; the grid adds a column whenever tiles would exceed it.
  - A mistake in the query: "A: on the line above the grid". The count line gives way
    to the reason while the query is wrong.
  - A label beside the scrollbar while scrolling far: "Not in M2".
  - A menu on a tile (Open, Details, Copy, Open in Another App): "yes please".
  - The owner added: "the error dropdown example and the suggestions box in previous
    mockups aren't quite aligned right. I assumed that it'd be fine because of anchors
    in the framework but I just want to get assurance that will be fixed in the app
    proper". The document states that the suggestions popover is anchored to the entry
    and shares its start edge and width; the mockups are redrawn aligned.

- **Round 3, the viewer** (2026-12-08; pictures `options/r3-*.png`):
  - Colours on a light desktop: "A: all dark, details too". The viewer is always dark;
    the library window follows the desktop. The app carries its own dark colours for
    the details pane.
  - Details in a narrow window: "A: a sheet from the bottom" (`AdwBottomSheet`).
  - End of a video or sound: "Stops; Repeat is a switch" in the playback menu, off at
    first and remembered.
- **Round 4, adding** (2026-12-08; pictures `options/r4-*.png`):
  - The add menu: "A - and don't forget the add collection option too". Add Files, Add
    Folder, Add with Options; the options dialog opens first and gathers files and
    folders itself.
  - Progress in a narrow window: "A: a progress button in the header".
  - Files unfinished when Hoard quits: "Dropped; the app warns first". Nothing is kept
    on disk in M2; closing a window that would quit asks first. This answers the open
    point `vm-upload-queue` held (no resume after a quit, in M2).
  - A notification when a batch finishes: "Yes, when the window is not in front"; a
    failure gets one too.
  - Typing an unknown name in the Tags field of Add with Options: "It makes the tag".
- **Round 5, the rest** (2026-12-08; pictures `options/r5-*.png`):
  - After a device uses the code: "Stays open with a new code"; a toast names the
    device. The rest of the sharing dialog as drawn.
  - Hoard's own Run in Background switch: "Yes, on at first". Off, closing the window
    quits Hoard and stops the library.
  - A sign in the main window that the library is shared: "No; Background Apps says
    it" (the Background portal's status line; Preferences shows the address).
  - Quitting completely: "Ctrl+Q and Background Apps"; no Quit in the main menu.
- **Pivot, Add with Options** (2026-12-08): "Confirm". Add with Options was the file
  chooser and then a dialog; now its dialog opens first and gathers files and folders
  itself (Files…, Folder…, drop, paste), because the system's chooser cannot pick files
  and folders together.
- **Pivot, New Collection** (2026-12-08): "Yes, making one moves to M2". Making a
  collection was M3's; now New Collection (a name dialog, from the add menu and a plus
  on the sidebar's Collections heading) is in GNOME's M2, because otherwise nothing in
  M2 can make one and both M2 apps' collection screens have nothing to show. Renaming,
  moving, deleting, drag and drop and smart collections stay in M3.

### Pivots to carry out (one decision record, written in step 7)

- [ ] Add with Options: `interaction.md` "Adding files" and the upload list's needs
  (files and folders gathered by the dialog); `gnome.md` "Adding media"; the
  `gnome/add-menu` and `gnome/add-dialog` mockups.
- [ ] New Collection in M2: `interaction.md` (the table of areas, "Collections and the
  tag manager", the GNOME window's sidebar and add menu, what the shell needs from the
  core: a command that makes a collection), the roadmap's M2 line and whichever M1
  view-model slice gains the command (`vm-shell`), the `map/gnome` mockup if it marks
  milestones.
- [ ] No resume after a quit: `interaction.md` "The upload list" open point and Open
  list, `docs/design/README.md` open-questions row (settling an open point, not a
  pivot, but the same files).

- [ ] Tile sizes: `interaction.md` "Grids" ("three steps"), `gnome/view-options`
  mockup, and anything a search for "three steps" finds.

## State

2026-12-08: the plan is approved and all five rounds are answered and recorded above
(commit 27128c1). Steps 1 to 6 are done. Step 7 has not produced anything yet: no part
of `docs/design/gnome-screens.md` exists, no pivot edit has been made, no decision
record is written, and `docs/design/mockups/gnome/` still holds the 18 pictures from
the interaction-model slice. `docs/design/mockups/options/` holds the pictures the
owner answered from; `r5-share`, `r5-preferences` and `r5-start` there are close to
final and can be moved into `gnome/` as `share`, `preferences` and `start-states`.

The verified facts (widgets, breakpoints, icon names, portal behaviour, HIG wording
rules) are in two notes in the sessions' shared notes folder,
`design-gnome-research-widgets.md` and `design-gnome-research-conventions.md`; the
hand-over note `design-gnome.md` beside them lists the calls to make without asking
and name at approval.

## Next step

Step 7, in this order:

1. Draw the final GNOME mockups: redraw the 18 to the answers above (no Trash row in
   M2; a plus on the Collections heading; four tile sizes in view options; the
   suggestions popover sharing the entry's start edge and width; the mistake on the
   line above the grid; the add menu with Add Files, Add Folder, Add with Options, New
   Collection; Add with Options gathering files itself) and draw the new ones (narrow
   window with the sidebar over the grid, the narrow search bar, a 3440 px window, the
   tile menu, details as a bottom sheet, the header's progress button, the alert on
   closing while files upload, New Collection, Preferences, the start states, the main
   menu). Add a `copy` icon to `mock.js`. Delete `options/`, regenerate the gallery.
2. Write `docs/design/gnome-screens.md`, citing each mockup.
3. Carry out the pivots listed above with one decision record (next free number; 0027
   is taken), then the pivot skill's sweep, shown to the owner.
4. Publish the gallery to the owner's review page, then steps 8 and 9.
