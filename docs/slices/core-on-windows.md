# Slice: core-on-windows

- Track: server-on-windows, milestone M3
- Design areas: [windows.md](../design/windows.md) (The parts, The local pipe, The server on
  Windows, Building and checking), [core.md](../design/core.md) (Implementations, The
  contract, The contract suite), [tooling.md](../design/tooling.md) (Windows, CI, Path
  filters), [dependencies.md](../design/dependencies.md) (Windows)
- Issues taken: none
- Model: large. The hardest decision left is how the client ends a connection: a release,
  a cancel or a drop at any await must close it, over a pipe the implementer can run only
  in CI.

## Goal

`hoard-core` reaches a server over its pipe, checks whose it is before it sends anything,
and passes its tests on Windows in CI.

## Acceptance checks

- [ ] The `windows` job runs clippy (`--all-targets -- -D warnings`) and the tests of
      `hoard-core` too, and `changed-areas.sh` says `windows=true` for a path in
      `crates/hoard-core/` or `strings/`.
- [ ] Every HTTP contract case passes against `LocalHttpClient` over TCP, on Linux and on
      Windows.
- [ ] Every case but `unresolvable_name_is_connect` passes against `LocalHttpClient` over a
      named pipe, on Windows. That one has no meaning there: the client goes to its pipe
      whatever the URL's host.
- [ ] A client made for another process's pipe gets `HttpError::Connect`, and the server
      reads nothing. One made for the server's own process, and one for the same user, are
      answered.
- [ ] A pipe that stays busy past the connect limit is `HttpError::Timeout`; one that is not
      there is `HttpError::Connect`.
- [ ] The core's integration tests that go over the local endpoint do so over the pipe on
      Windows, against the real server.
- [ ] No test is removed from Linux, and `ReqwestHttpClient` passes the same tests as before.
- [ ] The Android library and `hoard-gnome` are built without the new feature: `cargo tree`
      for each shows no new crate.

## Out of scope

| Left alone | Where it goes |
|---|---|
| The supervisor that holds the server's process handle, and making a new client when the server is started again | The first app slices (`hoard-windows`) |
| Exporting the client through the bindings | `spike-windows-bindings` |
| `hoard-dev` on Windows | Not built there, by windows.md |
| More than one waiting instance of the pipe | See the decision below |
| #232 (idle pooled connections of the TCP client), #363, #203 | The core's backlog |

## Plan

### 1. The body, shared

`crates/hoard-core/src/http/body.rs`: today's `ReqwestBody`, `Read` and `DropIfReleased`,
moved out of `reqwest_client.rs` and made generic over what gives the next chunk:

```rust
pub(super) trait Chunks: Send + 'static {
    /// `None` at the end.
    fn next(&mut self) -> impl Future<Output = Result<Option<Vec<u8>>, HttpError>> + Send;
}
pub(super) struct StreamedBody<C>;              // ResponseBody
impl<C: Chunks> StreamedBody<C> { pub(super) fn new(chunks: C, idle: Duration) -> Self; }
```

`timed_out` and `chain` move with it. Behaviour does not change; `reqwest_release.rs` and
the contract suite prove it. Built when either client's feature is on.

### 2. `LocalHttpClient`

`crates/hoard-core/src/http/local_client.rs`, behind a new feature `local-pipe`: `dep:hyper`
(`client`, `http1`), `dep:hyper-util` (`client-legacy`, `http1`, `tokio`),
`dep:http-body-util`, `dep:tower-service` if the connector's trait is not re-exported (it is
in `Cargo.lock`; say so in the report), and `hoard-pipe` under `cfg(windows)`. At the
versions `hoard-server` uses. The crate's own tests turn the feature on.

```rust
pub struct LocalHttpClient<C>;                  // over hyper-util's legacy Client<C, Full<Bytes>>
#[cfg(windows)]
impl LocalHttpClient<Pipe> {
    pub fn named_pipe(name: impl Into<OsString>, server: PipeServer) -> Self;
}
```

- `Pipe` is a `Service<Uri>` that calls `hoard_pipe::open(name, server, CONNECT_TIMEOUT)` for
  every connection, whatever the URI, and gives a stream implementing hyper-util's
  `Connection`. `PipeServer` is held in an `Arc`. `hoard_pipe::PipeServer` is re-exported
  from `http`.
- `send` and `open` follow `ReqwestHttpClient`'s, limits applied with tokio's timers. No
  redirects, and no retry but hyper-util's own of a request it never wrote.
  `pool_idle_timeout` is 20 seconds with a `TokioTimer`, under the server's 30.
