# Slice: sharing

- Track: pairing-and-uploads, milestone M1
- Design areas: [server.md](../design/server.md) (Command line, Listening, HTTP API,
  Errors, Building on the server), [auth.md](../design/auth.md) (The boundary, Network,
  The API), [interaction.md](../design/interaction.md#sharing-and-adding-a-device)
- Model: large (Opus). The hardest decision left to the implementer is the listener's
  lifetime: opening and closing a second listener while the server runs, a request that
  turns sharing off over the very connection it arrives on, and draining both listeners
  on stop without holding the database open past its close.

## Goal

The server answers its API over TCP on every interface, from the start for a standalone
server and while an admin has it open for the desktop's bundled one, reports the
addresses it can be reached at, says why when the listener cannot be opened, and gives
the library's name in its information.

## Acceptance checks

- [x] `hoard-server serve --library <dir>` listens on `0.0.0.0:4673` as well as the
  local socket; `--port <port>` changes the port; `--local-only` opens no TCP listener.
  Shown by `tests/binary.rs`.
- [x] A connection to the TCP listener is a network peer whatever address it comes from,
  loopback included: `GET /api/me` over TCP from `127.0.0.1` with no token is 401
  `unauthenticated`, and with a paired device's token is 200 for that device.
- [x] `GET /api/server-info` over TCP and over the socket gives `library_name`, the host's
  name; an empty host name gives the fallback name.
- [x] `GET /api/sharing` (requires `administer`) gives `{"on": false, "addresses": []}`
  on a `--local-only` server, and `on: true` with each address an `http://<ip>:<port>`
  URL using the port actually bound when the listener is open.
- [x] `PUT /api/sharing` with `{"on": true}` opens the listener and with `{"on": false}`
  closes it; it answers the new state; asking for the state it is already in changes
  nothing and answers 200. After `off`, a new TCP connection to the port is refused, and
  `on` again binds the same port.
- [x] When the port is taken, `PUT /api/sharing` `{"on": true}` answers 409 `port_in_use`
  and the state stays off; `serve` without `--local-only` exits non-zero with a message
  that names the port.
- [x] `PUT /api/sharing` `{"on": false}` sent over a TCP connection gets its 200
  response on that connection.
- [x] `GET` and `PUT /api/sharing` refuse a request with no token (401) and an editor's
  (403); a body with an unknown field is 400 `invalid_request`.
- [x] A server stopped with the listener open and an idle keep-alive TCP connection
  returns from `run` within the drain deadline, and the port can be bound again
  afterwards.
- [x] `is_tailscale` is true from `100.64.0.0` to `100.127.255.255` and false just
  outside; `addresses` never reports a loopback or unspecified address and puts a
  Tailscale address first.
- [x] `crates/hoard-api/openapi.json` is regenerated, and `cargo xtask check` passes.
- [x] server.md and auth.md describe what is built: the command line, the listener, the
  new endpoints and error code, and the test support for TCP.

## Out of scope

- Pairing codes, invites, the command-line invite: the next slice, `pairing`.
- Choosing interfaces or addresses, IPv6, and an address to advertise behind a proxy:
  a settings option later (issue to file at close-out).
- Remembering that sharing is on across restarts: the GNOME app keeps its switch (M2).
- Slow-client timeouts, connection limits, rate limiting on the TCP listener: an issue
  to file at close-out.
- Changing the library's name: Library Settings, M3.
- An event when the listener opens or closes: `event-stream`.
- The core's calls for these endpoints: `core-api-client`, which covers every endpoint
  on `main` when it is built.

## Plan

Follow [Building on the server](../design/server.md#building-on-the-server) for the
endpoints, and `local_endpoint` as the pattern for a module that is the only code that
knows a kind of socket. No new dependency: std and tokio only.

1. **`hoard-api`.** Add:
   - `Sharing { on: bool, addresses: Vec<String> }`: whether the network listener is
     open, and the base URLs it can be reached at (`http://100.101.102.103:4673`),
     Tailscale's first; empty when off.
   - `SharingChange { on: bool }`, refusing unknown fields like the other change bodies.
   - `ServerInfo.library_name: String`.
   - `ErrorCode::PortInUse` (`port_in_use`), 409 in `ApiFailure::status`, and its row in
     server.md's error table.
2. **`hoard_server::network`**, the seam for the TCP listener:
   - `pub const DEFAULT_PORT: u16 = 4673;`
   - `pub struct Sharing` (cheap to clone, held in `AppState` as `sharing`), with
     `pub async fn open(&self) -> Result<hoard_api::Sharing, OpenError>`,
     `pub async fn close(&self) -> hoard_api::Sharing` and
     `pub fn state(&self) -> hoard_api::Sharing`. `open` and `close` are idempotent and
     serialised with each other. `close` returns once the listening socket is closed
     (so the port is free), without waiting for connections already accepted: those
     finish under the drain deadline in the background, which is what lets a request
     that turns sharing off over TCP get its answer.
   - `pub enum OpenError { PortInUse(u16), Io(std::io::Error) }`, with `Display`, and
     `From<OpenError> for ApiFailure` (`port_in_use`; `Io` is logged and `internal`).
   - `pub fn addresses(port: u16) -> Vec<String>`: connect an unbound UDP socket
     (`std::net::UdpSocket`, no packet is sent) to `100.100.100.100:53` and keep its
     local address when `is_tailscale`; then to `192.0.2.1:9` and keep its local address
     when it is neither loopback, unspecified nor the Tailscale one already kept. Either
     may fail on a machine with no route; that address is then left out.
   - `fn is_tailscale(ip: Ipv4Addr) -> bool`: 100.64.0.0/10.
   - Every TCP connection is `auth::Peer::Network`: implement `Connected` for the TCP
     listener's incoming stream as `local_endpoint` does for the socket's `Local`.
   - Binds IPv4 `0.0.0.0:<port>` only. Port 0 binds any free port, and `addresses` and
     `state` report the port actually bound; tests use this.
3. **`Server` and the command line** (`lib.rs`, `main.rs`):
   - `ServeOptions` gains `local_only: bool` and `port: u16`.
   - `Server::open` binds the TCP listener unless `local_only`, after the socket, so a
     port in use is a new `StartError::Network(OpenError)` and the binary exits
     non-zero naming the port.
   - `Server::run` serves the TCP listener with the same router as the socket and lets
     the API open and close it. On stop both listeners stop accepting, and the requests
     in progress on either get the one `DRAIN_DEADLINE`; the database is closed only
     after both are done or dropped.
   - `serve` gains `--local-only` and `--port <PORT>` (default `DEFAULT_PORT`). The
     `listening` log line adds the addresses when the listener is open; opening and
     closing it are logged.
4. **The library's name.** `library::name()` reads `/proc/sys/kernel/hostname`, trims
   it, and falls back to `"Hoard"` when that fails or is empty; split the text handling
   into a function a unit test can call. Read once in `Server::open` and held in
   `AppState` for `server-info`, which now takes `State<AppState>`.
5. **Endpoints**, in a new module `api::sharing`, both requiring `administer`:
   `GET /api/sharing` → `Sharing`, and `PUT /api/sharing` with `Body<SharingChange>` →
   `Sharing`. Register them, run `cargo xtask openapi`, commit the document.
6. **Tests**, test-first:
   - `tests/support`: `TestServer::start()` stays local-only; add a way to start one
     with the listener open on port 0 and to send requests to it over TCP (hyper's
     client over a `tokio::net::TcpStream`, beside the socket client already there).
   - `tests/sharing.rs`: the acceptance checks above that go through the API, each with
     its refusals (no token, an editor).
   - `tests/shutdown.rs`: stopping with the listener open and an idle keep-alive TCP
     connection.
   - `tests/binary.rs`: `serve --port <free port>` answers `server-info` over TCP;
     `serve` exits non-zero when the port is taken; `--local-only` leaves the port
     closed. Existing binary tests keep passing (give them `--local-only` if a fixed
     port would collide).
   - Unit tests in `network` for `is_tailscale` and the filtering in `addresses`, and in
     `library` for the name.
7. **Documents.** server.md: the Command line table, Listening as built, the new error
   code, `library_name` in server-info, `api::sharing` and `network` in "Where code
   goes", the TCP test support in "Adding an endpoint" (the sentence that calls the TCP
   listener `pairing`'s); auth.md: `GET`/`PUT /api/sharing` in The API table.
   dependencies.md: the in-process `tower` row's note that ends "until `pairing` adds the
   TCP listener" says what is now true.

## Decisions made here

Owner's answers on 2026-12-09, written into the design files in this commit:

- The roadmap's `pairing` is split into `sharing` (this slice) and `pairing`
  ([ROADMAP.md](../ROADMAP.md)).
- The listener binds every interface; choosing interfaces is a settings option later
  (issue #7; [server.md](../design/server.md#listening),
  [auth.md](../design/auth.md#network)).
- `serve` listens on the network by default; the desktop app starts its server with
  `--local-only` and turns sharing on and off through the API. The server keeps no
  record of it ([server.md](../design/server.md#listening)).
- No dependency for addresses or the host name: the addresses come from the routes to
  Tailscale's `100.100.100.100` and to the internet, Tailscale's first
  ([server.md](../design/server.md#listening),
  [interaction.md](../design/interaction.md#sharing-and-adding-a-device),
  [gnome-screens.md](../design/gnome-screens.md#share-with-other-devices)).

## State

Approved by the owner, 2026-12-09. Built by the implementer (commits `07359ac`,
`aaa0d8e`).

finish-slice, by the orchestrator:

1. Acceptance checks: each shown by its named test; `cargo test -p hoard-server` passes
   (151 unit tests and every integration file). Not verified here: the default port
   4673 itself (only `--port` is exercised), a phone or the GNOME app on the network,
   behaviour with no Tailscale or no route beyond the unit tests of the address rules,
   and a request still running at the drain deadline on a closed listener.
2. `cargo xtask check` passes (strings, openapi, fmt, clippy, test, deny, android).
3. Scope: every changed file is accounted for by the plan.
4. Documents: server.md, auth.md and dependencies.md match the code; decision records
   0034 (every interface) and 0035 (listening by default) written and indexed.
5. Independent review (Fable): two defects, sent back to the implementer (below); two
   findings that are not defects go to issues at close-out: `PUT on` while stopping
   answers `internal` and logs an error; a bind failure other than a port in use does
   not name the port.

## Next step

The implementer fixes the review's two defects, each test-first, with no new
dependency (if one cannot be fixed without one, return with the question):

1. **A cancelled close.** `network.rs`, `close_locked`: the listener is set `Closed`
   before `serving.closed` is awaited, and `open_port` is cleared and the task pushed to
   `draining` only afterwards. When the handler is dropped at that await (the client
   disconnects right after sending `PUT {"on": false}`), the listener closes but
   `GET /api/sharing` keeps answering `on: true`, and the serve task is never waited for
   by `stop`. Make closing complete whether or not its caller is dropped, for example by
   running it in a spawned task the handler awaits (as `Database` does for a write), or
   by clearing `open_port` and pushing the task before the await. Test: a close whose
   future is dropped at once still ends with the state off and the port refusing
   connections, and `stop` still waits for that listener's connections.
2. **The drain deadline does not drop connections.** `network.rs`, `serve`: at the
   deadline the `select!` drops axum's serve future and logs that requests were dropped,
   but axum runs each connection in its own spawned task, so nothing is dropped. A
   connection that has sent half a request head before `PUT {"on": false}` is still
   answered at any later time. server.md says the connections of a closed listener
   finish within the drain deadline. Make the deadline end every connection the closed
   listener accepted, for example by keeping each accepted socket (a `try_clone` of the
   std stream, removed when the connection ends, so nothing accumulates) and shutting
   them down at the deadline, or by an accept loop of your own that aborts its
   connection tasks. Test, with a short deadline: a TCP connection that has sent part of
   a request head before the listener is closed is closed by the server once the
   deadline passes. Leave the local socket as it is (an issue, at close-out).

Then run `cargo xtask check` and report as before.
