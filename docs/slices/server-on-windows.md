# Slice: server-on-windows

- Track: server-on-windows, milestone M3
- Design areas: [windows.md](../design/windows.md) (The local pipe, The server on Windows,
  Building and checking, Starting and watching the server, ffmpeg),
  [server.md](../design/server.md) (Listening, On Windows, Blob store),
  [core.md](../design/core.md) (Workspace), [tooling.md](../design/tooling.md)
  (Windows, CI, Path filters, Dependency checks), [auth.md](../design/auth.md) (Local
  trust and bootstrap), [dependencies.md](../design/dependencies.md)
- Issues taken: #33
- Model: large. The hardest decision left is the pipe's access and identity checks, and
  its lifetime: instances, cancellation and closing, in code the implementer cannot run.

## Goal

On Windows, `hoard-server` builds, serves a library over a named pipe only its own user
can open, stops cleanly, and passes its tests in CI.

## Acceptance checks

CI:

- [x] A `windows` job on `windows-2025` passes `cargo clippy --all-targets -- -D warnings`
      and `cargo test` for `hoard-pipe`, `hoard-api`, `hoard-query` and `hoard-server`,
      named one by one, never `--workspace`. `ci` needs it.
- [x] The job is skipped only when `changed-areas.sh` answers `windows=false`:
      `printf 'docs/x.md\n' | .github/scripts/changed-areas.sh` says so, and a path in
      `crates/hoard-server/` or `crates/hoard-pipe/`, or `.gitattributes`, says `true`.
- [x] `deny.toml` lists `x86_64-pc-windows-msvc` and the `deny` job passes.
- [x] The Linux, Android and Flatpak jobs still pass, with no test removed from Linux.

The pipe's server side, each a test in the `windows` job:

- [x] The pipe's access list has exactly one entry, the current user's SID, is protected
      from inheritance, and the pipe's owner is that SID (read back from the handle).
- [x] The pipe refuses remote clients: opened as `\\127.0.0.1\pipe\<name>` it fails, while
      a pipe the test makes without the refusal opens that way. If the runner shares no
      files, so that the second fails too, this is not shown, and the report says so.
- [x] With another first instance of the name held open, the server does not start and its
      error names the pipe.
- [x] With one client connected and idle, a second connects and is answered.
- [x] Two libraries have two names; one library reached by two spellings of its path has one.

The pipe's client side, each a test in the `windows` job:

- [x] The client opens the pipe at identification level: a test server that impersonates
      its client finds `SecurityIdentification`.
- [x] `PipeServer::Process` accepts the pipe of that process and refuses another
      process's before a byte is sent: the test server sees the connection end with
      nothing read.
- [x] `PipeServer::SameUser` accepts a pipe owned by the current user. The refusal is
      tested on the comparison, with another SID; a second Windows user is not made in CI.

The server:

- [x] `serve --stop-when-stdin-closes` drains and exits 0 when its standard input closes,
      on Linux and Windows. Without the flag, a server whose input is closed at once keeps
      serving.
- [x] On Windows, Ctrl-Break stops it the same way (a test sends it to a child in its own
      process group).
- [x] A killed server's library opens again at the next start, on Windows too.
- [x] A server restarted on its library while a client's old connection is still closing
      starts, and one never released fails as in use after the wait.
- [x] `invite` reaches a running server over the pipe and says "No server is running" when
      there is none.
- [x] An upload, a commit, a thumbnail, a conversion, a purge and a reconcile pass their
      existing tests on Windows, with ffmpeg and ffprobe the pinned build.

## Out of scope

| Left alone | Where it goes |
|---|---|
| `hoard-core`'s client of the pipe, and its tests on Windows | `core-on-windows`, next in this track |
| Packaging, the shipped LGPL ffmpeg and checking it for every codec, firewall, start at sign-in | `spike-windows-package` |
| The supervisor, a job object, `hoard-windows`, any C# | The first app slices |
| `hoard-dev`, `hoard-gnome` and `xtask` on Windows | Not built there, by windows.md |
| File names Windows cannot write | `server-export`, and the clients that save files |
| Retrying a rename or removal a scanner blocks | An issue, if a run or the package spike shows one. The purge's failures are already tolerated (step 5) |
| Telling an ffmpeg ended by Task Manager from one that failed | An issue: both exit 1 on Windows. A crash is told apart (step 6) |
| #304 (paused clock over real sockets) | `server-tests` |
| ARM64 | When someone needs it |

## Plan

Order matters: steps 1 to 3 change no behaviour on Linux and can be proved there. Push
after each step that touches Windows code and read the `windows` job.

