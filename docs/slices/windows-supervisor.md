# Slice: windows-supervisor

- Track: windows-library, milestone M3
- Design areas: [windows.md](../design/windows.md#starting-and-watching-the-server), [gnome.md](../design/gnome.md#starting-and-watching-the-server) (where the shared code lives), [core.md](../design/core.md) (the table of crates), [tooling.md](../design/tooling.md#windows)
- Issues taken: none
- Model: large. The hardest decision left is how the threads around one child process (its exit, its output, the wait for its answer, a stop) are ordered so that no result of an earlier server is taken for the present one's

## Goal

`hoard-windows` starts `hoard-server.exe` as its child, keeps it running by the rules the GNOME app follows, stops it cleanly, and gives the core an HTTP client that only ever reaches that child.

## Acceptance checks

"Shown in CI" is the `windows` job's run on the pushed head, by the named test.

- [ ] A new library becomes Ready with the real `hoard-server.exe`, and `server_info` is answered through `BundledLibrary::client()`. Shown in CI.
- [ ] `quit()` closes the server's input; the real server drains and exits with status 0, and only then is the listener told `on_quit`. Shown in CI.
- [ ] A real server that is killed is started again, the library is Ready again, and the same `client()` value is answered by the new server. Shown in CI.
- [ ] The fourth exit in a row is Stopped, and `try_again()` then starts afresh. Shown in CI, and by the shared state machine's tests on Linux.
- [ ] A library another server holds is `CouldNotStart(Serve(InUse))`. Shown in CI with two real servers.
- [ ] A pipe of the library's name that is another process's is sent no byte, and the library does not become Ready by it. Shown in CI.
- [ ] A program that cannot be run is `CouldNotStart(Other)`, and `problem()` names it. Shown in CI.
- [ ] The last 50 lines the server wrote are in `log()`, those written just before it exited included, and a child of the server's that keeps its standard error open does not hold up the exit. Shown in CI.
- [ ] A server that ignores its closed input is killed at the deadline. Shown in CI.
- [ ] When the process that supervises is killed, the real server stops by itself and lets the library go. Shown in CI.
- [ ] The GNOME app uses the same state machine and the same keeping of lines, from `hoard-supervisor`, and behaves as before: its tests and the moved ones pass in the `check` job.
- [ ] The workspace builds on Linux, with `hoard-windows` empty there; `hoard-windows` has no UniFFI attribute and no dependency on `uniffi`.
- [ ] The `windows` job runs clippy and the tests of `hoard-supervisor` and `hoard-windows`, and a change to either triggers it.

## Out of scope

- Making `HoardCore`, and anything exported to C#: the slices cut after `spike-windows-bindings` (decision 0219).
- Where the program and the library are (beside the app's executable, in the package's data): the first app slice. Both are arguments here.
- The text of Copy details and `hoard-server --version` in it; opening sharing again after a restart; the tray, closing, sign-out: the app's slices.
- Ending an `ffmpeg` left behind when a server that will not stop is killed: it ends by itself, as on GNOME.
- The GNOME app's issue #311 (its core can reach another server after a restart). Here the client's check at every connection answers it.
- A change to any rule of the state machine.
- A job object, and ending another server that holds the library (issue #473).

## Plan

### 1. `crates/hoard-supervisor`, shared by the two desktop apps

Plain Rust on every system; depends on `hoard-api` alone. `publish`, licence and so on inherited as the other crates do; named under `[workspace.dependencies]` in the root `Cargo.toml`.

- `src/lib.rs`: what `crates/hoard-gnome/src/supervisor.rs` holds now, moved with `git mv`, its tests with it. No rule changes. Doc comments that name SIGTERM, GTK or a signal say it for both systems: `Action::Terminate` is "tell the server to stop: SIGTERM, or on Windows closing its standard input". `Event::CoreMade` and `Action::MakeCore` keep their names; their comments say that an app which makes its core elsewhere reports `CoreMade` once the server has answered.
- `src/lines.rs`, re-exported: `KEPT_LINES`, `Lines` and `Splitter` with `MAX_LINE`, moved from `crates/hoard-gnome/src/server_process.rs` with the tests of splitting. `Splitter`, `push` and `finish` become `pub`.

In `hoard-gnome`, replace `mod supervisor;` in `main.rs` with `use hoard_supervisor as supervisor;`, so that every `crate::supervisor::…` path stays as it is (pull request 446 edits those files). `server_process.rs` uses `Lines` and `Splitter` from the crate and keeps the rest.

### 2. `crates/hoard-windows`

`#![cfg(windows)]` at the top of `lib.rs`, dependencies under `[target.'cfg(windows)'.dependencies]`, as `hoard-pipe` does: `hoard-supervisor`, `hoard-api`, `hoard-pipe`, `hoard-core` with `reqwest` and `local-pipe` (`reqwest` turns on the core runtime's I/O driver, and the app needs that client), `async-trait` (in `Cargo.lock` already, for implementing `HttpClient`), `windows-sys` with `Win32_Foundation` and `Win32_System_Threading`. No other dependency. Dev-dependencies as needed from those the workspace has.

Public surface (`src/library.rs`, re-exported with `LibraryState` and `Failure`):

```rust
/// Told what the bundled library does, on the supervising thread. Must not block.
pub trait LibraryListener: Send + Sync {
    fn on_change(&self, state: LibraryState);
    /// The server is gone after `quit`: the app may exit. Called once, last.
    fn on_quit(&self);
}

/// The library on this PC: `hoard-server.exe` as a child, watched.
pub struct BundledLibrary { /* … */ }

impl BundledLibrary {
    /// Starts `program` on `library`. An error only if no thread could be made.
    pub fn start(program: PathBuf, library: PathBuf, listener: Arc<dyn LibraryListener>) -> io::Result<BundledLibrary>;
    pub fn state(&self) -> LibraryState;
    /// Reaches the present server and no other process, across restarts; `HttpError::Connect` while there is none.
    pub fn client(&self) -> Arc<dyn HttpClient>;
    pub fn try_again(&self);
    pub fn quit(&self);
    /// The last lines the servers wrote, oldest first, across restarts.
    pub fn log(&self) -> Vec<String>;
    /// Why the last start failed, where the app knows more than the server said.
    pub fn problem(&self) -> Option<String>;
}
// Dropping it is quit(), without waiting.
```

**One thread owns everything that changes**: the `Supervisor`, the present process, the pending timers. Everyone else sends it a message over one `std::sync::mpsc` channel. It waits with `recv_timeout` until the nearest timer. It performs actions and queues events as `perform_all` does in `crates/hoard-gnome/src/application.rs`. `state()`, `log()` and `problem()` read small mutexes it writes; `state()` is written before the listener is called. Messages from a process carry its generation, and one of an earlier generation is dropped. The thread ends after `Action::Exit`, having called `on_quit`.

**The process** (`src/process.rs`): `std::process::Command` with `serve --library <dir> --local-only --stop-when-stdin-closes`, standard input and error piped, standard output null, `creation_flags(CREATE_NO_WINDOW)` (a console with no window, which the server's `ffmpeg` inherits; not `DETACHED_PROCESS`). Per process:

- A reader thread: blocking reads of standard error through `Splitter`; each line is kept in `Lines`, and one that `Upgrade::of_line` knows is sent as its event. It stops once the process is marked gone.
- A waiter thread: `WaitForSingleObject` on a duplicate of the process's handle (the crate's one `unsafe` call, with its `SAFETY` comment), takes how long it ran, waits for the reader to reach the end of the pipe for at most one second (`LAST_LINES`: a child of the server's may hold the pipe open), marks the process gone, then reports the exit. The supervising thread then reads the status with `Child::wait`, which returns at once.
- Terminate drops the `ChildStdin`. Kill is `Child::kill`.

**The answer** (`src/client.rs`): a thread per generation, on a `hoard_core::runtime::Core` of its own, asks every 100 ms until it is answered or the process is marked gone, as `wait_and_make` does in the GNOME app. Each try takes `hoard_pipe::name(library)` (an error until the server has made the folder) and asks `server_info` through `ApiClient::local` over `LocalHttpClient::named_pipe(name, PipeServer::Process(handle))`, `handle` a duplicate of the child's. Answered, it sends the supervising thread the name. That thread, if the generation is still the present one, makes **a new** `LocalHttpClient` for the shared client (the asking one's connections belong to the runtime that is going away), puts it in, and only then handles `CoreMade`. A runtime that cannot be made is `CoreFailed`, with `problem()`.

`BundledClient` implements `HttpClient` over `RwLock<Option<Arc<dyn HttpClient>>>`: it takes the present client, lets the lock go, and passes the call on. The present client is taken out when its process is gone.

`Action::NoAnswer` and a program that would not run set `problem()` with the GNOME app's wording; a new process that runs clears it.

### 3. Tests

State machine and lines: moved, on every system. In `hoard-windows` (`src/tests.rs`, `cfg(windows)`), one test for each check above that says so:

- **The real server** is `hoard-server.exe` in the folder above the test program's own (`target/<profile>`); missing, the test fails saying to run `cargo build -p hoard-server`. CI's command tests `hoard-server` in the same call, which builds it.
- **A fake server** is the test program itself run again, through an internal constructor that takes what makes the `Command`, filtered to one `#[ignore]`d test that reads its part from an environment variable: exits with a status, writes 60 lines and exits, leaves a child holding standard error, ignores its input.
- **The killed app** is the same trick: a child test program supervises a real server, and is killed once its library is Ready.
- The 15-second deadline is not waited for: the test sends `Event::QuitDeadline` by the internal channel.
- That no byte is sent to another's pipe: the test holds the library's pipe with `hoard_pipe::Listener`, accepts connections, and after the second one reads the end of the first with nothing before it (the second is the sentinel).
- No test waits a fixed time; each is bounded by `HANG` (`docs/design/tooling.md`, "Tests and time"). Scratch folders are the test's own and removed. A server a failed test leaves is killed on drop.

On Linux, `cargo check --target x86_64-pc-windows-gnu -p hoard-windows --tests` type-checks it. Windows runs come from the orchestrator.

### 4. CI

- `.github/workflows/ci.yml`, job `windows`: `-p hoard-supervisor -p hoard-windows` in both commands.
- `.github/scripts/changed-areas.sh`: `hoard-supervisor` under `gnome` and `windows`, `hoard-windows` under `windows`, and its comment.

### 5. Documents

- `windows.md`: "Starting and watching the server" rewritten as built, no longer Proposed; the opening's "Nothing of the app is built", "The parts" and the Open table's row on what the supervisor shares.
- `gnome.md`: where the state machine and the lines now live, and nothing else.
- `core.md`'s table of crates, `tooling.md` (the layout, the `windows` job, path filters).

## Decisions made here

Owner, 2027-01-02, in windows.md, "Starting and watching the server":

- The rules are shared with the GNOME app through a crate, `hoard-supervisor`, over a copy.
- No job object kills the server with the app. The owner would rather have a button that restarts a library that is in use, for the rare server that hangs as its app crashes: issue #473, since it needs its screen designed.

## State

Approved by the owner, 2027-01-02.

Every step is built. Linux tests and the mingw type-check pass, and every test of
`hoard-supervisor` and `hoard-windows` passed in the Windows virtual machine (2027-01-02),
which is not evidence: CI's `windows` job is still to show them.

`finish-slice`: pushed as 3e30d6c4, run 53270169762 pending; scope held against the plan, every
file accounted for (dependencies.md's users of windows-sys is the one addition, kept); decision
0220 written; the review (Fable) ran on 3e30d6c4 and found no defect of behaviour; what it found is under Next step. Dropped: the reader thread that stays while a child of the server's holds standard error open, which is bounded by that child (a comment says so); the killed-app test's scratch folder after a failure. For "Not verified": no console window
shows; the five-minute deadline and the upgrade's pause on Windows.

## Next step

The implementer makes these fixes from the review, all in `crates/hoard-windows` and its part of
windows.md, and commits:

1. `LAST_LINES` and `KILLED` become values `start_with` is given (a small `Limits`), `start` giving
   the present ones. The tests of a server that writes and exits, and of the kill at the deadline,
   give limits far longer than `HANG`, so that a stalled runner cannot fail them.
2. `a_child_that_holds_standard_error_open…`: the fake writes its 40 lines and waits for a file the
   test makes once it has seen line 40; only then it exits. The last line with no newline moves to
   the test of a server that writes and exits, where the pipe's end is waited for.
3. `a_dropped_library_stops_its_server` asserts that the server ended with status 0, so that a kill
   at the 15-second deadline cannot pass for it.
4. A test waits for `Starting { shown: true }`, which only a timer brings.
5. An answer that comes while the library is not starting (quitting, or a server being stopped) leaves
   no client: the client is kept only if the state is `Ready` once `CoreMade` is handled, and is set
   before the listener hears of Ready. With a test, through the internal channel.
6. Tests that `Message::CoreFailed` and the answer deadline set `problem()` and could not start.
7. `another_program` returns at once when its variable is not set.
8. `LibraryListener`'s comment: a listener must not panic either, since that ends the supervising
   thread and with it the server.
9. A comment where the reader thread may outlive the server.
10. windows.md's table of differences: on GNOME each line is passed on to the app's own standard error;
    a Windows app has none, and the lines are only kept.

Then: push, and read the run.
