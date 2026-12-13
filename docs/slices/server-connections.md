# Slice: server-connections

- Track: backlog-events, milestone M2
- Design areas: [server.md](../design/server.md) (Listening, Events, Errors, Command
  line), [dependencies.md](../design/dependencies.md) (the HTTP row's features)
- Issues taken: #52, #53, #54, #59, #60, #66
- Model: large. The hardest decision left to the implementer is the connection
  lifecycle: the race between a handler marking its connection as carrying an event
  stream and the listener's stop sweeping its connections, and ending connections
  from outside the tasks that serve them without losing a drain.

## Goal

Both listeners bound slow and idle clients, cap their open connections, and end every
connection still open at the drain deadline; a listener that closes, or a server that
stops, ends the event streams it serves at once, even one whose client has stopped
reading.

## Acceptance checks

Each test named here is new unless it says otherwise, and runs on tokio's paused clock
wherever a time limit is involved (`docs/design/tooling.md`, "Tests and time"); no test
sleeps a fixed time.

- [x] **Head timeout (#52).** On both listeners, a connection that has sent part of a
  request head is closed by the server 30 s (`connections::HEADER_READ_TIMEOUT`) after
  the head began, and a keep-alive connection idle for 30 s after a response is closed
  too. Tests: `a_slow_request_head_is_closed_after_the_timeout` and
  `an_idle_keep_alive_connection_is_closed_after_the_timeout`, each over TCP and over
  the socket, measuring elapsed paused time against the limit.
- [x] **An event stream is not a slow client.** An open `GET /api/events` stream lives
  past the head timeout: test `an_event_stream_outlives_the_head_timeout`.
- [x] **Cap (#52).** A listener with 256 (`connections::MAX_CONNECTIONS`) connections
  open accepts no more until one ends; the next is then accepted and served. Test
  `the_cap_holds_the_next_connection_until_one_ends`, with the cap lowered through the
  `Limits` the test passes in.
- [x] **The socket's connections end at the deadline (#53).** A request on the local
  socket still in progress at the drain deadline (a body that never finishes) has its
  connection ended by then: its client reads end-of-stream, and
  `Server::run_draining_for` has returned. The existing
  `a_stalled_request_does_not_hold_shutdown_past_the_deadline`
  (`tests/shutdown.rs`) asserts the connection ends too.
- [x] **The network listener's connections still end at the deadline.** The existing
  `the_deadline_ends_the_connections_of_a_closed_listener` and
  `a_close_whose_caller_is_dropped_still_closes` pass, rewritten to the new module
  where they need to be, with no fixed wait.
- [x] **A closing listener ends its streams (#66).** `PUT /api/sharing {"on": false}`
  with a paired device's event stream open over TCP ends that stream at once: the
  stream's client reads its end, and the paused clock has advanced less than the drain
  deadline. Test `closing_sharing_ends_its_event_streams_at_once`.
- [x] **A stream whose client stopped reading does not hold a stop (#59).** A server
  with an event stream whose client reads nothing, after enough events to fill the
  connection's buffers, stops in less than the drain deadline. Test
  `a_stream_that_is_not_read_does_not_hold_the_stop`, on the socket and over TCP.
- [x] **Stopping is a calm answer (#54).** `PUT /api/sharing {"on": true}` while the
  server is stopping answers 503 with code `stopping`, logged at info level, not
  error. Test on `Sharing` (`open` after `stop` gives `OpenError::Stopping`) and on the
  `From<OpenError> for ApiFailure` mapping.
- [x] **A bind failure names the port (#54).** Every `OpenError` but `Stopping`
  displays the port, `Permission denied` included. Test on `OpenError`'s `Display`.
- [x] **Opening ID (#60).** A stream opened without `Last-Event-ID` begins with an
  event that has an `id:` line and no data: the latest event's ID, or
  `<instance>-0` when there has been none. A reconnect sending that ID gets the events
  published after it and no `reset`. Tests over HTTP: `a_new_stream_opens_with_the_latest_id`
  and `resuming_from_the_opening_id_misses_nothing`; and in `hoard-core`'s parser
  tests, `an_event_with_only_an_id_sets_the_last_id`.
- [x] **Job events the forwarder misses (#60).** When the hub's job forwarder falls
  behind, every stream is sent a `reset`. Test on the hub with a job channel it lags.
- [x] **Tests over HTTP (#60).** A stream more than 1024 events behind gets `reset` and
  then the events after it (`a_lagging_stream_gets_a_reset_then_goes_on`); a
  `Last-Event-ID` ahead of the server gets `reset` first (`an_id_ahead_of_the_server_gets_a_reset`);
  a job's events reach an open stream through a running server
  (`a_jobs_events_reach_the_stream`, with a real job kind such as `thumbnails`).
- [ ] **Issues answered.** #52 and #60 are closed with a comment naming what was built
  and why rate-limiting failed tokens, a limit of one stream per device and wrapping
  events in `Arc` were left out (the owner's answers below). #53, #54, #59 and #66 are
  closed by the slice's commits.
- [x] `docs/design/server.md` describes the listeners, the events and the errors as
  built (the "not yet" sentences about #53, #59 and #66 gone);
  `docs/design/dependencies.md`'s HTTP row lists the hyper and hyper-util features the
  server now uses.
- [ ] `cargo test -p hoard-server`, `cargo test -p hoard-api` and `cargo clippy -p
  hoard-server --all-targets` pass locally; `cargo xtask openapi` has regenerated
  `crates/hoard-api/openapi.json`; CI passes on the slice's last code commit.

## Out of scope

- **Rate-limiting failed tokens** (#52): a token is 256 random bits, so guessing is not
  the risk; the cap bounds what a peer can hold open. Owner's answer, 2026-12-13;
  answered in #52.
- **One event stream per device, a cap on streams** (#60): the connection cap bounds
  streams overall, and the core holds one stream per library. Owner's answer,
  2026-12-13; answered in #60.
- **Each event in an `Arc`** (#60): one clone per stream is cheap at today's event
  rates. Answered in #60.
- **A body sent slowly.** hyper has no body read timeout. A request's body is read only
  after its token is checked, so only a paired device gets that far; the cap bounds it.
  Written into server.md as a known limit, no issue.
- **A cap per peer address**: the owner chose one cap per listener (below).
- **The core's side of anything here.** The core already reconnects on an ended
  stream and keeps an ID-only event's ID; `core-streams` owns the core's stream.

## Plan

The pattern to follow is the network listener's present code (`network.rs`): a
listener type implementing `axum::serve::Listener`, a stop told through a
`tokio::sync::watch`, and test hooks behind `#[cfg(test)]` or `#[doc(hidden)]` that let
a test wait for the server's state instead of sleeping.

1. **Features.** `hoard-server/Cargo.toml`: hyper gains `server`; hyper-util gains
   `server`, `http1` and `service`. These are features of crates already in the tree
   through axum; if `Cargo.lock` gains a package, stop and return the question. Update
   the HTTP row of `docs/design/dependencies.md` (it still says client).

2. **`crates/hoard-server/src/connections.rs`, new: one way to serve a listener.**
   Both listeners use it in place of `axum::serve`, whose connections cannot be given a
   timer or ended from outside.
   ```rust
   pub(crate) const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);
   pub(crate) const MAX_CONNECTIONS: usize = 256;

   #[derive(Clone, Copy, Debug)]
   pub(crate) struct Limits { pub header_read: Duration, pub max_open: usize }
   impl Default for Limits { /* the two constants */ }

   /// Serves `listener` with `router`, every connection as `peer`, until `stop`
   /// completes. Then it stops accepting, asks each open connection to finish (hyper's
   /// graceful shutdown: an idle one closes at once, one mid-request after its
   /// response), ends at once each connection carrying an event stream, and at
   /// `deadline` ends every one still open. Returns when all have ended.
   pub(crate) async fn serve<L>(
       listener: L, router: Router, peer: Peer, limits: Limits,
       stop: impl Future<Output = ()> + Send, deadline: Duration,
   ) where L: axum::serve::Listener, L::Io: Unpin + Send + 'static;
   ```
   - Each connection: `hyper::server::conn::http1::Builder` with
     `.timer(hyper_util::rt::TokioTimer::new())` and
     `.header_read_timeout(limits.header_read)`, keep-alive on, serving
     `TokioIo::new(io)` with a `TowerToHyperService` over the router that inserts
     `axum::extract::ConnectInfo(peer)` and a `ConnectionHandle` (below) into each
     request's extensions, so the existing `Peer` extractor keeps working unchanged.
     The `Connected` impls in `network.rs` and `local_endpoint.rs` go.
   - The cap: a `tokio::sync::Semaphore` of `limits.max_open`; the loop takes an owned
     permit before it accepts, and the connection's task holds it until it ends (the
     owner's choice: stop accepting at the cap).
   - Connections run in a `tokio::task::JoinSet` the loop owns, so ending one is
     aborting its task, which drops its socket. That works for a Unix socket as for TCP
     (#53), and replaces the network listener's second handle on each socket
     (`Connections`, `Leaves`, `Connection` in `network.rs` go).
   - `ConnectionHandle` (`pub(crate)`, `Clone`): one per connection, shared with its
     entry in the loop. `fn carries_stream(&self) -> bool` marks the connection as
     serving an event stream and returns false when the listener is already stopping.
     The race: the handler stores `streaming` then reads `stopping`; the stop stores
     `stopping` then reads each `streaming`, both `SeqCst`, so at least one side sees
     the other: the sweep aborts the connection, or the handler's stream ends at once.
   - The stop's order: tell every connection to shut down gracefully (each
     connection's future is wrapped so a shared `watch` makes it call
     `graceful_shutdown`), abort every connection whose handle carries a stream, then
     wait for the `JoinSet` to drain, racing the deadline (the existing
     `#[allow(clippy::disallowed_methods, reason = "...")]` on the deadline's sleep
     moves here), and abort what is left; log how many were ended, at warn, as today.
   - Test hook: `open: watch::Receiver<usize>` of open connections, which both
     listeners expose to tests as `Sharing::connections` does now; the local socket's
     `accepted()` stays.

3. **The local socket, `lib.rs` `Server::run_draining_for`.** Serve `listener` with
   `connections::serve(listener, router, Peer::Local, Limits::default(), stop,
   deadline)` in a task; `stop` is the same signal that today ends the
   `with_graceful_shutdown` future. The server's own `gave_up` select on the socket
   goes: `connections::serve` returns within the deadline by itself. The jobs, sweeping,
   reconciling and the network listener keep their present stop. `events.stop()` stays
   where it is, for streams served in-process. Add `Server::run_with_limits` (or a
   field set by a `#[doc(hidden)]` setter) so a test can lower `Limits`; `Sharing`
   takes `Limits` in `serve` the same way.

4. **The network listener, `network.rs`.** `serve()` calls `connections::serve` with
   `Peer::Network` and the listener's stop watch; its own select on the deadline and
   `Connections::end_all` go (the deadline is `connections::serve`'s now).
   `NetworkListener` keeps `_closed`, so closing still returns once the listening
   socket is dropped. Closing the listener therefore ends its event streams at once
   (#66) and the rest at the deadline.

5. **`OpenError` (#54).** `OpenError::Stopping` replaces the `io::Error::other("the
   server is stopping")`; `OpenError::Io { port: u16, error: io::Error }` names the
   port in its `Display` ("could not listen on the network on port {port}: {error}").
   `hoard_api::ErrorCode::Stopping` (serialised `stopping`; add it to
   `codes_read_back_as_written`), status 503 in `ApiFailure::status`;
   `From<OpenError> for ApiFailure` logs `Stopping` at info. Regenerate the OpenAPI
   document with `cargo xtask openapi`. The core's sharing view-model reads the new code
   as it reads any it does not name; change it only if its build or tests fail.

6. **The event stream (`api/events.rs`, `events.rs`).**
   - Handler: take `Option<Extension<ConnectionHandle>>`; call `carries_stream()`; when
     it returns false, answer a stream that ends at once. Requests in process (tests
     through `oneshot`) carry no handle and behave as now.
   - Opening ID (#60): `Events::subscribe` also returns the latest event's ID, read
     under the same lock, as `"<instance>-<latest>"` (sequence 0 when nothing has been
     published). With no `Last-Event-ID`, the stream's first item is
     `Event::default().id(that)`, with no data. Check that `Events::after` takes
     sequence 0 on an empty ring (it does today: `0 + 1 < 1` is false) and add a hub
     test for it.
   - Job forwarder lag (#60): on `RecvError::Lagged` in `forward_jobs`, publish a
     `ServerEvent::Reset` to every stream, numbered as any event, and keep the log line.

7. **Tests.** The acceptance checks name them. Over TCP and the socket they use
   `tests/support` as `tests/sharing.rs` and `tests/shutdown.rs` do; the connection
   tests in `connections.rs` drive `serve` directly with an empty or tiny router, as
   `network.rs`'s tests do now. A test that needs the server to have accepted its
   connection waits on the open-connections watch; one that checks a stream ended
   reads to end-of-stream inside a generous `timeout` bound. Each timing test runs with
   `#[tokio::test(start_paused = true)]` and measures `tokio::time::Instant` against
   the limit.

8. **Docs, in the same commits as the code.** `server.md`: Listening (the limits, the
   cap, both listeners' connections ended at the deadline, a closing listener ending
   its streams; remove "not ended this way yet (issue #53)"), Events (the opening ID;
   what ends a stream: its listener closing; replace the #59 sentence; job events the
   forwarder misses bring a `reset`), Errors (the `stopping` row; `port_in_use`'s
   "any other refusal" sentence), Command line if the bind message is quoted there.

## Decisions made here

- A listener at its cap stops accepting until a connection ends (owner's choice,
  2026-12-13, over accepting and closing, and over a cap per address). Written into
  server.md, Listening.
- `PUT /api/sharing` while stopping answers 503 `stopping`, logged at info (owner's
  choice, 2026-12-13, over keeping 500 with a quieter log). Written into server.md,
  Errors.
- A stream opened without `Last-Event-ID` opens with an ID-only event carrying the
  latest ID (owner's choice, 2026-12-13). Written into server.md, Events.
- Rate-limiting failed tokens and one stream per device are left out (owner's choice,
  2026-12-13). Written into server.md, Listening.

## State

Approved by the owner, 2026-12-13.

Implemented, steps 1 to 8 (commit "Serve both listeners' connections with limits and
end them from outside"). Locally: `cargo test -p hoard-server`, `cargo test -p
hoard-api`, `cargo test -p hoard-core` (its tests run a real server) and `cargo clippy
-p hoard-server --all-targets` pass; `cargo xtask openapi` regenerated the document.
Left to the orchestrator: the push and CI, the comments closing #52 and #60, review.

finish-slice (orchestrator, 2026-12-13): step 1, every acceptance check has its named
test in the tree (CI's run is the evidence that they pass); step 3, every changed file
is in the plan; step 4, server.md and dependencies.md read against the code and match.
Pushed 6c0165c; CI running. Review on the extra-large model running. For "Not
verified": a stream ended by a stop or a close is cut without its closing chunk, which
only the GNOME and Android apps against a real server can show.

## Next step

The implementer fixes the review's findings below (review on the extra-large model,
2026-12-13), each with a test where it is code, runs the tests of what changed, and
reports. Departures already accepted by the orchestrator, no change needed: no
`Server::run_with_limits` (the limit tests drive `connections::serve` directly); the
`connections` module and its items `pub` for the integration tests (mark
`ConnectionHandle`, `Limits` and the constants `#[doc(hidden)]` where they are public
only for tests).

1. **Defect: the streaming mark is never cleared.** A stream that ends server-side
   (device revoked, user removed, a failed read) leaves its keep-alive connection marked,
   so an ordinary request later on that connection is cut by the sweep instead of
   drained. Clear the mark when the stream's body is dropped (a guard held by the
   stream's state). Test: a connection whose stream ended, then a request in progress on
   it at the stop, gets its response.
2. **auth.md:172** says rate limits on the two public endpoints are #52, which this
   slice closes: state that they are not rate-limited, since a code is 128 random bits
   and the cap bounds what a peer holds open (owner's choice, 2026-12-13, with
   `server-connections`).
3. **server.md, "A reset's ID"** contradicts the forwarder's reset, which is numbered as
   an event of its own: add the exception.
4. **`a_stream_that_is_not_read_does_not_hold_the_stop` can pass without the sweep over
   TCP** where the kernel's buffer maxima are large. Make the TCP variant's flood
   provably larger than the buffers: set the client socket's receive buffer small
   (`tokio::net::TcpSocket::set_recv_buffer_size`) and size the flood above
   `/proc/sys/net/ipv4/tcp_wmem`'s maximum plus the client's buffer, read in the test.
5. **Missing tests:** the `carries_stream() == false` branch (a stream asked for through
   a listener already stopping answers and ends at once, with no opening ID), and a unit
   test of `ConnectionHandle` with `stopping` set beforehand; a stop on the socket drains
   an ordinary request in progress (it gets its response, then the connection closes); a
   stop while the listener is at its cap returns.
6. **`a_slow_request_head_is_closed_after_the_timeout`** asserts the server sent nothing
   at all (`sent.is_empty()`), as server.md's Errors says "with no response".
7. **The cap test** runs over the socket as well as TCP, as the timeout tests do.
8. **`a_stalled_request_does_not_hold_shutdown_past_the_deadline`**, which this slice
   changed, moves to the paused clock and measures elapsed paused time against its
   deadline.
9. **tooling.md, "Tests and time"**: one sentence that a paused-clock test doing real
   socket I/O holds only while the server's blocking work runs under `spawn_blocking`
   (which holds the clock's auto-advance back), not on a plain thread.
10. **server.md**: a closed listener's draining connections do not count against the
    cap of the listener opened again after it, for at most the drain deadline; a stream
    asked for through a listener already stopping sends nothing, not the opening ID.