### 1. The seam, on Linux

`crates/hoard-server/src/local_endpoint.rs` becomes a folder: `mod.rs` (shared names),
`unix.rs` (today's code, unchanged), `windows.rs` (step 4). What the rest uses, the same on
both systems:

```rust
pub struct LocalListener;                       // axum::serve::Listener, as now
impl LocalListener { pub async fn bind(path: &Path) -> Result<Self, EndpointError>; }
pub type LocalStream;                           // UnixStream, or hoard_pipe::Client
pub async fn connect(path: &Path) -> io::Result<LocalStream>;
pub fn default_path(library: &Path) -> io::Result<PathBuf>;
```

- `bind` becomes async, for the wait in step 4.
- `default_path` is `server.sock` in the library on Unix and the pipe's name on Windows.
  It replaces `Library::default_socket` and `main.rs`'s `library.join(SOCKET_FILE)`. A
  library that does not exist is `NotFound`, which `invite` reports as no server running.
- `--socket` keeps its name. On Windows it takes a pipe's name, and anything not starting
  `\\.\pipe\` is an error naming `--socket`.
- `invite.rs`, `connections.rs`'s tests, `tests/support/mod.rs`, `binary.rs`,
  `shutdown.rs`, `ingest.rs`, `uploads.rs`, `probe.rs`, `convert.rs` and `thumbnails.rs`
  connect through `local_endpoint::connect`.
- `tests/support` gains `endpoint_is_gone(&Path)`, for the checks that say
  `!socket.exists()`: on Windows `exists()` opens the pipe and uses up an instance. It and
  the polls (`wait_until_listening`, `socket_closed`, `closed`) make one attempt to open,
  never `connect`, which waits while a pipe is busy.

### 2. Stopping, on Linux

`main.rs`: `serve` gains `--stop-when-stdin-closes`. A named `std::thread` reads standard
input to its end, discarding it, then sends on a `oneshot` the shutdown future also waits
for. Not `tokio::io::stdin`: its read cannot be cancelled and holds the runtime open when
something else stops the server. A read error counts as closed.

The signals move to `stop_signals()`, one function per system: SIGTERM and SIGINT, or
`tokio::signal::windows::{ctrl_c, ctrl_break}`. They are installed before the endpoint
exists, as now.

`binary.rs` gets the flag's two tests. `Running` stops its server by a signal on Unix and
by closing its input on Windows, so every other test keeps its shape; the SIGTERM and
SIGINT tests are `cfg(unix)`.

### 3. The operating system's calls in one place

`crates/hoard-server/src/platform/{mod,unix,windows}.rs`. The Unix side moves today's code.

| Function | Unix | Windows |
|---|---|---|
| `private_dir(&Path)` | `DirBuilder`, recursive, 0700 | `create_dir_all` |
| `private_file(&mut OpenOptions)` | 0600 | nothing |
| `open_to_sync(&Path)` | open to read | open to write: flushing and setting a time both need it |
| `make_read_only(&File)` | 0400 | nothing |
| `sync_dir(&Path)` | open and sync | nothing |
| `has_one_name(&Path, &Metadata)` | `nlink() == 1` | `GetFileInformationByHandle` |
| `write_all_at(&File, &[u8], u64)` | `FileExt::write_all_at` | a loop over `seek_write` |
| `free_space(&Path)` | `statvfs` | `GetDiskFreeSpaceExW`, the caller's quota |
| `host_name()` | `/proc/sys/kernel/hostname` | `GetComputerNameExW` |
| `cannot_write(directory, files)` | `access` | open each file there to write; make and remove a file in the directory |
| `sqlite_path(&Path)` | the path's bytes | its text; not Unicode is `InvalidInput` |

Callers: `blobs.rs` (`hold`, `place`, `adopt`, `copy_to`, `open_folders`), `uploads/mod.rs`,
`thumbnails/mod.rs`, `library.rs`, `db/copies.rs` (its copy is opened to sync; its two
folder syncs), `lib.rs`. `rustix` moves under `[target.'cfg(unix)'.dependencies]`.

### 4. The pipe: a new crate, `crates/hoard-pipe`

Both the server and, from `core-on-windows`, the core need the name, the opening and the
checks, and neither depends on the other. The crate is `#![cfg(windows)]` throughout, so it is empty
elsewhere, and its users depend on it under `cfg(windows)`. Dependencies: `blake3`,
`tokio` (`net`, `time`), `windows-sys` (`Win32_Foundation`, `Win32_Security`,
`Win32_Security_Authorization`, `Win32_Storage_FileSystem`, `Win32_System_Pipes`,
`Win32_System_Threading`). Each `unsafe` block carries a `SAFETY` comment.

```rust
/// `\\.\pipe\hoard-` and the first 32 hex digits of the BLAKE3 hash of the library's
/// canonical path.
pub fn name(library: &Path) -> io::Result<OsString>;

pub struct Listener;                            // holds the instance that waits
impl Listener {
    pub fn first(name: &OsStr) -> io::Result<Listener>;
    pub async fn accept(&mut self) -> Server;   // cancel-safe
}
pub struct Server;                              // AsyncRead + AsyncWrite
pub type Client = tokio::net::windows::named_pipe::NamedPipeClient;

pub enum PipeServer { SameUser, Process(OwnedHandle) }
pub async fn open(name: &OsStr, server: &PipeServer, within: Duration) -> io::Result<Client>;
```

**Listening.** The security descriptor is built once, from text:
`O:<sid>D:P(A;;GA;;;<sid>)`, the SID being the process token's user. Every instance is
made with it, through `ServerOptions::create_with_security_attributes_raw`, with
`reject_remote_clients(true)`; only the first has `first_pipe_instance(true)`.

`accept` waits on the held instance, makes the next one, then swaps them and returns the
connected one. If making the next fails, it logs, waits and tries again while still
holding the connected one; it never returns a stream leaving the name unheld. Dropping the
future at any await loses no connection: the connected instance is still in `self`, and
connecting it again succeeds.

**Taking the name.** `LocalListener::bind` tries `first` again on `ERROR_ACCESS_DENIED`
for up to 5 seconds, then gives `EndpointError::InUse`. A pipe's name lives until both
ends of its last instance have closed, so a server restarted at once can meet its own
predecessor's name while a client is still letting go. The library's lock is already held,
so this never waits for another Hoard server on the same library.

**Ending a connection.** Dropping a pipe does not cancel a write in progress (mio keeps
it, to flush it), so a client that does not read would keep the instance, and the name,
alive. `Server` therefore remembers whether `poll_shutdown` completed. Dropped without it
(aborted at the deadline, or carrying an event stream), it calls `disconnect()`, which
throws away what is unread. Dropped after it, it does not, so that the end of an answer is
never lost. After a disconnect the client reads an error (`ERROR_PIPE_NOT_CONNECTED`) and
not an end of file; the shutdown tests accept either as ended.

**Opening.** `open` uses tokio's `ClientOptions`, setting
`security_qos_flags(SECURITY_IDENTIFICATION)` in words, not by default. On
`ERROR_PIPE_BUSY` it tries again every 10 ms until `within`. Then, before returning the
stream:

- `SameUser`: the owner in the pipe's security descriptor (`GetSecurityInfo`) equals the
  current user's SID. Setting another's SID as owner takes a privilege an ordinary
  account lacks.
- `Process`: `GetNamedPipeServerProcessId` equals `GetProcessId` of the handle given. The
  handle being held is what stops the number being used again.

A failed check is `PermissionDenied`. `local_endpoint::connect`, and so `invite`, uses
`SameUser`.

### 5. The server on Windows

- `local_endpoint/windows.rs` over `hoard_pipe`, keeping `accepted` and `path`.
- **Files in use**, traced for this plan: ffmpeg opens a blob without sharing deletion, so
  a removal or a hold fails while it reads. `purge::delete_for_good` logs and goes on, and
  reconcile holds the file later; reconcile counts a failed hold and goes on. Nothing
  changes; one Windows test holds a blob open that way, purges it, and sees a later
  reconcile hold it. Rust opens its own files sharing deletion, so the server's readers
  block nothing. Write this into server.md.

### 6. ffmpeg

- No code for its place: on Windows, Rust's `Command` looks for a bare name in the
  running program's own folder before the `PATH` (read in the standard library's 1.101.0
  source, 2026-12-28), so programs beside `hoard-server.exe` are found first. Written into
  windows.md.
