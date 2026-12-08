# Slice: spike-grid-100k

- Milestone: M0
- Design areas: [gnome.md](../design/gnome.md#grid),
  [search-and-viewing.md](../design/search-and-viewing.md#browsing),
  [dependencies.md](../design/dependencies.md#gnome)
- Model: medium. The work is a bounded experiment following an agreed plan; the
  judgement is in reading the measurements against the design. Run on: Opus 5.5

## Goal

`gnome.md` says, from measurements on the owner's desktop, whether a `GtkGridView` over
a sparse list model is a sound basis for the library grid at 100k items (and at 1M), and
describes the model and widget approach the real app follows.

## Acceptance checks

Each answered in `gnome.md` with numbers and the date, at 100k items and, if 100k holds,
at 1M.

- [ ] Scrolling by mouse wheel, by touchpad with kinetic scrolling, by dragging the
  scrollbar, and by jumping to a typed position: frame-interval percentiles (p50, p95,
  p99, worst, frames over two refresh intervals) recorded by the app itself, and the
  owner's observation of whether placeholders fill in with textures without stalls.
- [ ] Memory: resident memory, live tile widgets (peak and steady), item objects alive
  and textures held, recorded by the app at rest and after each scroll test.
- [ ] Multi-selection across a large range (select all; shift-click across tens of
  thousands of items): time to apply, memory change, and whether scrolling through the
  selected range stays smooth.
- [ ] Tooltips on tiles: frame statistics with and without tooltips at the same item
  count, and whether they degrade scrolling.
- [ ] Kinetic scrolling with large tiles: whether the view jumps during a kinetic
  scroll at 256 px and at larger tile sizes, and what avoids it if it does.
- [ ] `gnome.md` describes the list model, selection model, tile widget and thumbnail
  loading path that worked, for the real app to follow. If `GtkGridView` does not hold
  up, the slice stops and the `pivot` skill takes over.
- [ ] The spike's code is not in the pull request's final tree; anything left on the
  owner's host is removed or listed.
- [ ] `cargo xtask check --for-main` passes.

## Out of scope

- Decoding real AVIF thumbnails: the textures are generated 256 px images of real size,
  one per item, so upload and memory costs are real but decode cost is not measured
  here. The decode path is chosen by the slice that builds the grid for real.
- Talking to a server or the core: page fetches are simulated with a delay.
- Folder tiles, sorting, search, the tile's final design.
- Packaging the real app or adding the Flatpak CI job (M2).

## Plan

1. Settle with the owner how the spike is built and run on the host, and each crate it
   uses.
2. Write the spike as a standalone Cargo project under `spike/grid-100k/` with its own
   `[workspace]`, so the repository's workspace and its checks do not see it. Pieces:
   - A sparse `gio::ListModel` of N positions (N chosen at start: 100k or 1M) that
     creates a small item object only when GTK asks for a position and keeps a bounded
     cache of them. Items start as placeholders; a simulated page fetch (pages of a few
     hundred, with a delay) fills in their metadata and emits `items-changed`.
   - `gtk::MultiSelection` over it; a `GtkGridView` with a `SignalListItemFactory`.
   - A tile widget showing a placeholder until its texture arrives. Binding a tile
     requests its 256 px texture from worker threads on a tokio runtime (generated
     pixels, a `gdk::MemoryTexture`, with a delay standing in for the network); results
     cross to the GLib main loop over a channel. Unbinding drops interest. Textures sit
     in a bounded cache.
   - Controls: jump to position, item count, tile size (256 and larger), tooltips on
     or off, select all, record start and stop.
   - Measurements: frame intervals from the frame clock while recording, summarised as
     percentiles; live tile widgets (counted in the tile's construct and dispose), item
     objects alive, textures held, resident memory from `/proc/self/status`. Shown in an
     overlay and appended to a log file with a timestamp.
3. Build it, check it runs, and launch it on the owner's desktop.
4. Give the owner the commands and a checklist; the owner runs the tests and reports
   what they see; the app's log supplies the numbers.
5. Write the findings into `gnome.md` (Grid), with the date. If page fetching by
   position turns out to conflict with the cursor pagination in
   `search-and-viewing.md`, put that to the owner.
6. Delete the spike from the branch tip, remove or list what is left on the host, close
   out with `finish-slice`.

## Decisions made here

All 2026-12-08, by the owner:

- Build inside `org.gnome.Sdk//51` with its Rust extension and run inside
  `org.gnome.Platform//51` (both already on the host), not as a Flatpak and not in the
  dev container. Goes into `gnome.md` with the findings.
- The spike may use gtk4 0.11.5, libadwaita 0.9.2 and tokio 1.54.1. Spike-only; the
  dependency record already names all three for the real app.
- Plan and model size (medium) approved; this session continues.
- The desktop has no touchpad. Real touchpad kinetic scrolling is recorded as not
  observed; the spike adds a programmatic fling (decelerating scroll driven by the frame
  clock) as the nearest stand-in, and the finding says which was used.

## State

2026-12-08: the spike is written and built (`spike/grid-100k/`, committed on this
branch; `build.sh` builds it in `org.gnome.Sdk//51`, `run.sh` runs it in the system
`org.gnome.Platform//51`). The app logs every measurement to
`spike/grid-100k/grid-spike.log` (git-ignored).

Seen so far (first run, 100k items, window 1616×1000, GskVulkanRenderer, monitor
3440×1440 reported at 59.97 Hz, GTK 4.24.1, libadwaita 1.10.0):

- With `max-columns` set to 64, GTK made and bound 2,049 tile widgets at rest (6
  columns visible). That is GTK's rule of keeping `max-columns × 32` widgets around the
  anchor (plus one). The spike now keeps `max-columns` at what fits the width by
  default; a dropdown switches to 7 (GTK's default) or 64 for comparison.
- RSS was 786 MB in that state with 1,445 cached 256 px RGBA textures (about 375 MB of
  pixels); the texture cache default is now 600.
- The scripted fling stalled: the screensaver was active, so the compositor sent no
  frames. Frame-driven tests need the window on screen; the spike now logs `STALLED`
  after 30 s instead of hanging.
- The owner's first benchmark run hung at "select all" (100k). Cause: GtkMultiSelection
  fetches every item whose selection changes and keeps it in a hash table so it can
  follow items across `items-changed` (`gtk_multi_selection_toggle_selection` in
  `gtkmultiselection.c`, GTK 4.24.1, read 2026-12-08). That made the sparse model create
  100k objects, and the spike's prune of dead weak references, run on every new object
  past 8,192, made it quadratic. The prune is now amortised, and the spike has its own
  selection model (`selection.rs`): a `gtk::Bitset` behind `GtkSelectionModel` that
  never fetches items. Dropdown or `--selection gtk` to compare.
- Selection measured 2026-12-08 (`--select-bench`, window 1951×1000), select all /
  select half / clear:
  - own bitset: 0.6 / 0.5 / 0.0 ms at 100k and 0.6 / 0.6 / 0.1 ms at 1M, no item
    objects created, no memory change;
  - GtkMultiSelection: 41 / 20 / 18 ms at 100k (100k objects, +12 MB); 636 / 242 /
    229 ms at 1M (1M objects, +246 MB, and resident memory stayed 257 MB higher after
    clearing). The spike's item objects are minimal; real ones would cost more.
- Also fixed after that run: frame cost was only recorded on frames with input
  (flush-events runs only when events are pending), so most tests showed 0 frames; it
  now starts at before-paint too. 1–2 px corrections during scripted scrolls are no
  longer counted as jumps (threshold 2 px). Jumps now also report when the visible
  tiles filled, not only all bound ones.
- From that run, still valid: at 3440×1408 with 256 px tiles, fit gives 13 columns and
  418 live tile widgets; with 6 columns, 193. Refresh is 60 Hz. After a jump all 418
  bound tiles took about 1.9 s to fill, which is the simulated loader (6 connections,
  25 ms each), not GTK.

- Owner's run 2026-12-08 01:17–01:22 (100k, maximised 3440×1408, 13 columns, 418
  tile widgets): benchmarks with tooltips off and on, then the manual tests at 100k.
  The owner saw smooth scrolling throughout; placeholders were visible for a while
  after scrolling or jumping but tiles loaded in a reasonable time; tooltips appeared;
  the mouse has a free-spinning, high-resolution wheel. 512 px, 1M and columns 64 were
  not run then.
- In that run's manual tests the worst frame cost was about 500 ms in almost every
  test: a measuring artefact. Flush-events also runs in frames that never paint
  (pointer motion), so the frame start was kept until the next paint, at worst the
  HUD's 500 ms refresh. The start is now tied to the frame counter. The "visible
  tiles" count was also wrong (about 400): GTK hides off-screen tiles with
  child-visible false and leaves their old allocation, so position cannot tell; the
  spike now counts mapped tiles. Manual-test numbers from that run are not used.
- The scripted benchmarks were rerun by the session on the owner's screen with the
  fixed measurements (`bench2.log`).

## Next step

The owner runs the checklist below on the desktop and reports; then read
`grid-spike.log` and write the findings into `gnome.md`.

Commands, in a host terminal:

    cd /home/daitarou/Projects/MediaServer/.claude/worktrees/spike-grid-100k/spike/grid-100k
    ./run.sh

Checklist (window maximised and uncovered; during an automatic run, do not touch the
mouse until the HUD stops changing, about a minute):

1. Run benchmark at 100k, 256 px, columns fit, tooltips off.
2. Same with tooltips on.
3. Tooltips off, 512 px tiles.
4. 256 px, 1M items.
5. 100k, columns 64.
6. Manual, each with its name chosen next to Record, then Record, about 10 s, Stop:
   `wheel` (fast and slow), `scrollbar-drag` (slow, then fast, top to bottom and back),
   `keyboard` (hold Page Down; End; Home), `shift-click-select` (click a tile, jump to
   60000, shift-click), `rubberband-select` (drag across rows and past the bottom edge),
   `tooltips-wheel` (tooltips on, hover a tile, scroll).
7. Repeat `wheel`, `scrollbar-drag` and `shift-click-select` at 1M.
8. Report: stutter, sudden jumps of the view, blank tiles that stay blank, whether
   tooltips appeared, and whether the mouse wheel is a free-spinning or high-resolution
   one.