- Errors, in one function: a URL that does not parse, or is not an absolute `http` one, or a
  bad header, `Unexpected`; a connect that failed because the pipe stayed busy
  (`ERROR_PIPE_BUSY` in the error's sources), `Timeout`; any other failed connect, a refused
  check included, `Connect`; anything after that, `ConnectionLost`.
- A response dropped before its end closes its connection, as reqwest's does: hyper's
  `Incoming` does this. The contract's cases of release and cancel are the proof.

### 3. The contract suite over it

- `http/testing/server.rs`: a scripted connection holds a boxed stream in place of a
  `TcpStream`. On Windows `ScriptedServer` also listens on
  `\\.\pipe\hoard-scripted-<process id>-<port>` with `hoard_pipe::Listener`, and plays the
  same scripts there. `drop_connection` drops the stream, as now.
- `http/testing/local.rs`, for tests: `pub fn local_over_tcp() -> Arc<dyn HttpClient>`, over
  hyper-util's `HttpConnector` with `CONNECT_TIMEOUT`; and, on Windows,
  `pub fn local_over_pipe() -> Arc<dyn HttpClient>`, whose connector takes the port from
  the URI and opens that server's pipe with `PipeServer::SameUser`. Everything past the
  pipe's name is `LocalHttpClient`'s own code.
- `tests/http_contract.rs` gains the modules `local_tcp` and, `cfg(windows)`, `local_pipe`,
  which leaves out the one case with its reason. `every_case_has_a_test` still holds.

The bindings' surface does not change: neither function is exported, and the Kotlin tests
build without `local-pipe`.

### 4. The core's tests on Windows

- `tests/support/mod.rs` gains `local(endpoint: &Path) -> Arc<dyn HttpClient>`:
  `ReqwestHttpClient::unix_socket` on Unix, `LocalHttpClient::named_pipe` with `SameUser` on
  Windows. It replaces the direct uses in `support`, `uploads`, `api_client`, `query`,
  `upload_queue`, `sharing` and `libraries`.
- `tests/local_pipe.rs`, `cfg(windows)`: the acceptance checks of whose pipe it is, of a busy
  one and of one that is not there. The busy one runs on the paused clock.
- `reqwest_release.rs`'s dropped-read case runs for `local_over_tcp()` as well, and over the
  pipe on Windows. Its Unix socket test stays `cfg(unix)`.
- `upload_queue/walk.rs`: the symlink tests use `symlink_dir` and `symlink_file` on Windows,
  and as now show nothing where the system refuses to make one.
- What else fails on Windows is fixed in the test when the test assumed Unix, and in the core
  when the core did; each is named in the report. `cfg(unix)` only for what is Unix's own,
  with its reason.

### 5. CI and documents

- `ci.yml`: `-p hoard-core` in the `windows` job's clippy and tests. `changed-areas.sh`:
  `crates/hoard-core/*` and `strings/*` in its `windows` list.
- windows.md, core.md (Implementations; the contract suite, with the pipe and the case left
  out), tooling.md, dependencies.md brought to what was built.

## Working on Windows code

As in the slice before: the implementer may push to `track/server-on-windows`, and only
there, and read the `windows` job itself. Before a push it may type-check one crate for
`x86_64-pc-windows-gnu`, which the dev container has.

## Decisions made here

- The core's own connector, on hyper 1.13.1, hyper-util 0.1.22 and http-body-util 0.1.5
  (owner, 2026-12-28;
  [decision 0124](../decisions/0124-a-client-checks-whose-pipe-it-reached.md),
  dependencies.md).
- One instance of the pipe goes on waiting at a time, and `spike-windows-grid` measures what
  that costs a real grid (owner, 2026-12-28, over several waiting now; windows.md,
  ROADMAP.md).

## State

Approved by the owner, 2026-12-28. Every step is built, the documents included.

- CI run 52359030639, on the commit before the fix below: every test of `hoard-core` passed
  on Windows, in both the contract suite's new modules too, but the one it was pushed to see
  fail.
- `cancel` in `hoard-pipe` is not in the plan. Dropping mio's pipe cancels a read and not a
  write (its source, 1.2.5), so a request given up on while it was written kept its
  connection for as long as the server read nothing: the last test of `tests/local_pipe.rs`
  waited its 60 seconds in that run. The core's connection now cancels what is in progress
  when it is dropped.

Checked by the orchestrator, 2026-12-28 (`finish-slice`): CI's run 52363605887 on 7e143689
passed every job, its `windows` job 1,952 tests, with 37 contract cases over TCP and 36 over
the pipe. Scope and design files hold. `cancel` is kept: without it a check of the contract
(a cancel closes the connection) does not hold over a pipe.

Independent review done (extra-large model, one pass): three findings, all low.

- To an issue: a pipe takes a write whole, so hyper may put a connection back in its pool
  while a body answered early is still in flight on it.
- Dropped: the abort test is backed by the contract's cancel cases, as the review says; a
  raw space in a URL is `Unexpected` where reqwest encodes it, which no caller sends; the
  name of `reqwest_release.rs`.

For "Not verified": the fixes below are not reviewed again; another Windows user's pipe;
Windows 11; a server restarted under a supervisor; many connections at once; whether the
symlink tests made links on the runner.

## Next step

The implementer fixes these, in `tests/local_pipe.rs` and one comment, commits and does not
push: the orchestrator merges `main` and pushes once.

1. `the_pipe_of_another_process_is_connect_and_is_sent_nothing`: accept while the client asks
   (`tokio::join!`), so that the server's end is connected while the client lives and would
   read what it sent.
2. Bound the waits that have none with `HANG`: `listener.accept()` there, the server's half
   of `is_answered`, and `next_head` in the last test.
3. `hoard_pipe::cancel`'s comment: mio 1.2.5 asserts in debug builds that a write which failed
   moved no bytes (`write_done`), which a cancelled one satisfied in CI; a mio upgrade is
   checked against it. Its last sentence, on when it fails, is corrected: mio keeps a read in
   progress, so there is nearly always something to cancel, and a failure changes nothing.