- `status.code().is_none()` never holds on Windows. A helper, `probe::ended_by_system`,
  adds Windows' exceptions (codes from 0xC0000000), used where `convert.rs` and `probe.rs`
  judge a killed program, with a unit test.

### 7. The server's tests on Windows

Port rather than gate, unless the thing tested is Unix's own. `cfg(unix)`, each with a
one-line reason: modes and `/proc`, a socket file's life, `/bin/sh` stand-ins for ffmpeg
(`probe.rs`), `kill`, a path that is not UTF-8, `/dev/shm`, the TCP half of
`a_stream_that_is_not_read_does_not_hold_the_stop` (`tcp_wmem`). `/dev/null` as an input
becomes an empty scratch file. Symlinks and inode comparisons get Windows forms where the
test is of Hoard's rule.

`local_endpoint/windows.rs` and `hoard-pipe` get the tests the acceptance checks name.

### 8. CI

- **`.gitattributes`** at the root: `* text=auto eol=lf`. The Windows runner's git writes
  CRLF otherwise, which would change the migrations' SQL and `openapi.json` under their
  tests. No file in the index has CRLF today (checked 2026-12-28).
- **`changed-areas.sh`**: a `windows` output for `windows/*`, `crates/hoard-pipe/*`,
  `hoard-server`, `hoard-api`, `hoard-query`, the root Cargo files, `VERSION`, `rust-toolchain.toml`, `.cargo/*`, `.gitattributes`, `.github/*`.
  `hoard-pipe` joins `gnome` and `android` too, whose crates name it.
