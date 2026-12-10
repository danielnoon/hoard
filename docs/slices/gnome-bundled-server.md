# Slice: gnome-bundled-server

- Track: gnome-app, milestone M2
- Design areas: [gnome.md](../design/gnome.md#the-bundled-servers-lifetime) (the
  bundled server's lifetime, Async, Packaging),
  [gnome-screens.md](../design/gnome-screens.md#starting) (Starting, Background and
  quitting, Reasons in words), [server.md](../design/server.md) (the `serve` row:
  its exit statuses), [core.md](../design/core.md) (the entry point, made over the local
  socket), [strings.md](../design/strings.md),
  [decision 0002](../decisions/0002-app-supervises-bundled-server.md)
- Model: large (Opus). The hardest decisions left to the implementer are the
  supervisor's sequencing (a child that exits while the core is being made, a quit
  during a restart, a Try Again while the last child is still stopping) and the handoff
  between the GLib main loop and the threads that make the core; the plan fixes the
  states and the rules, not every interleaving.

## Goal

Opening the app starts `hoard-server` on the library's directory as its child, shows
the starting, could-not-start and stopped pages as the design draws them, makes the core
over the local socket once the server answers, starts a server that exits again up to
three times in a row, and stops it cleanly on Ctrl+Q or closing the window.

## Acceptance checks

- [ ] `hoard-server serve` exits with status 3 when another server holds the library,
      4 when the library's directory cannot be created or written, 5 when its database
      was written by a newer Hoard, and 1 for any other failure to start
      (`crates/hoard-server/tests/binary.rs`, the existing tests for a second server and
      a newer library extended; a unit test for the mapping). Written into server.md.
- [ ] The supervisor's rules, as unit tests over its state machine (no GTK, no
      process): a first start that exits before the core is made is "could not start"
      with the reason its status names; an exit after the core was made starts the
      server again, and the fourth exit in a row is "stopped"; a run that stays up 60 s
      resets the count; Try Again and Start Again start afresh with the count at zero;
      a quit sends SIGTERM to a running child and ends once it has exited, and kills it
      after 15 s; an exit while quitting is not a failure.
- [ ] The process layer, tested with a stand-in program (`sh -c …`), no display: the
      exit status reaches the supervisor, the last 50 lines of standard error are kept
      for Copy Details, and SIGTERM is delivered.
- [ ] Running the app (`cargo run -p hoard-gnome`, or the Flatpak): the server starts on
      `<user data dir>/hoard/library` with `--local-only`; the app's standard error
      carries the server's lines; the core is made over `server.sock` (the app logs
      the library's name once it is). Shown by the orchestrator under GTK's Broadway
      backend, and on the owner's desktop.
- [ ] Killing the server (`kill <pid>`) brings it back, three times; the fourth time
      the window shows "The Library Stopped" with Start Again and Copy Details, and
      Start Again brings it back (Broadway, the orchestrator).
- [ ] With the library held by a `hoard-server serve` started by hand, the app shows
      "The Library Could Not Start" with "Another copy of Hoard is using this library",
      Try Again and Copy Details; Try Again after that server is stopped starts the
      library (Broadway, the orchestrator).
- [ ] Copy Details puts the app's version, the server's version and the server's last
      lines on the clipboard, and a toast says "Details copied to clipboard".
- [ ] Ctrl+Q, `gapplication action dev.beaw.Hoard quit`, and closing the window each
      stop the server (its log says "stopped", it exits 0) and then the app; no
      `hoard-server` process remains. Killing the app with SIGKILL takes the server
      down too.
- [ ] The starting page appears only when starting takes longer than a second (a
      unit test of the delay in the state the page is drawn from).
- [ ] In the Flatpak (owner): the app opens to an empty window with the server running
      (`flatpak ps`, `ls ~/.var/app/dev.beaw.Hoard/data/hoard/library`); Ctrl+Q leaves
      nothing running. And the runtime's `ffmpeg`: `flatpak run --command=sh
      dev.beaw.Hoard -c 'command -v ffmpeg ffprobe; ffmpeg -hide_banner -decoders |
      grep -E " h264 | hevc "'`, the answer written into gnome.md.
- [ ] `cargo xtask check` passes.

## Out of scope

- Closing the window hiding the app, the Background portal, Background Apps' status
  line, Run in Background, Start at Login: `gnome-background`. Here, closing the window
  quits, which is what the design does when background running is off.
