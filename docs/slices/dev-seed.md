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

## Replan, 2026-12-17 (owner's choices after review)

Checked against a bare server in `~/.local/share/hoard-devel` on 2026-12-17: `seed` made
42 items, 10 tags and 5 collections in 16 s (all 42 ready about 100 s later, with the
debug server); a second `seed` refused, exit 1; `--server`, a socket outside
`hoard-devel` and a `..` path into the Flatpak's library were refused; `seed --reset`
after every item was ready ended at 42 items, 10 tags and 5 collections, none doubled.

The review (Opus) found that `--reset` cannot see sensitive items (the local device does
not show them, and the owner is not granted them by default) nor items still processing
(every place filters them out, and no API lists them), and that the guard does not
resolve a link in the socket's own name. The owner chose (question tool, 2026-12-17) to
fix `--reset` through the API, with a server addition, over dropping `--reset` or
resetting only what it can see. The implementer adds:

1. **Server: `GET /api/items/processing`**, capability `empty_trash` (the same as
   emptying the Trash, which it precedes), answering
   `ProcessingItems { count: u64 }` (new in `hoard-api`, documented like its neighbours):
   the number of items with `processing = 1`, trashed or not, sensitive or not. It is a
   count only: no ids, no fields, so no hidden item is shown. Its handler goes in
   `crates/hoard-server/src/api/items.rs` beside the item routes, registered in
   `api/mod.rs` before `/items/{id}` if the router needs it; an integration test in
   `crates/hoard-server/tests/items.rs` following its neighbours: 0 on an empty library,
   1 while an item is processing (make one the way the file's other processing tests
   do), 0 once it is ready, and `forbidden` (or the code those tests use) for a device
   without `empty_trash`. Run `cargo xtask openapi` and commit the document. Document it
   in server.md beside `GET /api/items/{id}`, and in auth.md's capability table if it
   lists endpoints.
2. **Core:** `ApiClient::processing_items(&self) -> Result<ProcessingItems, ClientError>`
   in `crates/hoard-core/src/api/calls.rs`, following `empty_trash`, with a test like
   its neighbours'; core.md's list of calls if it lists them.
3. **Developer client:** `hoard-dev processing`, printing the answer (the run-track rule:
   each endpoint's call and its command in the developer client).
4. **The guard:** canonicalize the **whole** socket path (the socket exists: a server is
   running), then require that a component of its **parent** is exactly `hoard-devel`
   (the file name never counts). New tests: a link in the last position named
   `server.sock` inside a `hoard-devel` folder pointing at a file under `hoard/library`
   fails; a file named `hoard-devel` under `hoard/library` fails; a missing socket fails
   with "no server is running at …". gnome.md says the guard stops mistakes, not a link
   or hard link made to fool it.
5. **`--reset`**, in this order, through `seed.rs`:
   - Subscribe to the event stream first (`ApiClient::events`, as `hoard-dev events`
     does), so no event between a request and the wait is missed.
   - Read `GET /api/me`; keep the owner's `sensitive_granted` and this device's
     `shows_sensitive`; turn both on (`PATCH /api/users/{own id}` with
     `sensitive_granted: true`, `PATCH /api/me/device` with `shows_sensitive: true`).
     Whatever happens after, put both back as they were before returning, errors
     included, and say on stderr if putting them back failed.
   - Wait until `processing_items().count` is 0: read it, and while it is above 0 wait
     for the next `ItemsChanged` event (or a stream reconnect), then read it again;
     give up after 10 minutes with an error saying how many are still processing.
   - Move every item of All to the Trash, taking the first 500 again until All's total
     is 0 (as now).
   - Empty the Trash and wait for that job's `Job { job, happened: Succeeded }` event;
     `Failed` is an error, `Retrying` keeps waiting; a limit of 10 minutes. The Trash
     poll and its `#[allow]` go, and tokio's `time` feature with them if nothing else
     needs it.
   - Delete every collection and tag, as now.
6. **The non-empty check** (without `--reset`) also counts `processing_items()`. A
   library holding only sensitive items still counts as empty; the seed then adds its
   items beside them, and its summary counts only the items the commits answered as
   made or matched visibly, never a hidden match (read `CommitOutcome`), so it never
   claims what it did not make.
7. Tests for the parts that are pure (the guard; the decision of what to put back; how
   a commit outcome is counted), and for the waits with a fake event stream and a
   scripted HTTP client where the crate's tests already have them
   (`hoard_core::http::testing`), waiting for the state they check, never a fixed time.
8. gnome.md's seed paragraph and decision-free docs brought to what is built.

The orchestrator then reruns the fifth acceptance check, adding: mark one seeded item
sensitive, then `seed --reset` straight after a seed (items still processing), and see 42
items, none left over, and the owner's two switches as they were.

## State

Approved by the owner, 2026-12-17. Built once (26760e1); replanned; the replan's steps 1
to 8 built (server endpoint, core call, `hoard-dev processing`, guard, reset, check,
tests, docs). Tests and clippy of the four crates changed pass; not run against a server.

## Next step

Orchestrator's run of the replan (7b83640) against a bare server, 2026-12-17: one item
marked sensitive, `seed --reset` (16 s; summary 42, no hidden match, so the sensitive
item was trashed and purged); then `seed --reset` at once with 38 items processing: it
waited ("waiting for N items to finish processing"), reset, and ended at 42 items, 10
tags, 5 collections, an empty Trash, the owner's grant and the device's opt-in both back
off. Review of the replan (Opus) found five defects; the implementer fixes them:

1. **Ctrl-C leaves both sensitive switches on.** Run `seed --reset` under a
   `tokio::select!` with `tokio::signal::ctrl_c()` (as the `events` command does): on
   Ctrl-C, put the switches back, say so, and exit with an error. A panic is not
   covered; gnome.md says so in one clause.
2. **A failed first restore skips the second.** Putting back sends both PATCHes whatever
   the first answers, and names on stderr each one that failed. Test `reset_library`'s
   restore with the crate's `ScriptedServer` (main.rs): both PATCHes are sent when the
   first fails, and the switches are put back when the wait fails.
3. **The purge's `Succeeded` can come before the stream has connected.** Wait for the
   stream's `Connected` before the first count read (a limit of 60 s, then an error
   saying the event stream could not be opened), so every later event is seen.
4. **A processing item purged silently wakes nothing.** `wait_for_processing` reads the
   count again after every update, whatever its kind, not only `ItemsChanged`.
5. **`CommitOutcome::Unknown` gets the Hidden message.** Give it its own: "the server
   answered an outcome this build does not know".

Then the crate's tests and clippy, fmt, commit, report.