- **The `windows` job**: checkout; the pinned toolchain; `rust-cache`, not on a tag; nasm
  and ffmpeg, each downloaded with `curl`, checked against its SHA-256 and put on
  `GITHUB_PATH`, as `deny` fetches cargo-deny; then clippy and tests for the four crates.
  `nasm` is not in the runner image's list (read 2026-12-28).

| Download | SHA-256 |
|---|---|
| `https://www.nasm.us/pub/nasm/releasebuilds/3.02/win64/nasm-3.02-win64.zip` | `161d0bfaff53c2f9e9f3e69fd0672323ebabafd1268976a5cec11be92a19aee7` |
| BtbN/FFmpeg-Builds, `autobuild-2026-11-30-12-45`, `ffmpeg-n9.1-7-gb19b76de55-win64-gpl-shared-9.1.zip` | `65b78c3dd8e2885e1ac98f8ff39ae04fde4d88e9373fe30f24b87a4644ff3df4` |

- `deny.toml`: the Windows target. A licence it brings that is not allowed is a question
  for the owner, not an entry to add.

### 9. Documents

Bring to what was built: windows.md (the pipe, the server, ffmpeg, stopping, Building and
checking), server.md (Listening; On Windows rewritten to what was built, including that a
rename there is not forced to disk), auth.md, core.md (Workspace), tooling.md (Windows, CI,
Path filters, Dependency checks), dependencies.md, and the comments in `deny.toml`.
"Nothing here is built" in windows.md is narrowed to the app. The owner's answers below
are in these files already.

## Working on Windows code

- The implementer may push to `track/server-on-windows`, and only there, and read the
  `windows` job itself (`gh run list`, `gh run view --log-failed`). This replaces the
  brief's rule for this track (owner, 2026-12-28). It opens, merges and tags nothing.
- Before a push, `cargo check --target x86_64-pc-windows-gnu -p <crate>`, one crate at a
  time. The dev container needs `gcc-mingw-w64-x86-64` from apt and
  `rustup target add x86_64-pc-windows-gnu`. If a crate's C or assembly will not build that
  way, leave it to CI and say so. It is never evidence.

## Decisions made here

All the owner's, 2026-12-28.

| Decision | Written into |
|---|---|
| Two slices: this one, and `core-on-windows` after it in the same track | ROADMAP.md, windows.md |
| `windows-sys` 0.101.0 | dependencies.md |
| A crate of its own for the pipe, `hoard-pipe` | windows.md, core.md |
| The core's own connector on hyper, so that whose pipe it is can be checked | windows.md, dependencies.md |
| `serve --stop-when-stdin-closes`, on every system | windows.md, server.md |
| The folder's own permissions, and no read-only mark on a blob | server.md |
| ffmpeg beside `hoard-server.exe` | windows.md, server.md |
| CI's tests use the pinned GPL ffmpeg, never shipped | windows.md, dependencies.md |
| CI's nasm is the pinned zip | windows.md, dependencies.md |
| One crate at a time may be type-checked for `x86_64-pc-windows-gnu` before a push | windows.md, tooling.md |
| The implementer may push to this branch and read its runs | Above |

Not checked: the licences of the crates only Windows compiles. The `deny` job is their
first check; one that is not allowed comes back as a question.

## State

Approved by the owner, 2026-12-28.

Built, 2026-12-28: all nine steps. Every job passes in CI's run 52267544260 on commit
3c41d24d. In its `windows` job clippy is clean and 1,152 tests pass, none fails, and two
at-scale ones are ignored, as on Linux. The remote-client check was shown: the pipe made
without the refusal opened over `\\127.0.0.1`, and Hoard's did not.

