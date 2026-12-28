# Slice: core-on-windows

> **Draft, 2026-12-28. Not approved.** Cut from the first draft of `server-on-windows` when
> the owner chose two slices. `start-slice` plans it after `server-on-windows` is closed,
> against what that slice built.

- Track: server-on-windows, milestone M3
- Design areas: [windows.md](../design/windows.md) (The local pipe),
  [core.md](../design/core.md) (Implementations), [tooling.md](../design/tooling.md)
- Issues taken: none
- Model: large (proposed)

## Goal

`hoard-core` reaches a server over its pipe, checks whose it is before it sends anything,
and passes its tests on Windows in CI.

## Acceptance checks

- [ ] The `windows` job runs clippy and the tests of `hoard-core` too, and runs when
      `hoard-core` or `strings/` changes.
- [ ] The HTTP contract suite passes against `LocalHttpClient`, on Linux and on Windows.

## Out of scope

- #232 (idle pooled connections of the TCP client): the core's backlog.

## Plan

### 1. The core's client

`crates/hoard-core/src/http/local_client.rs`, behind a new feature `local-pipe`
(`dep:hyper`, `dep:hyper-util`, `dep:http-body-util`, and `hoard-pipe` on Windows), which
the crate's own tests turn on.

```rust
pub struct LocalHttpClient<C>;                  // over hyper-util's legacy Client<C, _>
impl LocalHttpClient<Pipe> {                    // cfg(windows)
    pub fn named_pipe(name: impl Into<OsString>, server: PipeServer) -> Self;
}
```

It is generic over its connector so that **the contract suite runs it on Linux**, over
hyper-util's `HttpConnector`: everything but the pipe itself is proved before a Windows
run. Its `Pipe` connector calls `hoard_pipe::open` for every connection, with
`CONNECT_TIMEOUT`. Limits, error classes and release behave as `ReqwestHttpClient`'s; the
body's reading and releasing (`ReqwestBody`, `DropIfReleased`) move to a shared module,
generic over what gives the next chunk, rather than being written twice. No redirects, no
retries beyond hyper-util's own, `pool_idle_timeout` 20 seconds, under the server's 30.

`ReqwestHttpClient` keeps `new()` for libraries over TCP, and `unix_socket`.

### 2. The core's tests on Windows

A `local(socket: &Path) -> Arc<dyn HttpClient>` in `tests/support/mod.rs` stands in for
the direct uses of `unix_socket` (`support`, `uploads`, `api_client`, `query`,
`upload_queue`, `sharing`, `libraries`). `upload_queue/walk.rs`'s symlink tests get
`symlink_dir` and `symlink_file`. `reqwest_release.rs`'s socket test gets a pipe
counterpart.

### To settle when this is planned

From the review of `server-on-windows` (2026-12-28): one instance waits at a time and
`hoard_pipe::open` tries a busy pipe again every 10 ms, so N connections opened at once take
about N x 10 ms. A grid's thumbnails open several. Decide whether more instances wait, or the
first tries come sooner.

## Decisions made here

The core's own connector, on hyper 1.13.1, hyper-util 0.1.22 and http-body-util 0.1.5
(owner, 2026-12-28; windows.md, dependencies.md).

## State

Draft.

## Next step

Close `server-on-windows`, then plan this slice with `start-slice`.
