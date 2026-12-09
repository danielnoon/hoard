# Slice: core-events

- Track: core-client, milestone M1
- Design areas: [core.md](../design/core.md) (consumption of the event stream, the
  HTTP contract's streams, listeners), [server.md](../design/server.md#events),
  [dependencies.md](../design/dependencies.md#core)
- Model: medium. The hardest decision left to the implementer is the reconnect loop's
  handling of cancellation and the body's release, which core.md's contract and this
  plan fix; the parser and the backoff are specified here.

## Goal

The core holds one event stream per library: it parses the server-sent events, resumes
with `Last-Event-ID` after any drop, reconnects with backoff, and hands every subscriber
the events and the connection's state, and `hoard-dev events` shows them.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step included.
- [x] Parser unit tests: every test input is also fed split at every byte boundary and
  gives the same events; LF, CRLF and CR line ends; a leading BOM; comment lines (the
  keep-alive) give nothing; several `data:` lines join with `\n`; a field with no
  colon, and `data:x` with no space; `event:` and `retry:` lines ignored; an `id:`
  holding NUL ignored; a block with no `data` dispatches nothing but keeps its `id`;
  a final block not ended by a blank line is not dispatched.
- [x] Against scripted servers (`MemoryHttpClient` or `ScriptedServer` with
  `ReqwestHttpClient`, whichever the case needs), each shown by a test:
  - the stream's first request carries no `Last-Event-ID`; after the body ends, and
    after it is lost, the next request carries the ID of the last event received,
    and the subscriber sees `Retrying` then `Connected`;
  - a 401, a 403 and a 404 end the stream: `Ended` with `ClientError::Refused` and its
    code, and no further request is made;
  - a 500, a refused connection, a 200 that is not `text/event-stream`, and a body
    silent past the idle limit each give `Retrying` and a new attempt;
  - the waits between attempts follow the backoff (scaled down through
    `EventSettings`): first, doubled, capped, each within ±20 %, and back to the first
    once a stream opens;
  - a `data` that is not a `ServerEvent` is skipped and its `id` still counts for
    resuming;
  - a subscriber that falls behind receives `ServerEvent::Reset` in place of what it
    missed, then live events;
  - dropping the `EventStream` releases the body: the server sees the connection close
    within two seconds, and the task ends.
- [x] Against a real `hoard-server` (`tests/events.rs`): a paired device's stream
  receives `ItemsChanged` naming the item, its places and the device after
  `change_item`; revoking that device ends the stream with `Ended` carrying
  `Refused { code: Unauthenticated, .. }`.
- [x] `operations_cover_the_api.rs` passes with `events` moved from `NOT_HERE` to
  `OPERATIONS`.
- [x] Observed by the orchestrator in the build container: `hoard-dev --server <at>
  events` prints `Connected`, then one line per event while `item-change` runs from
  another shell, then `Retrying` when the server stops and `Connected` with the events
  resumed when it starts again on the same library.

## Out of scope

- Exporting events or the connection's state to Kotlin, and what a throwing Kotlin
  listener does to the core's task: `vm-libraries`, the first view-model with a
  listener (owner, 2026-12-09).
- Turning events into view-model state (which grid may have changed, an item updated
  in place): the view-model slices (`vm-shell`, `vm-library`, `vm-item`).
- Keeping the last event ID across runs of the app: a stream opened fresh starts live,
  and what is shown is fetched then anyway.
- Telling the stream that the network came back, to retry sooner than the backoff:
  an issue, if a platform wants it.

## Plan

Patterns: `crates/hoard-core/src/api/` for the client calls and `ClientError`;
`crates/hoard-core/src/runtime.rs` for tasks; `http::Body` for reading a streamed body;
`crates/hoard-core/tests/api_client.rs` for a real server.

1. **`ApiClient::events(&self, last_event_id: Option<&str>) -> Result<http::Body,
   ClientError>`** in `api/calls.rs`: `GET /api/events` with `accept:
   text/event-stream` and `last-event-id` when given, through `HttpClient::open` with
   `StreamTimeouts { head: EVENTS_HEAD_TIMEOUT, idle: EVENTS_IDLE_TIMEOUT }` (10 s and
   45 s, `pub const`s in `events`). A success whose `content-type` is not
   `text/event-stream` (parameters allowed) is `Protocol`, the body released. Any other
   status reads the body (at most 64 KiB) for its `ApiError`, releases it, and is
   `Refused` as other calls are. Move `events` into `OPERATIONS`.

2. **`hoard_core::events::parser`**: `pub struct SseParser` with `pub fn push(&mut self,
   chunk: &[u8]) -> Vec<SseEvent>`, and `pub struct SseEvent { pub id: Option<String>,
   pub data: String }`. Follows the HTML server-sent events parsing rules for the fields
   Hoard uses: lines end at CRLF, LF or CR (a CR at the end of a chunk waits for the
   next chunk to tell CRLF from CR); bytes are buffered until a line ends, so a UTF-8
   sequence split across chunks is whole before decoding (invalid UTF-8 is replaced,
   as the spec does); one leading BOM is dropped; a line starting `:` is a comment; a
   field's value has one leading space removed; `id` sets the last event ID unless it
   holds NUL, and is reported on the dispatched event; `data` lines append with `\n`;
   a blank line dispatches when there is data. `id` of a block with no data is still
   remembered (`pub fn last_id(&self) -> Option<&str>`).

3. **`hoard_core::events`** (`src/events/mod.rs`):
   ```rust
   pub struct EventSettings { pub first_wait: Duration, pub longest_wait: Duration }
   // Default: 1 s and 30 s.
   pub enum Connection {
       Connecting,
       Connected,
       Retrying { error: ClientError, next_attempt_in: Duration },
       Ended { error: ClientError },
   }
   pub enum Update { Event(hoard_api::ServerEvent), Connection(Connection) }
   pub struct EventStream { .. }   // one per library
   impl EventStream {
       pub fn start(core: &Core, client: ApiClient) -> EventStream;
       pub fn start_with(core: &Core, client: ApiClient, settings: EventSettings) -> EventStream;
       pub fn connection(&self) -> Connection;    // the latest
       pub fn subscribe(&self) -> Subscription;
   }
   pub struct Subscription { .. }
   impl Subscription {
       /// The next update; the first is the connection's state when subscribing.
       /// `None` once the stream has ended and every update was read.
       pub async fn next(&mut self) -> Option<Update>;
   }
   ```
   - The task runs on the core's runtime through a new `Core::spawn(work) -> Task`
     (`runtime.rs`), a handle that aborts the task when dropped; `EventStream` holds
     it, so dropping the stream stops the task, and the `Body` wrapper releases the
     body when the aborted future drops it.
   - Updates go out on a `tokio::sync::broadcast` channel of 256. A subscriber whose
     receiver reports `Lagged` gets `Update::Event(ServerEvent::Reset)` and goes on.
   - The loop: `Connecting`; open with the last ID seen; on success `Connected` and the
     wait goes back to `first_wait`; each chunk goes through the parser; each event's
     `id` becomes the last ID seen; its `data` decoded as `ServerEvent` is sent, one
     that does not decode is skipped. When the body ends (`None`: "the server ended the
     stream", as `HttpError::ConnectionLost`) or fails, or the open fails with a
     transport error, `Protocol` or a status of 500 and up, send
     `Retrying { error, next_attempt_in }`, sleep, try again, doubling the wait up to
     `longest_wait`. A status from 400 to 499 sends `Ended { error }` and the task ends.
   - Jitter: each wait is multiplied by a factor in [0.8, 1.2], taken from
     `std::hash::RandomState` hashing a counter (no new dependency).
   - `ClientError` becomes `Clone` if it is not.

4. **`hoard-dev events`**: starts an `EventStream` for the chosen library (`--socket`
   or `--server`) and prints each update as one JSON line until interrupted or the
   stream ends (exit 1 after `Ended`). Events print their `ServerEvent` JSON;
   connection states print `{"connection": "connected"}`, `{"connection":
   "retrying", "error": "<Display>", "next_attempt_in_ms": n}` and so on. An event
   this build reads as `Unknown` prints `{"type": "unknown"}`.

5. **Tests** as the acceptance checks list: parser unit tests in `events/parser.rs`;
   reconnect tests in `events/tests.rs` or `tests/events_scripted.rs`; the real-server
   test in `tests/events.rs`, sharing the scratch-library start with `api_client.rs`
   through a `tests/support` module if that is simpler than repeating it.

6. **Documents**: core.md's "Listeners" section describes the Rust subscription that
   exists now, keeps the Kotlin sketch as the shape `vm-libraries` will export, and
   the "Not settled" bullets move to `vm-libraries`; core.md's contract paragraph on
   `idle` names 45 s; server.md's Events section names `hoard_core::events` as the
   reader; dependencies.md's "Event-stream parsing" row says it is built, own, in
   `hoard_core::events::parser`; the design README's open-questions row for a throwing
   listener names `vm-libraries`.

## Decisions made here

By the owner, 2026-12-09, through the question tool, each the recommended option:

- Reconnect with backoff from 1 s doubling to 30 s, ±20 % jitter, back to 1 s once a
  stream opens; give up only on a 4xx; head limit 10 s, idle limit 45 s (core.md).
- The stream reports the connection's state (connecting, connected, retrying with the
  reason and the wait, ended) beside the events; the shell's "connection" fact reads it
  (core.md; interaction.md's shell section).
- Rust-only: view-models consume the stream; Kotlin sees it through them, and the
  throwing-listener question moves to `vm-libraries` (core.md, design README).

## State

Approved by the owner, 2026-12-09. Built, 2026-12-09: parser, `ApiClient::events`,
`hoard_core::events`, `Core::spawn`, `hoard-dev events`, the tests and the design files.

finish-slice, 2026-12-09:
1. Acceptance checks: all ticked. The orchestrator's `cargo xtask check` passed every
   step, android included. The `hoard-dev events` run, in the build container over the
   local socket of `hoard-server serve --local-only` on a scratch library with one item
   inserted into its database by hand (nothing on main makes items yet): `connecting`,
   `connected`; `items_changed` (places all, inbox; device 1) after `item-change
   --inbox false`; the server stopped: `retrying` "the server ended the stream", then
   twice "no connection" with waits of 966, 1754 and 4468 ms; restarted: `connected`,
   `reset` (the last ID was the old start's), then `items_changed` (all, trash) after
   `item-change --trashed true`.
2. Check command: passed.
3. Scope: every changed file is named by the plan. Departures accepted: tokio `sync`
   unconditional (broadcast needs it); a fake platform client in the reconnect tests,
   since `ScriptedServer` replays one script per path; the shared real-server start in
   `tests/support`; a lagging subscriber is told of `Ended` before the held updates;
   `SseEvent.id` is the last ID set, as the HTML standard has it.
4. Documentation: core.md, server.md, dependencies.md match the code (one over-long
   line in core.md rewrapped at close).
5. Review (large model) done. Defects, sent to the implementer:
   - D1. The resume ID is taken before its event is received: `SseParser` sets
     `last_id` when it reads an `id:` line, and `read()` copies it after every chunk, so
     a connection lost between an `id:` line and its blank line resumes after an event
     never delivered. Per the HTML standard, `id:` sets an ID buffer and the last event
     ID becomes the buffer at each blank line (dispatch or not); `last_id()` reports
     only that. Fix the test that asserts `Some("2")` for an undispatched block, and add
     a stream test: a chunk ending mid-event, then a loss, resumes from the previous ID.
   - D2. An empty `id:` must clear the resume ID, so the next reconnect sends no
     `Last-Event-ID`; today `read()` copies only `Some`. Test it.
   - D3. A `Subscription` never ends after its `EventStream` is dropped, the core stops
     or the task panics: `Shared` owns the broadcast `Sender` and every subscription
     holds `Arc<Shared>`. Make the sender live only as long as the stream's task, so
     `next()` returns `None` once the stream is dropped or its task has ended (after
     any `Ended` it sent). Test: subscribe, drop the stream, `next()` gives `None`
     within a second (after the first update).
   - D4. A subscriber that lags can keep a stale connection state: after `Reset` it
     must also receive the latest connection state (`shared.latest()`), whatever it is,
     before what is still held; `Ended` stays as now. Change the lag test to show it.
   - D5. core.md, Listeners: say what a lagging subscriber receives (Reset, the latest
     connection state, then the updates still held, or `Ended` and `None` if the stream
     ended) and that `next()` gives `None` once the stream is dropped or its task ends.
   - D6. Remove `Task::is_finished`; nothing uses it and the plan does not name it.
   - D7. The lag test also shows an update sent after the `Reset` reaching the
     subscriber ("then live events").
   Hardening filed as an issue: see the close-out commit.

Not verified: the 45-second idle limit over a real wait (tests inject the timeout).

## Next step

Implementer: D1 to D7 fixed, 2026-12-09, with their tests; `cargo xtask check` passes.
The orchestrator closes the slice.