Differs from the plan:

- The tests that wait for a listener to close wait for its `accepted` count to end, not for
  a failed attempt to open: a pipe that is busy and one closed under a client look alike.
- `hoard-pipe` also depends on `tracing`, already in the workspace, for what `accept` logs.
- The server is made to work with ffmpeg 9.1, which the plan pins for the tests: it knows
  the demuxer `webp_anim`, and encodes an EXR's linear samples as sRGB itself, since the
  decoder's `-apply_trc` is gone.
- The job's tests run from PowerShell, not bash.

Checked by the orchestrator, 2026-12-28 (`finish-slice`):

- Steps 1 to 4 done. CI's run 52270809973 on 909e6e16 passed every job; its `windows` log
  shows the tests each acceptance check names. The scope holds, the ffmpeg 9.1 fixes
  included, since the tests could not pass on the pinned build without them.
- Independent review done (extra-large model, one pass): nothing high; its findings are
  sorted below.
- For "Not verified": a second Windows user; Windows 11 or a real desktop; ffmpeg found
  beside `hoard-server.exe`; the LGPL ffmpeg that ships; a power cut after a rename; a
  restart of two real server processes while a client lets go (tested on the listener).
- To file: ffmpeg ended by Task Manager; Linux CI runs only ffmpeg 8.1; no
  `timeout-minutes` on the `windows` job.

Dropped from the review, with why:

- `invite` against a stopped server whose name a client still holds says the pipe is busy,
  not that no server runs. Kept: a running server at its connection cap looks the same, and
  "No server is running" would be wrong of it. Documented instead (fix 2).
- The EXR and `webp_anim` changes are outside the plan's steps. Kept: the pinned ffmpeg
  cannot pass the plan's conversion check without them.
- `scratch::Unwritable` in the library's own dependencies follows `scratch`'s pattern; its
  use on a file under a restore privilege does not arise, since CI runs from PowerShell.
- Clients that connect at once are let in about 10 ms apart: for `core-on-windows`, in whose
  draft it is written.

Fixes of the review: all seven are written.

- 4 was a defect. CI's run 52275602291 on dad84d9a, with `poll_shutdown` unchanged, failed
  both of its tests: 4096 bytes arrived of an answer of 220737. `poll_shutdown` now
  completes once the pipe has taken every byte, found out by a write of no bytes, which mio
  refuses while another is in progress.
- 1, made strict, disproved what it was to show. A client does not hold the name of a
  stopped server, whatever it has left to read: run 52280303043 on d4238259 counted no
  instance of the pipe with 28 KiB unread. Only the server's own handles hold it. The test
  now has the server keep a connection, and a second shows that a client still reading keeps
  no name.
- 2 follows: `invite` against a stopped server says that none is running, and "busy" is left
  for a server at its cap. server.md says that, in place of what the fix asked for; the
  first of the findings dropped above rests on the same mistake.

## Next step

Read CI's run on the last commit, then close the slice (`finish-slice`). The review's seven
fixes, all written, not to be reviewed again:

1. `local_endpoint/windows.rs`, `a_name_is_waited_for_while_a_client_lets_go_of_it`: its
   negative half passes whatever the client holds, since the listener's own handles are not
   closed until the runtime's driver has run. First wait, on a state and not a time, until
   only the client's connection keeps the name (`GetNamedPipeHandleStateW`'s count of
   instances is 1, say), then show the name is still refused.
2. server.md, "On Windows": say what `invite` reports while a client still holds the name of
   a server that has stopped (busy, after 5 seconds).
3. `hoard_pipe::is_pipe` accepts `\\.\pipe\..\C:\file`, which Windows resolves to a file.
   Refuse `\` and `/` after the prefix, with a test.
4. The end of an answer when the process exits. `Server::shut_down` is set as soon as
   tokio's `poll_shutdown` returns, which for a pipe does nothing, so a last write may still
   be pending. Write a test on the real binary: an answer larger than the pipe's buffer, the
   server told to stop, the client reading only after the server's process has ended; every
   byte arrives, or the server waited for the client within its drain deadline. If it fails,
   make `poll_shutdown` complete only when no write is pending, so that a client that does
   not read is ended at the deadline as today. If that cannot be had from mio's and tokio's
   public API, return with the question.
5. `Listener::accept` logs an error every 100 ms while Windows goes on refusing: log the
   first of a run of failures only.
6. `changed-areas.sh`: `clippy.toml` sets `windows=true`; tooling.md's path filter says so.
7. The `windows` job gets `timeout-minutes: 45`, since a hung test would hold it for hours.
