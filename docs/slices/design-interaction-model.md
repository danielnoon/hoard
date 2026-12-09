# Slice: design-interaction-model

- Milestone: M1
- Design areas: [search-and-viewing.md](../design/search-and-viewing.md),
  [gnome.md](../design/gnome.md), [android.md](../design/android.md),
  [core.md](../design/core.md), [overview.md](../design/overview.md),
  [auth.md](../design/auth.md); a new `docs/design/interaction.md`
- Model: large; the hardest decision is the navigation structure both apps share and
  which state each screen takes from the core's view-models. Run on: Fable 5.2

## Goal

The interaction model both apps share is written down with rendered mockups of the key
screens and approved by the owner, and the format and home of mockups are fixed for
every later design slice.

## Acceptance checks

- [x] `docs/design/interaction.md` exists and the table in `docs/design/README.md`
  points to it.
- [x] It lays out every area of v1 ([overview.md](../design/overview.md#in-v1)) for the
  GNOME app and the Android app, and how the user moves between them.
- [x] It details the flows M2 builds: for GNOME, browsing the grid, viewing images,
  video and audio, and adding files; for Android, pairing, browsing, search and
  viewing. Each has: what the screen is for, navigation, gestures and keyboard, and
  its empty, loading and error states.
- [x] It says what state each detailed screen needs from the core, in a form the
  view-model slices (`vm-library`, `vm-item`, `vm-upload-queue`) can be cut from.
- [x] A rendered mockup of each key screen of those flows is in the repository, in the
  format the owner chose, and the document shows or links each one.
- [x] The mockup format, where mockups are kept, how one is rendered and how the owner
  marks one up are written down where `design-gnome` and `design-android` will find
  them, with a decision record.
- [x] The owner has said they approve the document; their words and the date are under
  "Decisions made here".
- [x] `docs/design/README.md`'s open-questions table is updated: the first row is
  narrowed to what the two app design slices still owe, and the Inbox and Trash row is
  resolved into [search-and-viewing.md](../design/search-and-viewing.md#browsing).
- [x] `git diff --stat origin/main` lists nothing under `crates/`, `android/` or
  `xtask/`: no app code.
- [x] `cargo xtask check --for-main` passes.

## Out of scope

- Each app's own visual design and the rest of its screens: `design-gnome`,
  `design-android`.
- The flows of M3 and M4 in detail (tag editor, collections, chips builder, selection
  and bulk operations, slideshows, administration). They appear on the coarse map only;
  their design slices are cut with those milestones.
- Any view-model, app or core code, and any screen drawn by a toolkit
  ([decision 0016](../decisions/0016-app-design-before-app-code.md)).
- Final copy. Text in mockups is illustrative; strings enter the catalog with the slice
  that builds the screen ([strings.md](../design/strings.md)).
- Who owns a selection and how a bulk operation names one: M3
  ([gnome.md](../design/gnome.md#grid)).
- The shape of a grid's response with folder tiles: `items-api`. This slice says only
  what the user sees.

## Plan

1. The owner chooses the mockup format, its fidelity, where mockups are kept and how
   they mark one up.
2. Read the GNOME HIG and libadwaita, and Material 3 and Compose guidance, as they
   stand today; note with dates what bears on the model.
3. The coarse map: every area of v1 and the moves between them, for both apps, with
   mockups of each app's shell. Questions to the owner in rounds.
4. GNOME's M2 flows in detail, with mockups and states: the grid, the viewers, adding
   files.
5. Android's M2 flows in detail, with mockups and states: pairing, browsing, search,
   viewing.
6. The state each screen needs from the core; propose to the owner how the view-model
   slices are cut again ([roadmap](../ROADMAP.md#core)).
7. An independent review of the document by a subagent on the large model; then the
   owner's approval.
8. The index, the open-questions table, the decision record, the roadmap; then
   `finish-slice`.

## Decisions made here

All from the owner on 2026-12-08, through the question tool. Each is written into
`docs/design/interaction.md` or `docs/design/mockups/README.md` as the document is
drafted.

- **Mockup format:** HTML and CSS sources, rendered to PNG committed beside them;
  toolkit-faithful with placeholder media; kept in `docs/design/mockups/`, the document
  at `docs/design/interaction.md`.
- **Renderer:** Playwright's Chromium in the home directory (over the host's Chromium
  Flatpak, and over committing no PNGs). Playwright 1.65.3, in a venv at
  `~/.local/share/hoard-mockups/venv`.
- **Marking up:** the owner comments on a private Claude page that shows the gallery
  (https://claude.ai/artifact/JwHTPLnui6f4n26XiqtYqo); callout numbers are drawn on
  every mockup either way.
- **Plan and model size** approved as written (large; this session runs on Fable).
- **GNOME sidebar:** flat places (All, Inbox, Tags, Trash, top-level collections);
  deeper levels are reached in the content, as folder tiles under a path bar. Not a
  tree in the sidebar.
- **Android top level:** a navigation bar: All, Inbox, Collections, Tags.
- **GNOME grid click:** a click opens the item; selection is a mode. The owner added:
  space the tiles enough that a rubber band can start between them.
- **GNOME viewer:** in the same window, replacing the grid and the sidebar.
- **GNOME search entry:** always visible in the header bar.
- **Search scope:** a switch beside the entry ("in this place" or "everywhere"), not
  text written into the query.
- **Details:** one details pane for the life of both apps; read-only in M2, the tag
  and field editor from M3.
- **Playback** lives in the viewer: no mini-player, no queue.
- **Tile shape** (owner's words: "let's attempt to show the full image as much as
  possible. maybe to a max aspect ratio, before it gets cropped in. maybe if the
  thumbnail has an aspect ratio greater than 2 to one, we crop in the larger dimension
  to fit"): tiles are equal squares; a picture is shown whole inside its square as far
  as 2:1 either way, and a longer one is cut to 2:1 from its middle.
- **Adding in GNOME:** straight in, the dialog on request. Drop, paste and the file
  chooser start uploading at once; "Add with Options" in the add button's menu opens
  the dialog.
- **A grid whose library changes:** quiet at the top, a "New Items" pill otherwise;
  the user's own actions show at once.
- **Default order:** newest added first in All, Inbox, tags and searches; a regular
  collection in its own order, a smart one in its saved sort; the Trash most recently
  trashed first.
- **Inbox and Trash** are flat grids. All holds everything not in the Trash, Inbox
  items included. The Inbox is a place from M2; the Trash place arrives in M3.
- **GNOME's M2 has text search** (query text, scope switch, suggestions). A change to
  the roadmap's M2 line.
- **M2's pairing code** comes from a small GNOME dialog, pulled forward from M3: a
  "Share on the Network" switch and "Add a Device" with the QR and link. A change to
  the roadmap; M2 grows by one GNOME slice, and `design-gnome` settles the detail.
- **Android pairing keeps its confirmation step.** The server's `pairing` slice must
  let a code be read without consuming it.
- **Notes on the draft** (owner, 2026-12-08): the view-options icon must read as
  sorting, not filtering (`view-sort-descending-symbolic`, or two opposed vertical
  arrows); plan for adding items to a collection by drag and drop, and say where New
  Collection lives and what that flow is; add a dedicated tag manager screen from the
  main menu "where admins can add, delete, and arrange tags with no content". All
  three are in `interaction.md` (the last two coarsely, as M3) with two sketches.
- **Approval** (owner, 2026-12-08, through the question tool): to "Do you approve
  docs/design/interaction.md as the model both apps are designed from?" the owner
  answered "Approve (Recommended)", which named the calls made without asking: the
  six view-model slices; "Add as One Item" in M3; both apps reopening where they were
  left; the phone asking the library about a code before the confirmation; the
  library's name from the host's name until M3; Left and Right seeking in a video;
  New Collection in the sidebar heading and the add menu; editors adding tags in the
  tag manager.
- **Sweep of what is in flight** (pivot, step 5; owner, 2026-12-08: "Agree; tell
  sessions and issues (Recommended)"): `core-http-trait`, `query-parser` and
  `server-skeleton` keep; every open issue keeps; the two sessions get a note and
  issues #7 and #14 a comment.

## State

2026-12-08: everything is written and waits for the owner's approval, whose words and
date go under "Decisions made here". `docs/design/interaction.md` is the document;
`docs/design/mockups/` holds 28 mockups, two of them the maps of areas, with a README;
decisions 0021 (mockup format) and 0022 (GNOME's M2 gains search and sharing, a pivot)
are written; the design index, the open-questions table, `search-and-viewing.md`,
`auth.md`, `core.md`, `gnome.md`, `server.md`, the glossary and the roadmap (with the
view-model slices cut again) are brought to the model. An independent review on Fable
was run and its findings applied. `cargo xtask check` passed on the branch.

The design index and the roadmap already say "approved on 2026-12-08". If the owner
does not approve on that day, correct the date in `docs/design/README.md` and
`docs/ROADMAP.md`.

## Next step

Ask the owner to approve the document, the cut of the view-model slices and the sweep
of what is in flight (the `pivot` skill, step 5). Record their words here. Then the
`finish-slice` skill from step 5: tick the roadmap box, delete this file, run
`cargo xtask check --for-main`, open the pull request.