- The banner over a grid while the server is started again: there is no grid until
  `gnome-grid`; that slice adds the banner (gnome-screens.md, Starting, row 4). Here the
  starting page stands in while nothing is on screen.
- "A new, empty library" (Add Your First Files): `gnome-grid`, which knows the count.
- The sidebar and header controls being unavailable until the library answers: the
  sidebar comes with `gnome-window`, which takes the "library answered" state from here.
- Sharing on the network, and remembering its switch across starts: `gnome-share-dialog`.
  The server always starts with `--local-only` here.
- Moving the library elsewhere, and Preferences showing its location: not planned;
  `gnome-background` shows the location.
- A secret store: the bundled library needs none; the app gives the core
  `MemorySecretStore` until pairing with another library (issue #72).
- What the core's models do while the server restarts: they reconnect by themselves
  (core.md); the app makes the core once and keeps it across restarts.

## Plan

1. **The server's exit statuses.** In `hoard-api`, a `pub enum ServeFailure { InUse,
   NotWritable, NewerLibrary }` (a new module `serve`, not part of the HTTP API, no
   serde or schema) with `pub fn code(self) -> u8` (3, 4, 5) and
   `pub fn from_code(code: i32) -> Option<ServeFailure>`, unit-tested both ways. In
   `hoard_server`, `StartError::failure(&self) -> Option<ServeFailure>`:
   `Library(InUse)` is `InUse`; an `io::ErrorKind::PermissionDenied` or
   `ReadOnlyFilesystem` from opening the library, its database, blob store,
   derivatives or uploads is `NotWritable`; the migration error for a database newer
   than the code is `NewerLibrary`. `main.rs`'s `serve` exits with that code, else 1.
   server.md's `serve` row lists the statuses.

2. **Crates.** `hoard-gnome` gains `hoard-core` (path, `features = ["reqwest"]`),
   `hoard-api` (workspace) and `rustix = { version = "1.1.6", features = ["process"] }`
   (owner's choice, 2026-12-09). Record rustix in dependencies.md's GNOME table.

3. **Where things are.** A module `paths`: the library is
   `glib::user_data_dir()/hoard/library` (owner's choice, 2026-12-09; inside the
   Flatpak `~/.var/app/dev.beaw.Hoard/data/hoard/library`, needing no filesystem
   permission), the core's store directory `glib::user_state_dir()/hoard`, the server
   program `hoard-server` beside the app's own executable (`std::env::current_exe()`),
   which is `/app/bin` in the Flatpak and `target/<profile>` under cargo. The socket is
   the server's default, `server.sock` in the library.

4. **The supervisor** (`supervisor.rs`): a state machine with no GTK and no processes,
   driven by events and answering with what to do, so every rule is a unit test.
   - `pub enum LibraryState { Starting { shown: bool }, Ready, CouldNotStart(Failure),
     Stopped, Quitting }`, where `Failure` is a `ServeFailure` or `Other` and `shown`
     turns true one second after a start that has not finished (the page's delay).
   - Events: `Spawned`, `SpawnFailed(error)`, `CoreMade`, `Exited { code: Option<i32>,
     ran_for: Duration }`, `OneSecondPassed`, `TryAgain`, `Quit`, `QuitDeadline`.
   - Actions: `Spawn`, `MakeCore`, `Terminate`, `Kill`, `Exit` (quit the app), and a
     new state to draw.
   - Rules: the first start, and Try Again or Start Again, start with the count at zero.
     An exit before `CoreMade` on a start that was not a restart is `CouldNotStart`
     (the reason from the status; a spawn failure is `Other`). An exit after the core
     was made, or during a restart, is a failure in a row: the count goes up and the
     server is spawned again while the count is at most 3; the fourth is `Stopped`. A
     run that lasted 60 s before it exited resets the count first. `Quit` with a child
     running answers `Terminate` and a 15 s deadline (the server drains for up to 10);
     the child's exit, or the deadline after `Kill`, answers `Exit`. `Quit` with no
     child answers `Exit` at once. `TryAgain` while a child still runs is ignored.

5. **The process** (`server_process.rs`): `gio::Subprocess` from a
   `gio::SubprocessLauncher` with `STDERR_PIPE`, argv `[server, "serve", "--library",
   <dir>, "--local-only"]`, and a child setup that calls
   `rustix::process::set_parent_process_death_signal(Some(Signal::TERM))`, so the
   server stops if the app dies. Standard error is read line by line on the main
   loop: each line is written to the app's own standard error and kept in a ring of the
   last 50. `wait_future()` gives the exit (`if_exited` / `exit_status`, or the signal).
   `terminate()` sends SIGTERM, `kill()` `force_exit()`. Its test spawns `sh -c` stand-ins
   on a `glib::MainContext` without a display.

6. **Making the core**: on `MakeCore`, a plain thread waits for the server to answer:
   while the supervisor's current child is still the one it was started for (a
   generation number), it asks `ApiClient::local(<ReqwestHttpClient::unix_socket(socket)>)`
   for `server_info()`, every 100 ms until it answers. The first time the server
   answers, the same thread builds `HoardCore::new(Arc::new(ReqwestHttpClient::new()),
   Arc::new(MemorySecretStore::new()), store_dir, Some(Arc::new(
   ReqwestHttpClient::unix_socket(socket))))`; a failure there is the failure `Other`,
   its detail kept for Copy Details. The result crosses to the main loop over a channel
   (a `futures-channel` oneshot, already in the lock through glib, awaited by a future spawned on the main context), which sends
   `CoreMade` and keeps the core in the application. The core is made once: after a
   restart only the `server_info` wait runs, and the core's own connections reconnect
   by themselves. Core futures never run on the GLib context (gnome.md, Async); the
   thread uses the client's own blocking or a small runtime for the wait, never the
   GLib one.

7. **The window's content** (`main.rs` grows into `application.rs` and `window.rs` as
   needed; plain Rust builders, as `gnome-flatpak` began): an `adw::ToastOverlay`
   around a `gtk::Stack` inside the toolbar view's content, one child per state:
   - nothing (starting, before the second has passed; and ready, until `gnome-window`
     and `gnome-grid` fill it);
   - starting: `adw::StatusPage` with an `adw::SpinnerPaintable` as its paintable,
     title "Starting the Library…";
   - could not start: `dialog-warning-symbolic`, "The Library Could Not Start", the
     reason as its description, a suggested pill "Try Again" and a pill "Copy Details";
   - stopped: "The Library Stopped", "Hoard's server closed unexpectedly", "Start Again"
     and "Copy Details".
   Copy Details writes "Hoard <app version>", "hoard-server <version from `hoard-server
   --version`>" and the ring's lines to the clipboard, and adds the toast "Details
   copied to clipboard".

8. **Quitting**: an `app.quit` action with the accelerator `<Control>q`; the window's
   `close-request` activates it and returns `Propagation::Stop`. Quitting holds the
   application (`hold()`), hides the window and lets the supervisor stop the server;
   `Exit` releases and quits.

9. **Strings**: every text above enters `strings/catalog.toml` with a note saying where
   it shows, and `cargo xtask strings` regenerates; the reasons: "Another copy of Hoard
   is using this library" (InUse), "The folder it is kept in cannot be written to"
   (NotWritable), "It was last opened by a newer version of Hoard" (NewerLibrary),
   "Hoard's server could not start" (Other), each one sentence with no full stop, per
   gnome-screens.md's Reasons in words.

10. **Docs**: gnome.md (the library's directory, the store directory, how the app
    starts and watches the server, the death signal, the runtime's ffmpeg once seen),
    gnome-screens.md only if a widget differs from what it names, server.md, the open
    question's row removed from `docs/design/README.md`, dependencies.md (rustix).

## Decisions made here

Owner's choices, 2026-12-09:

- The bundled library's directory is the app's own data directory,
  `hoard/library` under GLib's user data directory
  ([gnome.md](../design/gnome.md#the-bundled-servers-lifetime)).
- The server tells the app why it could not start by its exit status: 3, 4 and 5 for
  the reasons the app words, 1 for any other ([server.md](../design/server.md)).
- rustix 1.1.6 sets the child's death signal
  ([dependencies.md](../design/dependencies.md#gnome)).

## State

Approved by the owner, 2026-12-09. Built: steps 1 to 10. `cargo test -p hoard-gnome`
passes. Seen under Broadway on 2026-12-10: the server starts on the library with
`--local-only` and its lines reach the app's standard error; the core is made and the
library's name logged; three kills bring it back and the fourth shows "The Library
Stopped", whose Start Again brings it back; Copy Details shows its toast; a library held
by a hand-started server shows "The Library Could Not Start" with the in-use reason, and
Try Again starts it once that server is stopped; the close button, Ctrl+Q and
`gapplication action dev.beaw.Hoard quit` stop the server ("stopped") and quit with
status 0; SIGKILL of the app takes the server down cleanly. Found there and fixed: a
server holding the library answered on the socket before the app's own server exited
with status 3, so the supervisor took it for a restart; an exit whose status names a
reason is now "could not start" on a fresh start even after the core was made.

`cargo xtask check` passed on 2026-12-10 (e912b04).

## Finishing (orchestrator, 2026-12-10)

- Step 1, acceptance checks, done. Shown under Broadway (`:8`, scratch `XDG_*`
  directories): the server on `<data>/hoard/library` with `--local-only`, its lines on
  the app's standard error, "the library \"bazzite\" answered"; four kills give three
  restarts (four "listening" lines) and "The Library Stopped", whose Start Again brings
  it back; Copy Details shows its toast; a hand-started server gives "The Library Could
  Not Start" with the in-use reason, Try Again with it still running shows the page again,
  and Try Again after it stopped starts the library; Ctrl+Q and the close button log
  "stopping"/"stopped" and the app exits 0, `gapplication action dev.beaw.Hoard quit`
  likewise, nothing left running; SIGKILL of the app: the server stops (socket removed,
  no WAL left). The starting page seen live, with a stand-in `hoard-server` that sleeps
  10 s before the real one. Exit statuses 3/4/5/1 asserted in `tests/binary.rs`; all
  37 `hoard-gnome` tests and the `serve` and `failure` tests pass.
  For "Not verified": the clipboard's contents (unit test only); the server's own exit
  status on quit (seen as its "stopped" line); the 15 s kill and the 60 s reset (unit
  tests only); everything in the Flatpak and on the owner's desktop.
- Seen in passing: a quit while starting did not finish until the stand-in's grandchild
  `sleep`, which held standard error open, ended: the exit is reported only once standard
  error reaches its end. The server's own children use `Stdio::null()` for standard
  error, so no present case; an issue.
- Step 3, scope: every changed file is in the plan; the direct `glib` dependency (the
  same crate, for `v2_72`) is recorded.
- Step 4, docs: compared gnome.md, gnome-screens.md, server.md, README; dependencies.md
  gains the direct glib and futures-channel. The runtime's `ffmpeg` waits for the
  owner's Flatpak check, which needs CI's bundle: the slice closes first, and the answer
  goes into gnome.md after it.
- Step 2: `cargo xtask check` passed on ea04a47 (with `ANDROID_HOME`).
- Step 5: reviewed on Fable, one pass, 2026-12-10. Three defects, below, back to the
  implementer. Filed as issues at close: no limit on a server that never answers nor
  exits; the exit reported only at standard error's end; unbounded line length in the
  reader; `SQLITE_CANTOPEN` worded as not writable; the starting page blanking for a
  second on each restart; checking the socket's peer is our own child.

## Next step

Implementer: fix these three defects from the review, each with a unit test where the
supervisor holds the rule, update gnome.md to match, run `cargo xtask check`, commit.

1. **Reopening while quitting** (`application.rs`, `activate`): after Ctrl+Q the window
   is hidden while the server drains; a second launch calls `present()` on it, showing a
   window that no longer responds, and the app quits anyway. While quitting, activation
   does nothing: the window stays hidden and the app quits as it was told.
2. **Try Again while a server for a failed core stops** (`supervisor.rs`, `TryAgain` and
   `ended` for `Child::Stopping`): the click is dropped, but gnome.md says Try Again
   waits. Make it wait: remember the Try Again, and when that server has exited, start
   afresh (count at zero). Drawn as starting from the click.
3. **A failure from an earlier start** (`application.rs`, `make_core`): an `Err` from an
   earlier generation's thread writes `detail` before the supervisor discards its
   `CoreFailed`, so Copy Details shows a dead start's line; and two `HoardCore::new`
   can run on the same store directory at once when a later start begins while an
   earlier one is still making the core. Write `detail` only for the current
   generation, and have at most one core being made at a time; a make that ends after
   its server exited still keeps a core that was made, and one that failed leaves the
   next start to try again.
