# Slice: core-http-trait

- Milestone: M1
- Design areas: [core.md](../design/core.md) (the HTTP trait, "Not settled by the
  spike"), [android.md](../design/android.md#the-http-trait-in-kotlin),
  [dependencies.md](../design/dependencies.md)
- Model: large; the hardest decision is the contract itself: what a stream's end, a
  lost connection and a cancellation mean on two platforms, and a suite that can tell.
  Run on: Fable 5.2 (plan and contract); Opus 5.5 (implementation, owner's choice at
  approval)

## Goal

`hoard-core` defines the HTTP trait with a written contract, an in-memory client and a
reqwest client implement it, and one suite of contract cases, which a Kotlin test can
run against its own client through the bindings, passes on both.

## Acceptance checks

- [ ] `cargo test -p hoard-core` runs every contract case against the in-memory client
  and against the reqwest client, one test per client and case, each entering through
  the function the bindings export, and all pass.
- [ ] The suite has at least one case for each point of the contract: a status is a
  response; method, headers and body arrive as given; a compressed response is handed
  over decoded; redirects are not followed; a request is sent once; the three time
  limits; `open` returns at the head; chunks arrive as sent and are never empty; a clean
  end; a stream and a `send` cut short; cancelling `send` while waiting and while the
  body arrives; cancelling `open`; `release` idle, during a read, and twice; a refused
  connection; a name that does not resolve; a malformed request.
- [ ] Tests show the suite fails a client that breaks the contract: one that follows
  redirects, one that reports a lost connection as a clean end, one whose `release`
  does nothing.
- [ ] Unit tests show the core's body wrapper releases on drop, releases after a
  dropped read, and reads nothing after the end or an error.
- [ ] `cargo tree -p hoard-core -e normal --target aarch64-linux-android` names neither
  reqwest nor tokio.
- [ ] Kotlin bindings generated from a host build with the `http-testing` feature
  contain `httpContractCases` and `runHttpContractCase` (observed with
  `hoard-uniffi-bindgen`).
- [ ] `cargo xtask check` passes, its `android` step included: the trait is in the
  Android library and the generated Kotlin compiles.
- [ ] `core.md` states the contract and how the suite is driven from Kotlin;
  `android.md`, `dependencies.md`, the open-questions table and a decision record agree
  with it.
- [ ] An issue exists for the desktop client's TLS library.

## Out of scope

- The Kotlin implementation over OkHttp, and running the suite from Kotlin:
  `android-http-client`. No Kotlin is written here.
- The API client, the `Core` object, its runtime and the `run` wrapper, the retry and
  reconnect rules the core applies, and the numbers it passes as time limits:
  `core-api-client`, `core-events`, `core-uploads`.
- Parsing the event stream: `core-events`.
- HTTPS on the desktop (owner's choice, below): the first slice that needs it.
- Reaching the bundled server's local socket from the desktop client: `server-skeleton`
  fixes the socket, `core-api-client` connects to it.
- Proxies and HTTP/2: the suite runs over plain HTTP/1.1.
- What a panicking core task or a throwing listener becomes: `core-api-client`,
  `core-events`.

## Plan

The shape, in `hoard-core`:

```rust
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait HttpClient: Send + Sync {
    async fn send(&self, request: HttpRequest, timeout: Duration)
        -> Result<HttpResponse, HttpError>;
    async fn open(&self, request: HttpRequest, timeouts: StreamTimeouts)
        -> Result<OpenResponse, HttpError>;
}
// HttpRequest { method: HttpMethod, url, headers: Vec<HttpHeader>, body: Vec<u8> }
// StreamTimeouts { head: Duration, idle: Duration }
// HttpError gains ConnectionLost { detail }.
```

| Module | Holds | Compiled |
|---|---|---|
| `http` | The trait, its records, `HttpError`, and `Body`, the core's wrapper that releases | Always |
| `http::reqwest_client` | `ReqwestHttpClient` | Feature `reqwest` |
| `http::testing` | Scripts and the log of what the server saw; `MemoryHttpClient`; the scripted server on loopback; the contract cases; the two exported functions | Feature `http-testing` |

A script is data: wait, send the head, send a chunk, finish, drop the connection, hang.
The scripted server plays a script over a socket and the in-memory client plays the
same script without one, so one set of cases serves both. Both record each request and
whether the client went away. `hoard-core` enables both features for its own tests.

1. Prove the build shape with empty modules: the two features, `hoard-core` enabling
   them for its own tests, an export behind a feature, and the Android build unchanged.
2. Write the trait, the records and the error, with no behaviour.
3. Write scripts, the log, the scripted server and every contract case, run through the
   exported functions against a client that implements nothing: all red.
4. Write `MemoryHttpClient` until its cases pass.
5. Write `ReqwestHttpClient` (no redirects, no retries, limits from the call) until its
   cases pass.
6. Write `Body`, test-first.
7. Write the three contract-breaking clients and the tests that the suite fails them.
8. Generate Kotlin from a host build with `http-testing` and check the two functions.
9. Documents: the contract and the suite in `core.md`; `android.md`; `dependencies.md`
   and `deny.toml` if needed; the open-questions table; a decision record; the TLS issue.
10. Independent review of the diff by a subagent on Fable; apply what holds.
11. `finish-slice`.

Decided here without a question, for the owner to overrule with the plan:

- A method is an enum (GET, HEAD, POST, PUT, PATCH, DELETE). Headers are a list of name
  and value, so repeats survive; response names arrive lower-cased.
- An empty `body` means no body.
- Content encoding is the platform's business: it may ask for a compressed response and
  then hands over decoded bytes (OkHttp does this by itself).
- A chunk is never empty.
- A failed TLS handshake is `Connect`. A request the platform cannot form (a URL that
  does not parse) is `Unexpected`.
- A connect that times out is `Timeout`. Not in the suite: nothing on loopback
  provokes it reliably.

## Decisions made here

Owner's answers, 2026-12-08. Each is written into `core.md` by step 9.

- **Timeouts:** the core sets them per call. `send` takes one limit for the whole
  exchange, body included. `open` takes a limit for the head and an idle limit between
  chunks, which is always given. Connecting is limited to 10 s by the contract.
- **Redirects:** never followed; a 3xx is a response.
- **Retries:** the platform sends a request at most once, except one it knows was never
  written; the core owns retries.
- **A lost connection:** a new `HttpError::ConnectionLost`. `next_chunk` returns `None`
  only when the server completed the body; `send` never returns a shortened body.
- **Cancellation:** dropping `send` or `open` at any stage abandons the exchange and
  closes the connection; `release` never blocks, may repeat, and ends a waiting read
  with `Cancelled`; a dropped `next_chunk` loses the body and the core's wrapper
  releases it.
- **The suite from outside Rust:** cases in Rust, exported through UniFFI behind a cargo
  feature, with the scripted server inside the library.
- **Dependencies:** reqwest 0.13.5 with default features off; no TLS library yet, an
  issue is filed; tokio 1.54.1, optional for now; async-trait 0.1.92.

## State

Steps 1 to 9 done (2026-12-08). Both clients pass all 33 cases (eight runs in a row
without a failure); five contract-breaking clients fail the case that covers them, for
that reason; `Body` is tested; Kotlin generated from a host build with `http-testing`
has `httpContractCases` and a suspend `runHttpContractCase`; `cargo xtask check` passes,
`android` included. Documents written: the contract and the suite in `core.md`,
`android.md`, `dependencies.md`, decision 0021 (0020 was taken by `dependabot`), the
open-questions table, the roadmap tick. TLS is issue #31.

Found while working: in UniFFI 0.33.0 `foreign` admits only foreign implementations;
both directions are `rust, foreign` (`with_foreign` is deprecated). reqwest's
`HeaderMap` groups values by name, so the contract keeps only the order of a repeated
name's values. The desktop reaches its bundled server over a local socket, which
reqwest 0.13.5 can do (`ClientBuilder::unix_socket`); left to `core-api-client`.

## Next step

Merge `origin/main`, then the independent review (step 10) and `finish-slice`.
