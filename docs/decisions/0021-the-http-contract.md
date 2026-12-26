# 0021: The HTTP trait's contract, and a suite any implementation can run

- Date: 2026-12-08
- Status: Accepted; one exception to sending once is added by 0104

## Context

[Decision 0005](0005-platform-http-behind-a-trait.md) put the core's HTTP behind a trait
each platform implements, reqwest on the desktop and OkHttp on Android, and required the
trait's contract to be explicit about timeouts, redirects and retries, and covered by a
shared test suite both implementations pass. [Decision 0012](0012-streamed-responses-are-pulled.md)
made a streamed response a body the core pulls. The `spike-android-bindings` spike left
the contract open: it ran OkHttp's defaults, its request had no time limit, and a stream
that ended any way but by cancelling was never observed (issue #15).

The two clients' defaults differ on every point: reqwest follows up to 10 redirects and
OkHttp up to 20, OkHttp retries failed connections and can send a request twice, OkHttp
ends a quiet stream after a 10-second read timeout, and both report a lost connection
in their own way.

## Decision

The owner settled each point on 2026-12-08, choosing the recommended option each time:

- **Time limits are the core's, per call.** `send` takes one limit for the whole
  exchange, body included. `open` takes a limit for the head and an idle limit between
  chunks, which is always given. Connecting is limited to 10 seconds. Over a fixed set
  of numbers in the contract, and over letting a stream wait without limit.
- **Redirects are never followed**; a 3xx is a response. Over following them within the
  same origin, and over each platform's default.
- **A request is sent at most once** by the platform, except one it knows was never
  written; every retry is the core's. Over retrying GET and HEAD once, and over each
  platform's default.
- **A lost connection is a new error, `ConnectionLost`**, distinct from `Connect`,
  which now means nothing reached the server. A body ends with `None` only when the
  server completed it. Over widening `Connect`, and over leaving it in `Unexpected`.
- **Cancelling** is dropping `send` or `open` at any stage, or releasing a body;
  `release` never blocks and ends a waiting read with `Cancelled`. A read the core drops
  part-way leaves the body unusable. Over requiring that a dropped read lose nothing.
- **The suite is written once, in Rust**, and exported through the bindings behind a
  cargo feature with its scripted server inside the library, so a Kotlin test runs the
  same cases against OkHttp across the real binding layer. Over a server program with
  cases as data and a runner per language, and over rewriting the cases in Kotlin.

The contract is written in [core.md](../design/core.md#the-contract).

## Consequences

- No platform default decides behaviour: the core passes every limit, and both
  platforms turn off redirects and retries. The event-stream slice picks the idle limit
  its keep-alives must beat.
- The core can tell a request that never left (`Connect`) from one the server may have
  acted on (`ConnectionLost`), which its retry and reconnect rules need.
- The OkHttp implementation has to know whether a failure came before or after the
  connection was made, which an `IOException` does not say
  ([android.md](../design/android.md#the-http-trait-in-kotlin)).
- The suite ships inside `hoard-core` behind a feature the app never enables; its
  scripted server and in-memory client also serve the core's own tests.
- A case cannot provoke a connect that times out on loopback, so that point of the
  contract is untested.
