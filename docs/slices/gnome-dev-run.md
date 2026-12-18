# Slice: gnome-dev-run

- Track: gnome-dev-copy, milestone M2
- Design areas: [gnome.md](../design/gnome.md#development-copy) (Development copy, the run
  command), [tooling.md](../design/tooling.md#the-development-copy),
  [decision 0078](../decisions/0078-a-development-copy-of-the-gnome-app.md)
- Issues taken: none
- Model: medium (Sonnet). It follows xtask's tasks and the app's settings and reopening
  code; the subtle part, stopping the old copy and starting the new one without a race
  on the session bus, is fixed step by step below

## Goal

`cargo xtask gnome-dev` builds the development copy and `hoard-server`, stops the running
copy cleanly, starts the new one detached, and the copy reopens the item it showed and
reloads `style.css` from the source folder when the file changes.

## Acceptance checks

- [ ] `cargo test -p xtask` and `cargo test -p hoard-gnome` (with and without
  `--features devel`) pass, and clippy passes for both crates (with and without the
  feature for `hoard-gnome`). (Aimed at the crates; CI's run on the head commit is the
  check.)
- [ ] Unit tests in xtask: the cargo arguments (`build -p hoard-gnome --features
  hoard-gnome/devel -p hoard-server`, the `dev` profile); the four `hoard-devel` folders
  from `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME` and their
  defaults under `HOME`; `--fresh` refuses to remove any folder whose last component is
  not `hoard-devel`.
- [ ] Unit tests in hoard-gnome: the dev settings group (`[devel] item`) is read and
  written as the other groups are (missing, empty, a value, other groups kept).
- [ ] Run by the orchestrator, with the owner's leave (asked in this plan): from nothing
  running, `cargo xtask gnome-dev` builds and starts the copy, and prints the log's path;
  the owner opens an item and changes something visible in `crates/hoard-gnome/
  resources/style.css` (the orchestrator does the edit and reverts it), and sees it
  apply without a rebuild; `cargo xtask gnome-dev` again (after touching a `hoard-gnome`
  source file) restarts it, and it reopens on the same place, the same item, at the same
  window size; the time from the command to the new window is printed and recorded in
  tooling.md. With a file waiting in the upload list is not tried. `cargo xtask
  gnome-dev --fresh` starts it on an empty library. The orchestrator then stops it
  (its `quit` action) and confirms no process is left. Feedback, not evidence.
- [ ] CI on the head commit passes.

## Out of scope

- A file watcher that rebuilds on save; reloading anything but `style.css`.
- Seeding from the run command: `hoard-dev seed` is run on its own against the copy's
  socket.
- A cargo profile other than `dev`: measured on 2026-12-17, an incremental build of
  `hoard-gnome` after a change took about 10 s, inside the loop's minute. The debug
  server's slow thumbnails (about 100 s for the seed's 42 items) matter only while adding
  media; tooling.md records it.
- Background and portal behaviour (the dev profile never runs in the background).

## Plan

1. **xtask: `Task::GnomeDev { #[arg(long)] fresh: bool }`** in `xtask/src/main.rs`, in a
   new module `xtask/src/gnome_dev.rs`, following `openapi.rs`'s way of running a
   program. Doc comment: "Builds the GNOME app's development copy and the server,
   restarts the copy and leaves it running (docs/design/gnome.md, Development copy)."
   Steps, each a function with its own error message:
   1. Build: run `cargo build -p hoard-gnome --features hoard-gnome/devel -p
      hoard-server` in the workspace root, with `--locked` as the alias does; fail with
      cargo's status.
   2. Stop: if the session bus has an owner for `dev.beaw.Hoard.Devel` (`gdbus call
      --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method
      org.freedesktop.DBus.NameHasOwner dev.beaw.Hoard.Devel`, answer `(true,)`),
      activate its `quit` action (`gdbus call --session --dest dev.beaw.Hoard.Devel
      --object-path /dev/beaw/Hoard/Devel --method org.gtk.Actions.Activate quit '[]'
      '{}'`), then look again until the name has no owner, every 100 ms for at most
      30 s (a poll of a state nothing announces to this program: its sleep carries
      `#[allow(clippy::disallowed_methods, reason = "...")]` as tooling.md asks). Past
      the limit, fail: "the development copy did not quit within 30 s; it may be asking
      whether to stop adding files. Answer it, or close it, and run this again." and
      start nothing.
   3. `--fresh`: with no copy running, remove the four `hoard-devel` folders
      (`<XDG_DATA_HOME or ~/.local/share>/hoard-devel`, `<XDG_STATE_HOME or
      ~/.local/state>/hoard-devel`, `<XDG_CONFIG_HOME or ~/.config>/hoard-devel`,
      `<XDG_CACHE_HOME or ~/.cache>/hoard-devel`), each only if its last component is
      exactly `hoard-devel`, a missing one being fine.
   4. Start: create the state folder, open `<state>/hoard-devel/dev-copy.log` truncated,
      and spawn `target/debug/hoard-gnome` with stdin null, stdout and stderr to the
      log, in a process group of its own (`std::os::unix::process::CommandExt::
      process_group(0)`) so it outlives the command and the session's shell. Do not
      wait for it. Then look, as in step 2, until the name has an owner (at most 30 s);
      past the limit, fail and print the log's last lines.
   5. Print the log's path and the seconds from the command's start to the copy's name
      appearing.
   Pure functions for the parts the tests check: the cargo arguments, the four folders
   from an environment map, the `hoard-devel` check.
