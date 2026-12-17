# Slice: design-gnome-dev-copy

- Track: gnome-dev-copy, milestone M2
- Design areas: [gnome.md](../design/gnome.md), [tooling.md](../design/tooling.md), the
  roadmap, the decision records
- Issues taken: none
- Model: none. A design slice has no implementer; the orchestrator writes it (Opus), and
  the track's pull request has it reviewed on the extra-large model (Fable)

## Goal

The development copy of the GNOME app, and the rule that CI's Flatpak stays the check,
are written into the roadmap, a decision record and the design files, so the track's
three building slices can each be planned from them.

## Acceptance checks

- [ ] `docs/ROADMAP.md` has the track `gnome-dev-copy` in M2's tracks table (slices
  `design-gnome-dev-copy`, `gnome-dev-profile`, `dev-seed`, `gnome-dev-run`; starts after
  `gnome-adding`) and a line for each slice with its proposed model and its "after",
  under a heading of its own in M2, with a note on where the track meets other GNOME
  tracks.
- [ ] `docs/decisions/0078-a-development-copy-of-the-gnome-app.md` exists, is under a page,
  and states: why a development copy; the owner's rule in their words (CI's Flatpak is the
  check; the development copy is for quick iterations and the owner's feedback, never
  evidence); the three choices below and what was ruled out (hot reload of widgets, the
  GNOME 51 runtime, a run-time profile, background running). It is in the index.
- [ ] `docs/design/gnome.md` has a section "Development copy" that says what the dev
  profile changes (app id, folders, the striped header bar, the resource base path, no
  background running), what the seed command makes, and what the run command does
  (build, restart, reopen where it was, `style.css` reloaded from the source folder),
  each marked with the slice that builds it until it is built.
- [ ] `docs/design/tooling.md` has a subsection under "Development sessions" on running
  the development copy: in the session container, one build at a time, the window on
  the owner's desktop only with their leave in that slice's plan, one development copy
  at a time across all worktrees, and the sentence that it is never evidence: CI's
  Flatpak is the check.
- [ ] No document, skill or slice file names the development copy as evidence that
  something works (`grep -rn -i 'development copy\|dev copy' docs .claude/skills AGENTS.md`
  read through). "Done means evidence" in `AGENTS.md` is unchanged.
- [ ] The owner approves the documents.

## Out of scope

- Any code: the three slices after this one build it.
- Hot reload of widgets: the interface is built in Rust, and moving it into layout files
  is a rewrite nobody asked for (decision 0078 records it as ruled out).
- A file watcher that rebuilds on save: the session triggers each rebuild.
- Changing a skill or `AGENTS.md`: the development copy is an optional tool a slice's
  plan may name, and "Done means evidence" already says what counts. If a later slice
  wants a skill to mention it, that slice's plan says so.
- A development copy of the Android app.

## Plan

1. **Roadmap.** Add the row to M2's tracks table, and a heading `### Development copy`
   after `### GNOME` with the four slices:
   - `design-gnome-dev-copy` (extra large; design slice): this slice.
   - `gnome-dev-profile` (medium; after `design-gnome-dev-copy`): a cargo feature `devel`
     on `hoard-gnome` gives app id `dev.beaw.Hoard.Devel`, the `hoard-devel` folders for
     library, store, settings and originals, the resource base path kept at
     `/dev/beaw/Hoard`, the striped `devel` header bar, and no background running.
   - `dev-seed` (medium; after `gnome-dev-profile`): `hoard-dev seed` fills a fresh
     library through a running server with generated pictures, videos, tags and
     collections; `--reset` empties it first.
   - `gnome-dev-run` (medium; after `dev-seed`): one command builds `hoard-gnome` (with
     `devel`) and `hoard-server`, stops the running development copy cleanly and starts
     the new one detached; it reopens on the library, collection and item it showed, at
     its window size; it reloads `style.css` from the source folder when the file
     changes.
   A note: the track meets `gnome-editing`, `formats-clients` and `backlog-gnome` in
   `hoard-gnome`'s start-up, paths and settings; of each pair, one runs after the other.
2. **Decision record 0078** from the template, and its row in `docs/decisions/README.md`.
3. **gnome.md**: the Development copy section, placed after Resources; one line in the
   opening paragraph that the development copy has its own id.
4. **tooling.md**: the subsection under Development sessions, linking gnome.md's section
   and decision 0078.
5. Read the grep in the acceptance checks; show the owner the documents.

## Decisions made here

Asked with the question tool on 2026-12-17; each goes into decision 0078 and gnome.md.

- **Where it runs: the session container.** cargo builds both binaries there, and the
  window shows on the owner's desktop through the shared Wayland socket. The container
  has GNOME 51's GTK 4.24.1 and libadwaita 1.10.0. Ruled out: the GNOME 51 runtime (a
  second build tree, a toolchain behind the pin, `distrobox-host-exec` at every step).
- **The profile is chosen at build time**, by a cargo feature `devel` on `hoard-gnome`,
  written with `cfg!()` so CI compiles both branches. Ruled out: a run-time variable,
  which a launch could forget.
- **The development copy never runs in the background.** It never calls the Background
  portal; closing its window stops its server and quits. Ruled out: behaving as the
  Flatpak does, which outside Flatpak would let Start at Login write an autostart entry.

Found while planning, from the code at `3d4fd5a`:

- libadwaita loads `style.css` and the icons from the application's resource base path,
  which it derives from the app id. The dev profile sets it to `/dev/beaw/Hoard`, or
  the dev copy would have neither.
- The primary install is the Flatpak, with its data in `~/.var/app/dev.beaw.Hoard`; a
  cargo build outside Flatpak uses `~/.local/share` and its neighbours. The app id is
  what collides (the second process with one id raises the first's window over the
  session bus the container shares); the folders collide only between worktrees.
- One app id means one development copy on the desktop at a time, shared by every
  worktree; the last session to restart it wins.

## State

Approved by the owner, 2026-12-17.

Documents written (commit 595739f). finish-slice: step 1, every check but the owner's
approval shown (the grep finds the development copy only as "never evidence"); step 3,
the diff is the seven files the plan names, plus the gnome.md row of
`docs/design/README.md` and the Resources paragraph of gnome.md, which named only the
icons though `style.css` is a resource too; step 4, the documents are the slice. CI and
the extra-large review are running on 595739f.


Review (Fable, one pass, 2026-12-17), each fixed in the documents and not reviewed
again: the seed could reach a real library through `--server` or a path that only names
`hoard-devel` (now socket only, resolved path); a restart through `quit` could start the
new build before the old one left the bus, or meet "Stop Adding Files?" (now it waits
for the bus name, with a limit, and says why it started nothing); one shared library
breaks across worktrees' migrations (`--fresh`); a rule removed from `style.css` stays
until a rebuild (written as a limit); the plain app already keeps the place and window
size, only the open item is new; the background reason no longer says a portal would
answer outside the Flatpak, which gnome.md's Background permission section says it does
not; the roadmap no longer calls this slice extra large; no icon of its own and no
`--background` option written down. The README row, the Resources paragraph and the
sentence on screenshots in tooling.md are outside the plan's list but true and kept.

## Next step

Read CI on the head commit and put the documents to the owner for approval.
