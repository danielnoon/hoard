# Slice: dev-seed

- Track: gnome-dev-copy, milestone M2
- Design areas: [gnome.md](../design/gnome.md#development-copy) (Development copy, the
  seed), [tooling.md](../design/tooling.md#the-development-copy), the developer client in
  [core.md](../design/core.md)
- Issues taken: none
- Model: medium (Sonnet). It follows `hoard-dev`'s `add` and `fill`; the one subtle part
  is the guard that keeps it off any library outside a `hoard-devel` folder, which the plan
  fixes exactly

## Goal

`hoard-dev seed` fills the library behind a running server's socket inside a
`hoard-devel` folder with generated pictures, videos, tags and collections, and
`--reset` empties that library first.

## Acceptance checks

- [ ] `cargo test -p hoard-dev` and `cargo clippy -p hoard-dev --all-targets -- -D warnings`
  pass. (Aimed at the crate; CI's run on the head commit is the check.)
- [ ] Unit tests of the guard: a socket under `…/hoard-devel/library/` passes; one under
  `…/hoard/library/` fails; a path that names `hoard-devel` only through `..`
  (`…/hoard-devel/../hoard/library/server.sock`) fails; a symbolic link named
  `hoard-devel` pointing at a `hoard` folder fails; `--server` fails with a usage error
  before any request is made.
- [ ] Unit tests of the plan of the seed (a pure function): the same list each call;
  every picture size and shape listed below is in it; every item has at least one tag;
  every collection holds at least one item except the one meant to be empty; every name
  is unique.
- [ ] Unit tests that each generated file's `ffmpeg` arguments name the format the plan
  gives (PNG, JPEG, H.264 in MP4, VP9 in WebM), so the files stay inside the server's set
  ([server.md](../design/server.md#the-set)).
- [ ] Run by the orchestrator, no window: with `hoard-server serve --library
  ~/.local/share/hoard-devel/library --local-only` (no development copy running),
  `hoard-dev --socket ~/.local/share/hoard-devel/library/server.sock seed` prints what it
  made. `hoard-dev items`, `tags` and `collections` then show the planned counts. Running
  `seed` a second time adds nothing and says the library is not empty. `seed --reset`
  ends with the same counts again, none doubled. A socket outside `hoard-devel`, and
  `--server`, are refused with a message.
- [ ] CI on the head commit passes.

## Out of scope

- Custom fields, ratings, descriptions, dates, smart collections, multi-file items and
  audio: none is needed to see the grid, the viewer and the sidebar fill. Each would be a
  plan line of its own if the owner wants it later.
- Choosing the counts on the command line: the seed is always the same.
- Starting or stopping a server: the seed talks to one that runs (`gnome-dev-run` starts
  the development copy; the slice's check starts a bare server).
- Waiting for thumbnails: the seed returns when every item is committed.

## Plan

1. **Command.** In `crates/hoard-dev/src/main.rs`, `Command::Seed { #[arg(long)] reset:
   bool }`, doc comment "Fills a library inside a hoard-devel folder with generated
   pictures, videos, tags and collections; --reset empties it first. Takes --socket only."
   It lives in a new module `crates/hoard-dev/src/seed.rs` (declared in `main.rs`), called
   from `run` like `fill`.
2. **The guard**, `pub fn check_socket(socket: Option<&Path>, server: Option<&str>) ->
   Result<PathBuf, String>`:
   - `server` given → `Err("seed takes --socket, never --server: it empties libraries")`.
   - `socket` missing → `Err` saying it needs `--socket <hoard-devel library>/server.sock`.
   - Canonicalize the socket's **parent directory** with `std::fs::canonicalize` (the
     socket file need not exist yet when the test makes a plain directory tree), join the
     file name back, and require that one of the resolved path's components is exactly
     `hoard-devel`; otherwise `Err` naming the resolved path.
   - `run` calls it before making any client, and builds the client from the returned
     path.
3. **The plan of the seed**, a pure `pub fn plan() -> Seed` with
   `pub struct Seed { pub files: Vec<SeedFile>, pub collections: Vec<SeedCollection> }`,
   `SeedFile { name: String, kind: Kind, width: u32, height: u32, tags: Vec<&'static str>,
   collections: Vec<&'static str> }`, `Kind::{Png, Jpeg, Mp4, Webm}`,
   `SeedCollection { name: &'static str, parent: Option<&'static str> }`. Contents:
   - 36 pictures, PNG and JPEG alternating: sizes cycling through 1920 × 1080, 1080 × 1920,
     1200 × 1200, 3000 × 1000 (a panorama), 640 × 480, 480 × 640, 64 × 64 (a tiny one) and
     4000 × 3000 (a large one); `ffmpeg`'s `testsrc2`, `smptebars`, `mandelbrot` and
     `rgbtestsrc` sources in turn, with the hue shifted by the index (`hue=h=<index*37 %
     360>`) so no two look alike.
   - 6 videos, 3 s each at 640 × 360 and 360 × 640: three H.264 (`libx264 -preset
     ultrafast -pix_fmt yuv420p`) in MP4 and three VP9 (`libvpx-vp9 -deadline realtime
     -pix_fmt yuv420p`) in WebM, from `testsrc2` with a sine tone (`sine`) as AAC in MP4
     and Opus in WebM.
   - Names like `seed-picture-07.png`, `seed-video-2.webm`.
   - Tags by what the file is: `Landscape`, `Portrait`, `Square`, `Panorama`, `Tiny`,
     `Large`, `Video`, plus `Favourite` on every fifth item and `Café au lait` and
     `Night sky` (spaces, a non-ASCII letter) on a few.
   - Collections: `Trips`, with the child `Summer`; `Studies`; `Videos`; `Empty`, which
     holds nothing. Items go in by rules that put each collection but `Empty` to use.
4. **Making the files**: `fn ffmpeg_args(file: &SeedFile, index: usize, out: &Path) ->
   Vec<String>` (pure, unit-tested), and a runner that calls `ffmpeg -hide_banner
   -loglevel error -y …` for each into a fresh temporary directory removed at the end,
   failing with `ffmpeg`'s stderr when it exits non-zero. `ffmpeg` is found on the `PATH`,
   as the server finds it.
5. **Filling**: if the library has any item (one page of the grid of everything, limit 1)
   or any tag or collection and `--reset` was not given, stop with "the library is not
   empty; use --reset". Otherwise make the collections (parents first), then upload and
   commit each file as `fill` does, with its tags by name and its collections by the ids
   just made. Print progress to stderr, and at the end a JSON summary
   `{"items": n, "tags": n, "collections": n}`.
6. **`--reset`**, through the API before filling: page through every item outside the
   Trash and move each to the Trash (`ItemStateChange`), empty the Trash, delete every
   collection (top-level ones; check in the server's API whether deleting a parent
   deletes its children, and delete children first if not), delete every tag. Uploads
   left unfinished are not touched.
7. **Tests** as listed in the acceptance checks; the guard's tests make their trees in a
   temporary directory (follow the crate's existing temp-dir pattern) and need no server.
8. `cargo fmt -p hoard-dev`; the crate's tests and clippy; commit. Bring gnome.md's seed
   paragraph to what was built: the seed is always the same (no seed number); drop the
   "(`dev-seed`)" marker and name `seed.rs`. Add the `seed` command to the developer
   client's list in core.md if it lists commands.

The orchestrator, not the implementer, runs the seed against a bare server in
`~/.local/share/hoard-devel` (fifth check) and stops that server.

## Decisions made here

- The seed is always the same set: no seed number, no counts on the command line.
- Files are PNG, JPEG, H.264 in MP4 and VP9 in WebM, all inside the server's set, so the
  seed keeps working when `formats-server` refuses what is outside it.
- `seed` without `--reset` refuses a library that is not empty.

## State

Built, 2026-12-17: seed.rs, the `seed` command, tests, gnome.md and core.md. `cargo test
-p hoard-dev` and clippy pass. Not run against a server (the orchestrator's check).

## Next step

The orchestrator runs the fifth acceptance check, reviews, and pushes.