2. **hoard-gnome, reopening the item** (dev profile only):
   - `settings.rs`: a group `devel` with key `item` (the id of the item open in the
     viewer, or absent), `pub fn devel_item(&self) -> Option<String>` and `pub fn
     set_devel_item(&mut self, item: Option<&str>) -> std::io::Result<()>`, following
     `viewer_details`; tests as the other groups have.
   - Where the window's size and the last place are written at quit (`quit_now` and
     `close_window` in `application.rs`), in the dev profile also write the id of the
     item open in the viewer (the window knows it: `viewer.item_id()`, see `window.rs`
     around line 434; add a `pub fn open_item(&self) -> Option<String>` on `Window` if
     there is none), or clear it when none is open.
   - When the window has restored the last place after the core is made (where
     `last_shown` is used), in the dev profile, if `devel_item` names an item, open it
     with the existing `open_item_by_id`. An item that is gone shows what
     `open_item_by_id` shows today for a missing item.
   - gnome.md's Settings table gains the `devel` group's row, marked as the
     development copy's only.
3. **hoard-gnome, live `style.css`** (dev profile only), in a new small module
   `src/live_style.rs` started from the application's `startup` handler: a
   `gtk::CssProvider` loaded from `concat!(env!("CARGO_MANIFEST_DIR"),
   "/resources/style.css")`, added to the default display at
   `gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1`, and a `gio::FileMonitor` on that file
   (kept alive for the app's life) that loads the provider again on `ChangesDoneHint`,
   `Changed` or `Created`. A file that is missing or does not parse leaves the bundled
   styles and prints one line to stderr. Not built without the feature (`if
   Profile::current() == Profile::Devel`).
4. **Docs:** gnome.md's run-command paragraph names `gnome_dev.rs` and `live_style.rs`
   and drops the slice marker; tooling.md's development-copy list says how to run it,
   where the log is, and the measured time (the orchestrator adds the number after the
   run).
5. `cargo fmt`; the tests and clippy of both crates, one command at a time; commit.

The orchestrator runs the fourth acceptance check, which needs the owner's eyes and their
leave to show the window.

## Decisions made here

- The run command uses the `dev` profile (measured: about 10 s for an incremental build
  of `hoard-gnome`).
- It stops the old copy through its `quit` action and waits for its bus name to go; it
  starts nothing while the old one stays.
- The log is `~/.local/state/hoard-devel/dev-copy.log`, truncated at each start.
- The viewed item is kept in the dev copy's own settings group, `[devel] item`.

## State

Built by the implementer, 2026-12-17: xtask `gnome-dev` (`xtask/src/gnome_dev.rs`),
`[devel] item` setting, reopening in `window.rs`/`application.rs`, `live_style.rs`, docs.
Tests and clippy of xtask and hoard-gnome (both profiles) pass locally. Not run: the
command itself (the orchestrator's check).

## Next step

Orchestrator's run with the owner, 2026-12-17 (feedback, not evidence): the first
`cargo xtask gnome-dev` built (25 s: the server and core were stale) and started the copy
on the seeded library; the owner quit it by mistake with an item open, and the next run
(0.4 s, nothing to build) reopened that item at the same size; a rule added to
`style.css` turned the header bars red without a rebuild, and reverting it turned them
back; after touching a `hoard-gnome` source file the command asked the old copy to
quit, waited and restarted it in 3.0 s, on the same item; `--fresh` removed the folders
and started it on an empty library (0.6 s), which `hoard-dev seed` then filled; stopped
through its `quit` action, no panic, nothing left running.

Review (Opus) found six defects; the implementer fixes them:

1. **The binary path ignores cargo's target directory.** Start the `hoard-gnome` beside
   xtask's own executable (`std::env::current_exe()`'s parent: xtask runs from the same
   target directory and profile), not `root/target/debug`.
2. **Success reported when another copy holds the name.** Before quitting, read the old
   owner's PID (`gdbus call … --method
   org.freedesktop.DBus.GetConnectionUnixProcessID dev.beaw.Hoard.Devel`, answer
   `(uint32 1234,)`); after starting, wait until the name's owner's PID is the child's;
   if the child exits first (`try_wait`) or another PID owns the name, fail: "another
   development copy took the app id first (pid N); run this again".
3. **The kept item is wiped when the copy quits before its library is made.**
   `keep_devel_item` writes nothing while there is no core (as `keep_last_shown`), and
   leaves the key as it is while a reopen it was given has not yet shown its item in
   the viewer.
4. **A relative `XDG_*` value disagrees with GLib.** Take any non-empty value as it is,
   as GLib does; only an unset or empty one falls back to the default under `HOME`.
   Update the test.
5. **Design says the command waits for the copy to exit; the code waits only for the
   name.** With the PID from step 2, wait (same 30 s limit, same poll) until that
   process is gone as well as the name.
6. **tooling.md's `TBD`.** Replace it with the measured times: a restart with nothing to
   build about 0.5 s; after a change to `hoard-gnome` about 3 s; a first build after
   the server or core changed about 25 s (2026-12-17).

Then the tests and clippy of both crates, fmt, commit, report.
