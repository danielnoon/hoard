# Slice: gnome-supervisor

- Track: backlog-gnome, milestone M2
- Design areas: [gnome.md](../design/gnome.md#starting-and-watching-the-server),
  [gnome-screens.md](../design/gnome-screens.md#starting),
  [server.md](../design/server.md)
- Issues taken: #132, #133, #134, #135, #136, #137, #139, #140, #141
- Model: medium; the plan settles each rule, and the hardest part left is reading a pipe
  and waiting for an exit side by side without losing the last lines

## Goal

The app's supervision of its bundled server cannot be held up or misled by a server that
hangs, floods its output, leaves its pipe open or belongs to someone else, and closing
and quitting behave with a dialog open or when asked twice.

## Acceptance checks

- [ ] #132: a server that has not answered five minutes after it was run is stopped
  (SIGTERM, killed 15 s later) and the state is could-not-start, on a first start and on
  a restart; one that answered is not touched by its deadline; one from an earlier
  generation is ignored. Unit tests in `supervisor.rs`. Copy Details then says the server
  did not answer.
- [ ] #133: the exit of a process whose own child still holds its standard error is
  reported without waiting for that child, and the lines the process wrote before it
  exited are all kept. Test in `server_process.rs`: the script starts a child that holds
  fd 2 until the test releases it (a FIFO or its stdin, not a sleep), writes a line and
  exits; the exit arrives while the child still lives; the test then releases the child.
- [ ] #134: a line longer than 4096 bytes is cut there, on a character boundary, with "…"
  after it, both in what is kept and in what is passed on, and output with no newline
  never holds more than that in memory. Unit tests of the splitter.
- [ ] #135: `StartError::failure` gives `NotWritable` for SQLite's CANTOPEN only when the
  library's directory or the database's files cannot be written; a database path that is
  a directory gives none. Tests in `hoard-server/src/lib.rs`.
- [ ] #136: a starting page on screen stays on screen when the server exits and is started
  again: the restart draws no `Starting { shown: false }`. Unit test in `supervisor.rs`.
- [ ] #137: a socket answered by another process is not taken for the app's own server.
  Unit tests: a listener of the test process is its own pid's, is not another pid's, and
  a path with no socket is nobody's.
- [ ] #139: already done by an earlier slice. Its checks are the tests in `settings.rs`
  `writing_goes_through_a_temporary_that_is_not_left`,
  `a_side_over_the_limit_gives_the_default_size`, `a_file_over_the_limit_gives_the_defaults`
  and `a_group_or_key_this_build_does_not_know_is_kept`, which pass.
- [ ] #140: a quit after the app has begun to quit does nothing: it asks no question,
  shows no window and writes nothing. Read in the diff; the owner's or the
  orchestrator's look confirms it.
- [ ] #141: Ctrl+W with a dialog open closes the top dialog as Escape does, and with none
  closes the window; Ctrl+? or About while that dialog is open opens no second one. Seen
  in the running app by the orchestrator, headless.
- [ ] `cargo test -p hoard-gnome`, the server tests named above, and `cargo clippy` for
  both crates pass; CI is green on the pushed commit.

## Out of scope

- A new sentence for a server that did not answer: the page keeps "Hoard's server could
  not start" (owner, below).
- Background Apps' line while the library is stopped (#149), and everything else of the
  portal, Preferences and the Share dialog: `gnome-background-sharing`.
- The very first write of `settings.ini` is not synced (`g_file_set_contents` with no file
  there before): a crash then loses only a new install's defaults.
- One dialog over a different one (About, then Ctrl+?): unchanged.

## Plan

No new dependency and no new feature of one: the peer's pid comes from gio.

1. **`supervisor.rs`** (test-first; the module's own pattern).
   - `pub const ANSWER_DEADLINE: Duration = Duration::from_secs(300);`
   - `Event::AnswerDeadline { generation: u64 }` and `Action::NoAnswer` ("Keep for Copy
     Details that the server did not answer").
   - `spawned()` answers `MakeCore { generation }`, then
     `After(ANSWER_DEADLINE, Event::AnswerDeadline { generation })`. Existing tests that
     compare the whole list change with it.
   - `AnswerDeadline`: only when `generation` is the current one, the child is
     `Running { core_made: false }` and the state is not `Quitting`: `NoAnswer`, then
     exactly what `core_failed` answers. Share that code rather than copying it. A
     restart is treated the same: could not start, not an exit in a row.
   - `spawn()` draws `Starting { shown }` with `shown` true when the state already is
     `Starting { shown: true }`; every other start is unchanged.
   - `ended()`: the `|| reason.is_some()` clause and the comment about another server go,
     with the test
     `a_first_start_that_exits_with_a_reason_could_not_start_even_if_another_server_answered`:
     step 3 makes it impossible for another server to have answered.
2. **`server_process.rs`**.
   - A private `Splitter` (bytes in, whole lines out) with `MAX_LINE: usize = 4096`. It
     keeps at most `MAX_LINE` bytes of the line it is in, drops the rest up to the
     newline, and gives the cut line back with "…" at the last character boundary; invalid
     UTF-8 is replaced as now. `finish()` gives a last line that had no newline.
   - `spawn`'s future: read the pipe when it is ready
     (`PollableInputStreamExtManual::create_source_future`, then `read_nonblocking`) while
     waiting for `wait_future`, with `futures_util::future::select`. Waiting for readiness
     can be dropped without losing bytes; a pending `read_future` cannot, so do not use
     one. When the stream ends first, wait for the exit alone. When the exit comes first,
     drain with `read_nonblocking` until it would block, ends or fails, and at most
     64 KiB (a pipe's capacity: whatever the server left is in it, and a child still
     writing cannot hold the exit up), then `finish()`.
   - `ran_for` is taken when the exit is seen.
   - `ServerProcess::pid(&self) -> Option<i32>` from `subprocess.identifier()`.
   - `pub fn answers_as(socket: &Path, pid: i32) -> bool`: connects to `socket` and compares
     the peer's pid (`gio::Socket::credentials()`, `Credentials::unix_pid()`, which is
     `SO_PEERCRED`) with `pid`. Any failure is false. A server in another sandbox reads as
     pid 0 or an error, so it is not ours.
3. **`application.rs`**.
   - `make_core` takes the pid from the process of `generation`; with none, that server has
     exited, its exit is on its way, and nothing is run. `wait_and_make` gets the pid and
     asks `server_info` only once `answers_as` has been true; once true it is not checked
     again for that server. Not yet ours is the same as not yet answered: wait `ASK_EVERY`.
   - `perform(Action::NoAnswer)` keeps "the server did not answer within 5 minutes" in
     `detail` and writes it to standard error, as the other details are.
   - `quit()` and `show_window()` return at once when `quitting` is set. (Today a second
     quit after Stop and Close asks its question again, since the files are still
     unsent.) `quit_now` is guarded already.
   - Shortcuts and About each open once: a `Cell<bool>` set before the dialog is made (for
     About before its details are awaited) and cleared in `connect_closed`, or at once if
     there is no window to present it on.
   - Ctrl+W is bound to a new `win.close` action in place of `window.close`. The action,
     made where `window.rs` makes its others, closes `window.visible_dialog()` with
     `AdwDialog::close` when there is one, else calls `window.close()`. `close` honours a
     dialog that asks before it closes, and gives an `AdwAlertDialog` its close response.
4. **`hoard-server/src/lib.rs`**. In `failure()`, `CannotOpen` leaves the list and gets an
   arm of its own: `NotWritable` when `rustix::fs::access` (feature `fs`, already on) says
   the database's directory is not writable and searchable, or any of the database,
   `-wal` and `-shm` files that exist is not readable and writable; else none. A small
   function beside `failure`. `access` opens no file, so it is true with no descriptors
   left. Tests with a scratch directory at mode 0500, a database file at mode 0000, and a
   directory at the database's path, following `blobs.rs`'s permission test (the mode is
   put back at the end). `a_database_that_cannot_be_written_is_not_writable` keeps
   READONLY and PERM.
5. **Design files.**
   - `gnome.md`, "Starting and watching the server": the process (exit and output side by
     side, the line cap), the supervisor's rules (the deadline, the page kept across a
     restart, the reason clause removed), making the core (whose socket it is), closing
     and quitting (a second quit; Ctrl+W).
   - `gnome-screens.md`: already edited with this plan; check it against what was built.
   - `server.md`, the `serve` row: status 4's "SQLite unable to open or write the
     database" becomes what step 4 does.

## Decisions made here

- A server that has not answered in five minutes is stopped and the library could not
  start (owner, 2026-12-22; [gnome-screens.md, Starting](../design/gnome-screens.md#starting)).
  Long, because a database upgrade runs in that time and one that is stopped begins again.
- The page keeps its general sentence for it (owner, 2026-12-22; same place).
- Ctrl+W closes the top dialog, and the window when there is none (owner, 2026-12-22;
  [gnome-screens.md, Keys](../design/gnome-screens.md#keys-that-work-everywhere-in-the-window)).

## State

Approved by the owner, 2026-12-22. Steps 1 to 5 built (2026-12-22): `cargo test -p
hoard-gnome`, the server's `--lib` tests matching `tests::a_` and `--test binary`, and
`cargo clippy --all-targets` for both crates pass on this machine. `gnome-screens.md`
matches what was built.

## Next step

The review (Opus, 2026-12-23) found no acceptance check broken. Fix these, then close:

1. Ctrl+W closes the top dialog as its close button does (an alert gets its close response);
   it does not do what Escape does, which first leaves a subpage or a list of suggestions.
   Say so in `gnome-screens.md` (Keys), `gnome.md` (Closing and quitting) and the comment
   above `win.close`.
2. The `show-inbox` and `show-uploads` actions do nothing once `quitting` is set.
3. The detail kept for Copy Details reads "the server was not ready within 5 minutes", true
   also of a server that answered while its core was still being made; `gnome.md` with it.
4. `database_cannot_be_written`: a directory that does not exist is not "cannot be written",
   as for the files.
5. Tests in `server_process.rs`: a child that goes on writing after the server exits does not
   hold the exit up (it fails with the 64 KiB limit removed); the wait on the FIFO in the
   existing test is bounded by `HANG`.
6. Stale comments: `LibraryState::CouldNotStart` and the one in `window.rs`'s `library_view`
   say "a fresh start"; a restart that hits the deadline gets there too.

Seen by the orchestrator, headless, on 4eb21b97 (2026-12-23): Shortcuts and About opened
twice are one dialog each; `win.close` closes Share over Preferences, then Preferences, then
hides the window; a second quit changes nothing and the app exits 0; with another server
holding the library the page says so and the app never takes that server's answer.
