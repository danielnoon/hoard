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

None yet.

## State

2026-12-08: the slice file is written and waits for the owner's approval of the plan.
Nothing else exists yet. Read so far: `interaction.md`, `gnome.md`, the mockups README
and sources, decisions 0010, 0016, 0023 and 0024, issues #7, #8 and #18, and the
research notes the interaction-model session left
(`design-interaction-model-research-gnome-hig.md` in the sessions' shared notes folder).

## Next step

Put the plan to the owner (goal, acceptance checks, out-of-scope list, steps, model
size, and where the document lives). On approval, start step 1's research subagent and
draw round 1's options.
