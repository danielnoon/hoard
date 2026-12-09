# Slice: event-stream

- Track: items, milestone M1
- Design areas: [server.md](../design/server.md) (Events, Jobs, HTTP API, command line's
  stopping, where code goes), [auth.md](../design/auth.md) (the boundary, sensitive
  items, devices), [interaction.md](../design/interaction.md#a-library-that-changes)
  (and the `event-stream` row of "What this asks of other slices"),
  [core.md](../design/core.md) (what `core-events` will read: the stream's time limits),
  [dependencies.md](../design/dependencies.md)
- Model: large. The hardest decisions left to the implementer are concurrency ones:
  subscribing and replaying without losing or doubling an event, a subscriber that falls
  behind, re-checking a principal while its stream runs, and ending every stream when
  the server stops. The wire format, the rules and the types are fixed below.

## Goal

Each client can hold one server-sent event stream, `GET /api/events`, carrying job
events and change notices about items, filtered for who holds it, resumable from the
last event seen, and ended when its device is revoked or the server stops.

## Acceptance checks

- [ ] `GET /api/events` (requires `view`) answers `200` with `content-type:
      text/event-stream`; no token is 401 (tests).
- [ ] A `PATCH /api/items/{id}` that changes something sends, to every open stream that
      may see it, one `items_changed` event naming the item, the places it was in before
      or is in after, and the ID of the device that made the change; a PATCH that changes
      nothing sends none (integration test with two devices).
- [ ] A notice about an item that is sensitive both before and after the change reaches
      only streams whose principal sees sensitive items; one about an item marked or
      un-marked sensitive reaches every stream (test).
- [ ] Job events from `Jobs::subscribe` reach every stream as `job` events: the job's
      ID, kind and what happened (unit test on the hub with its own job-event channel;
      no job kind is registered yet).
- [ ] Every event has an SSE `id` of the form `<instance>-<sequence>`. A reconnect with
      `Last-Event-ID` from this server start, within the last 1024 events, receives
      exactly the events after it that it may see, then live ones, with none missing or
      doubled; one from another start, one older than the buffer, or one that does not
      parse, receives `reset` first (tests).
- [ ] A stream that falls more than 1024 events behind receives `reset` and goes on with
      live events (unit test).
- [ ] Revoking the stream's device, or removing its user, ends the stream promptly;
      turning sensitive items on for the device (or an admin's grant changing) applies to
      the next notice (tests through the existing account endpoints).
- [ ] A quiet stream carries an SSE comment at the keep-alive interval, 15 seconds (test
      with a shorter interval).
- [ ] When the server is told to stop, open streams end at once, so stopping with a
      stream open finishes well within `DRAIN_DEADLINE` (test: stop with a stream open
      takes under 2 seconds).
- [ ] `hoard-api` has the event types with serde tests; the operation is in
      `openapi.json` with its `text/event-stream` response.
- [ ] server.md, auth.md, interaction.md (the `event-stream` row), core.md (the keep-alive
      the core's idle limit is set against) and dependencies.md describe what was built.
- [ ] `cargo xtask check` passes.

## Out of scope

- The core reading the stream, reconnecting and resuming: `core-events`.
- Notices for items created, and for changes made by jobs: the slices that make them
  (`ingest-commit`, `probe-and-metadata`, `derivatives`), through the hub's call this
  slice provides.
- Notices about tags, collections, fields, users or devices: their slices, when a
  screen needs them. The `places` list grows with collections and tags.
- Keeping events across a restart: the owner chose in-memory resuming (2026-12-09); a
  restart answers `reset`.
- Listing or retrying jobs (issue #41).

## Plan

### Wire format (`hoard-api`)

Each SSE event is `id: <instance>-<sequence>` and `data: <json>`, with no `event:` field;
the JSON is one `ServerEvent`, internally tagged. Comments (`:` lines) are keep-alives.

```rust
/// Something the server tells a client over its event stream.
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    /// Items changed. A grid of one of `places` may have changed; an item on screen
    /// among `items` should be fetched again.
    ItemsChanged {
        items: Vec<ItemId>,
        /// The places the items were in before the change or are in after it.
        places: Vec<Place>,
        /// The device that made the change, or null for the server's own work.
        device: Option<i64>,
    },
    /// Something happened to a background job.
    Job { job: i64, kind: String, happened: JobHappened },
    /// Events were missed: what is shown must be fetched again.
    Reset,
    /// An event this build does not know. Never sent.
    #[serde(other)] Unknown,
}

pub enum Place { All, Inbox, Trash, Unknown }   // Role's pattern

#[serde(tag = "state", rename_all = "snake_case")]
pub enum JobHappened {
    Started { attempt: u32 }, Progress { done: u64, total: u64 }, Succeeded,
    Retrying { at: i64, error: String }, Failed { error: String }, Requeued,
    #[serde(other)] Unknown,
}
```

If serde cannot combine `tag` with `#[serde(other)]` on a struct-like enum as written,
keep the same JSON and find the nearest form that reads an unknown `type` as
`Unknown`; say so in the report.

### The hub: `hoard_server::events`

```rust
pub const BUFFER: usize = 1024;
pub const KEEP_ALIVE: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct Events { /* Arc: instance id, next sequence, ring of the last BUFFER
                       events, broadcast::Sender, accounts-changed signal,
                       stopping signal, keep-alive interval */ }

impl Events {
    pub fn new() -> Events;                        // fresh random instance (getrandom, 8 bytes hex)
    pub fn with_keep_alive(interval: Duration) -> Events;   // for tests
    /// Publishes a change to items. Called after the write that made it has committed.
    pub fn items_changed(&self, change: ItemsChange);
    /// Forwards job events until the sender closes; spawned by `Server::run`.
    pub fn forward_jobs(&self, jobs: broadcast::Receiver<jobs::Event>) -> JoinHandle<()>;
    /// Tells open streams to look again at who holds them.
    pub fn accounts_changed(&self);
    /// Ends every open stream, and every one opened afterwards.
    pub fn stop(&self);
    /// What a stream starting after `last` should get first, then live events.
    pub fn subscribe(&self, last: Option<&str>) -> Subscription;
}

pub struct ItemsChange {
    pub items: Vec<ItemId>,
    pub places: Vec<Place>,
    pub device: Option<i64>,
    /// Whether the items were sensitive before the change and after it; a notice about
    /// items sensitive both before and after goes only to those who see them.
    pub hidden: bool,
}
```

- One sequence counter for all events, assigned under the same lock that appends to the
  ring and sends on the broadcast, so the ring's order, the broadcast's order and the
  IDs agree.
- `subscribe` takes the lock, subscribes to the broadcast and copies the ring's events
  after `last` in one step, so nothing is lost or doubled between replay and live. A
  `last` that is absent starts with live events; one from another instance, older than
  the ring, or unparseable starts with `Reset`.
- A broadcast `Lagged` becomes a `Reset` and the stream goes on.
- A `Job` event carries `hidden: false`. Job events lagged on the jobs channel are
  dropped by the forwarder, which logs it (the jobs channel already tells it so).

### The endpoint: `api/events.rs`

`GET /events`, `security(("device" = ["view"]))`, response `(status = 200, content_type =
"text/event-stream", body = ServerEvent)` and the default `ApiError`. Takes
`Principal`, `State<AppState>`, and the `Last-Event-ID` header. Answers axum's `Sse`
with `KeepAlive` at the hub's interval over a stream built from the subscription
(`futures_util::stream`, below):

- Each event is sent unless it is `hidden` and the stream's principal does not see
  sensitive items.
- On `accounts_changed`, the stream re-reads its principal by its device's ID (add
  `accounts::devices::principal(connection, device_id) -> rusqlite::Result<Option<Principal>>`,
  which `holder` and `local` may share) and ends if there is none; otherwise it keeps
  the new `sees_sensitive`. The endpoints that change a user, remove one, revoke a
  device or change this device (`api/users.rs`, `api/account.rs`) call
  `state.events.accounts_changed()` after their write commits.
- The stream ends when the hub is stopped. `Server::run` calls `events.stop()` at the
  moment it starts stopping (where it sets `stopping`), so the graceful shutdown does
  not wait on open streams.

`AppState` gains `events: Events`, made in `Server::open` (so `Server::state()` hands
tests the same hub) and passed to the router in `run`, which also spawns
`events.forward_jobs(jobs.subscribe())` after `jobs.start()`.

### Publishing from `PATCH /api/items/{id}`

The handler's write returns, besides success, the item's places and sensitivity before
and after (read in the same transaction: before from the `find` it already does, after
with a second read). When anything changed, it calls `state.events.items_changed` after
the write commits, with the item, the union of the places before and after, the
principal's device ID, and `hidden` when sensitive before and after. Place membership:
All when not trashed, the Inbox when not trashed and in the Inbox, the Trash when
trashed. Put that rule in one function in `items` (`items::places(&Item) -> Vec<Place>`
or on the state columns) for `ingest-commit` to reuse.

### Dependency

`futures-util` 0.3.34, already in `Cargo.lock` through axum, as a direct dependency of
`hoard-server` with `default-features = false` and the features `stream` needs (its
`stream::unfold`, `StreamExt`). Record it in dependencies.md (owner's approval with this
plan). No other new crate.

### Tests

- Unit tests in `events`: sequence and ring, replay after a given ID, `Reset` for another
  instance, an old ID and a bad one, `Lagged` to `Reset`, job forwarding with a test
  channel, `stop` ends subscriptions.
- Integration tests in `crates/hoard-server/tests/events.rs`, over the socket and
  through `Network` for paired devices: add to `tests/support/mod.rs` a way to open an
  event stream (with an optional `Last-Event-ID`) and read its events one at a time with
  a timeout, parsing `id:` and `data:` lines and skipping comments. Cover each
  acceptance check. For the keep-alive, build a server whose hub has a short interval
  (add what `TestServer` needs for that, such as a constructor taking options). For
  stopping, use `run_draining_for` or `TestServer::stop` with a stream open and time it.

### Documentation

- server.md, "Events": the endpoint, the wire format, the event types, IDs and
  resuming, `reset`, the filter, the keep-alive, what ends a stream; "Where code goes":
  `hoard_server::events` and `api::events`; "Command line": open streams end when the
  server starts stopping; the hub's call for slices that change items.
- auth.md: an open stream re-checks its principal on account changes; a revoked
  device's stream ends.
- interaction.md: the `event-stream` row says how it was met.
- core.md: the server's keep-alive is 15 seconds, for `core-events` to set its idle
  limit against.
- dependencies.md: futures-util.

## Decisions made here

Owner's answers, 2026-12-09, written into server.md and auth.md in this commit:

- Resuming is in memory: the last 1024 events, IDs of a per-start instance and a
  sequence; a resume that cannot be served, a restart included, gets `reset`.
- An open stream re-checks its principal when accounts change: a revoked device's or
  removed user's stream ends, and the sensitive switches apply to the next notice.
- A change notice names the items, the places they were in before or are in after, and
  the device that made it; one about an item sensitive both before and after goes only
  to those who see sensitive items.

## State

Approved by the owner, 2026-12-09. Built and documented: the `hoard-api` event types
with serde tests; the hub `hoard_server::events` with its unit tests;
`accounts::devices::principal`; `items::State`, `items::state` and `State::places`; the
endpoint `api/events.rs`; the PATCH notice; `accounts_changed` from the account
endpoints; `Server` wiring; the integration tests in `tests/events.rs`; `openapi.json`;
server.md, auth.md, interaction.md, core.md and dependencies.md. `cargo xtask check`
passes.

Finish-slice (orchestrator, 2026-12-09): 1 acceptance checks shown (9 integration tests,
run four times without a failure, and 12 hub unit tests pass); 2 `cargo xtask check`
passes; 3 scope matches the plan, the departures in the implementer's report accounted
for (a principal read at the stream's start, a `reset`'s ID, `items::state`,
`devices::principal`, test constructors); 4 docs compared; 5 review done on Fable: two defects back to the implementer (below); a stream whose client stops reading holds the drain up to `DRAIN_DEADLINE`, which bounds it: documented and filed, not fixed; the rest filed.

## Next step

Implementer, fix these, test-first where a test can show it, then run `cargo xtask check`:

1. **A publish is lost when the request is dropped after its write commits.**
   `Database::write` finishes a write whose caller is dropped, but `items_changed` and
   `accounts_changed` are called by the handler after the await, so a client that
   disconnects (or the drain deadline) loses them: a revoked device's stream keeps
   running, a change goes unannounced. Make the write and its publish one unit that
   finishes even if the request is dropped: for example a helper that spawns the
   `database.write(..)` and the publish in one tokio task and awaits its handle, used by
   `PATCH /items/{id}` and every account endpoint that calls `accounts_changed`. Test
   it at the level where dropping can be shown (drop the handler's future, or the
   helper's, after the write has started, and see the publish happen).
2. **A hidden notice can pass a stream on a stale `sees_sensitive`.** Between the commit
   that turns a device's opt-in or a user's grant off and the `accounts_changed` signal,
   a stream can send a `hidden` notice. Before sending any `hidden` event, the stream
   re-reads its principal (`devices::principal`) and decides on that, ending if it is
   gone. Only streams that currently see sensitive items pay the read. Test with the
   hub: publish a hidden notice after the switch is off in the database but before any
   `accounts_changed`.
3. Documentation, in server.md "Events": notices are published after their write
   commits, so two changes may be announced in the other order from their commits (a
   client must not assume commit order); a `reset` carries the ID of the latest event,
   which is also that event's ID (say so in `ServerEvent::Reset`'s doc comment too, so a
   client does not deduplicate on IDs); and a stream whose client has stopped reading is
   not told to end until hyper polls it, so it can hold a stop up to `DRAIN_DEADLINE`
   (issue to be filed by the orchestrator).
