# Slice: pairing

- Track: pairing-and-uploads, milestone M1
- Design areas: [auth.md](../design/auth.md) (Pairing, Local trust and bootstrap, The
  API), [server.md](../design/server.md) (Command line, Errors, Schema conventions,
  Building on the server), [interaction.md](../design/interaction.md#pairing) (Pairing,
  Sharing and adding a device, What this asks of other slices),
  [dependencies.md](../design/dependencies.md)
- Model: medium (Sonnet), the owner's choice at approval over the large size proposed.
  The hardest decision left to the implementer is the security of the public code
  endpoints. A code must be consumed exactly once, in the same write that makes the
  user and the device. A refused use (a name taken since, an expired code) must leave
  the code as it was. Reading a code must give nothing away to a wrong one. A question
  it cannot settle comes back to the orchestrator.

## Goal

A new device pairs with the library from a link: an admin makes an invite (for a new
user) from the API or the command line, and any user makes an add-a-device code (for
themselves). The new device reads what the code carries without using it, then uses it
once and receives its token. The maker learns whether the code was used, by which
device, or has expired.

## Acceptance checks

- [x] `POST /api/invites` (`administer`) with `{"name", "role"}` answers a code:
  its id, the code, its link and `expires_at`, 24 hours on. The link is
  `hoard://pair?at=<first reported address, percent-encoded>&code=<32 lowercase hex>`.
  - An editor gets 403; no token gets 401.
  - A name another user has gets 409 `name_taken`; an invalid name or role gets 400.
  - With the network listener closed the answer is 409 `not_sharing`.
- [x] `POST /api/me/codes` (`own_account`) answers an add-a-device code for the asking
  user, lasting 10 minutes. It works over the socket for the owner and over TCP for a
  paired device. No token gets 401; with the listener closed, 409 `not_sharing`.
- [x] `POST /api/codes/read` (no credential) with `{"code"}`, over TCP, answers the
  library's name, the user's name (the invitee's, or the maker's for a device code),
  the role, the kind and `expires_at`. Reading twice leaves the code usable.
- [x] `POST /api/codes/use` (no credential) with `{"code", "device_name"}`, over TCP,
  answers the token, the user and the device, and the library's name.
  - The token then authenticates `GET /api/me` over TCP as that user on that device.
  - An invite creates the user with its name and role.
  - A device code adds the device to the maker's user.
- [x] Refusals, from both read and use:
  - a used code is 410 `code_used`;
  - an expired code is 410 `code_expired`;
  - an unknown or withdrawn code is 404 `not_found`;
  - text that is not 32 hex characters is 400 `invalid_request`;
  - an invalid device name is 400 and leaves the code unused.
- [x] Concurrent uses of one code, at least 8 at once, end in exactly one success; the
  rest are `code_used`.
- [x] An invite whose name was taken after it was made is refused at use with 409
  `name_taken`. The code stays unused, and no user or device is created.
- [x] `GET /api/codes/{id}` (`own_account`), for its maker only, answers the code's
  kind, `expires_at` and `state`:
  - `waiting`;
  - `used`, with `used_at` and the name of the device that used it;
  - `expired`.
  Another user's code, or an unknown id, is 404 `not_found`.
- [x] `DELETE /api/codes/{id}` (`own_account`, maker only) withdraws an unused code;
  read and use then answer `not_found`.
- [x] `hoard-server invite --library <dir> --name <name> --role <role>`:
  - Against a running `serve`, it prints a link that pairs, shown end to end in
    `tests/binary.rs`.
  - With no server running, it exits non-zero saying so.
  - Against a `--local-only` server, it exits non-zero saying that sharing is off.
- [x] A code's `Debug` form does not show it, and no route takes a code in its path.
- [x] `crates/hoard-api/openapi.json` is regenerated and `cargo xtask check` passes.
- [x] The design files say what is built:
  - auth.md: Pairing, and the new rows in The API;
  - server.md: the `invite` command, the new error codes, `accounts::codes` in "Where
    code goes", and the test support;
  - dependencies.md: hyper, hyper-util and http-body-util as dependencies of the
    binary.

## Out of scope

- Showing a QR code in the terminal for the command-line invite: an issue at close-out.
- Pruning old code rows: an issue at close-out. Rows are made only by people pairing
  devices.
- Rate limits on the public code endpoints: issue #52. A code is 128 random bits.
- Listing a user's outstanding codes, and the invite screen: M3.
- A notice on the event stream when a code is used: `event-stream`. The maker asks for
  the code's state instead.
- The core's calls and the developer client's commands: `core-api-client`.
- An address other than the first one reported, or one given by hand: issue #51.

## Plan

Follow [Building on the server](../design/server.md#building-on-the-server) for the
migration, the queries and the endpoints. `auth::Token` is the pattern for the code
type, and `accounts::devices` for the queries.

1. **The code type.** `auth::Code`, 16 random bytes:
   - `generate`, `parse`, `hash` (BLAKE3) and `Display` (32 lowercase hex), as `Token`
     has them;
   - a redacted `Debug`;
   - unit tests for parse (length, case, non-hex) and for `Debug`.
   Share the hex helpers with `Token` rather than copying them.
2. **The migration**, `0004-pairing-codes.sql`, following the schema conventions. Table
   `pairing_codes`:
   - `id INTEGER PRIMARY KEY AUTOINCREMENT`;
   - `code_hash BLOB NOT NULL UNIQUE` (32 bytes);
   - `kind TEXT` (`invite` or `device`);
   - `made_by INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE`;
   - for an invite, `name` and `role`; for a device code, both `NULL`, the device
     joining the maker. A `CHECK` ties these to `kind`;
   - `created_at`, `expires_at`;
   - `used_at`, and `used_by_name TEXT`: the device's name kept as text, so the maker
     still learns it after that device is revoked.
   If `items` has merged 0004 first, take the next number.
3. **Queries**, `accounts::codes`, as `accounts::devices` is written:
   - `pub fn make_invite(tx, made_by: i64, name: &str, role: Role, now: i64) -> Result<(CodeRow, Code), Error>`;
   - `pub fn make_for_device(tx, user_id: i64, now: i64) -> Result<(CodeRow, Code), Error>`;
   - `pub fn read(connection, code: &Code, now: i64) -> Result<CodeContents, Error>`;
   - `pub fn use_code(tx, code: &Code, device_name: &str, now: i64) -> Result<(User, Device, Token), Error>`.
     It finds the row, refuses one used or expired, makes the user for an invite
     (`users::create`) and the device (`devices::create`), then marks it used with
     `UPDATE … WHERE id = ? AND used_at IS NULL`. It checks that exactly one row
     changed, so a second use in any order fails. Any error rolls the whole write back,
     the code included;
   - `pub fn state(connection, maker: i64, id: i64, now: i64)` and
     `pub fn withdraw(tx, maker: i64, id: i64)`. Both answer `not_found` for another
     user's code.
   - `now` is passed in, so expiry is unit-tested with no clock.
   - Add `Error::CodeUsed` and `Error::CodeExpired` to `accounts::Error`, with their
     `ApiFailure` mapping.
   - Lifetimes: `INVITE_LIFETIME_MS` is 24 h, `DEVICE_CODE_LIFETIME_MS` is 10 min.
4. **`hoard-api`:**
   - `InviteRequest { name, role }`;
   - `CodeMade { id, code, link, expires_at }`;
   - `CodeRequest { code }`;
   - `CodeContents { kind, library_name, user_name, role, expires_at }`;
   - `UseCode { code, device_name }`;
   - `PairedDevice { token, user, device, library_name }`;
   - `CodeKind`;
   - `CodeState { id, kind, expires_at, state, used_at, used_by }`, with `CodeStatus`
     `waiting | used | expired`;
   - `ErrorCode::CodeUsed` (410), `ErrorCode::CodeExpired` (410),
     `ErrorCode::NotSharing` (409).
   Bodies refuse unknown fields.
5. **Endpoints**, `api::codes`:
   - `POST /invites` (`administer`);
   - `POST /me/codes` (`own_account`);
   - `GET` and `DELETE /codes/{id}` (`own_account`);
   - `POST /codes/read` and `POST /codes/use` (`security(())`).
   Making a code takes the first of `state.sharing.state().addresses`. With none (closed
   or no route) the answer is `not_sharing`. The link is built by a small
   `fn link(at: &str, code: &Code) -> String` with its own percent-encoding: escape
   every byte outside RFC 3986's unreserved set; no dependency. Register the routes, run
   `cargo xtask openapi`.
6. **Test support.**
   - Machines differ in the routes they have, so `network::Sharing` gains
     `pub fn fix_addresses(&self, addresses: Vec<String>)`. It is for tests, documented
     like `Server::state`, and replaces what `addresses()` would find.
   - `TestServer::sharing()` fixes them to `http://127.0.0.1:<port>`, so a test can
     follow a link's `at` to the listener and pair end to end.
   - Add a helper that backdates a code's `expires_at`, beside `backdate_seen`.
7. **The command line.** `hoard-server invite --library <dir> [--socket <path>] --name
   <name> --role <viewer|editor|admin>`:
   - It connects to the socket (the library's `server.sock` unless `--socket`), sends
     `POST /api/invites` with hyper's client and prints the link and when it expires.
   - "No server is running on <library>" when the socket is absent or refuses.
   - The API's message for `not_sharing`, `name_taken` and `invalid_request`, each a
     non-zero exit.
   - Move hyper (`client`, `http1`), hyper-util (`tokio`) and http-body-util from
     dev-dependencies to dependencies (owner's choice, 2026-12-09); put the client code
     in a module of its own.
8. **Tests, test-first:**
   - `tests/pairing.rs` for every API check above, with its refusals;
   - unit tests in `accounts::codes` for expiry at the boundary (`now == expires_at` is
     expired), a refused use leaving the row unused, and withdraw;
   - `tests/binary.rs` for the command line: running, not running, local-only.
9. **Documents**, as the last acceptance check lists. In the open-questions table of
   `docs/design/README.md` the pairing-link row is already gone.

## Decisions made here

Owner's answers on 2026-12-09, written into [auth.md](../design/auth.md#pairing) in
this commit:

- The link is `hoard://pair?at=<percent-encoded base URL>&code=<32 hex>`. The scheme's
  claim risk is weighed against single use, a short life and the maker seeing the
  device.
- An invite lasts 24 hours; an add-a-device code 10 minutes, as gnome-screens.md has it.
- The command-line invite goes over the running server's socket, which moves hyper,
  hyper-util and http-body-util into the binary's dependencies. All three are already
  in the tree through axum.

- From the review (owner, 2026-12-09): an invite works only while its maker can still
  `administer`. Reading or using one whose maker has lost the right answers `not_found`,
  and the code stays unused, so it works again if the maker is made an admin again.
  This closes a demoted admin keeping an invite to make themselves a new admin.

The orchestrator's choices, which follow from the design:

- The maker learns a code's state by asking (`GET /api/codes/{id}`), because there is
  no event stream yet.
- A code travels only in request bodies, never in a path.
- Making a code needs the listener open, since the link must carry an address.

## State

Approved by the owner, 2026-12-09, with the implementer on Sonnet. Built by the
implementer (commits `30328d2`, `7c67757`).

finish-slice, by the orchestrator:

1. Acceptance checks: each shown by its named test in `tests/pairing.rs`,
   `tests/binary.rs` and the unit tests of `auth`, `accounts::codes` and `api::codes`;
   `cargo test -p hoard-server` passes. Not verified: the link against a real Android or
   GNOME link handler; the binary's end-to-end invite test on a machine with no network
   route (it needs one to report an address).
2. `cargo xtask check` passes.
3. Scope: every changed file is accounted for by the plan.
   - Departures accepted: `codes::read` takes the library name; withdrawing a used code
     answers `code_used`; `Code::parse` accepts upper-case hex as `Token::parse` does.
4. Documents: auth.md, server.md and dependencies.md match the code. The orchestrator
   rejoined the API table in auth.md and wrote decision record 0036 (the link's
   scheme).
5. Independent review (Opus):
   - Two defects and one owner decision, sent back to the implementer (below).
   - Not defects, to issues at close-out: the command-line client turns every connect
     error into "No server is running" and has no timeout.
   - A duplicated doc line on `library::SOCKET_FILE` is fixed with the defects.

## Next step

The implementer makes these changes, each test-first, then runs `cargo xtask check`
and reports:

1. **An invite whose maker can no longer administer.** In `accounts::codes`, `read`
   and `use_code` treat an invite as `not_found` when its maker's role no longer has
   `Capability::Administer` (`auth::capabilities`). Use it in the same write, so a code
   refused this way stays unused. Device codes are unaffected. Tests: an admin makes an
   invite and is demoted to viewer; read and use answer 404 `not_found`; no user is
   made; the code's state is still `waiting`. Made admin again, the code works. Say so
   in auth.md (Pairing).
2. **"23 hours".** `main.rs` (the `invite` command) prints the hours left by integer
   division of a span that is a few milliseconds under 24 h, so it often says 23.
   Round to the nearest hour (or to the minute for spans under an hour); test the
   function that words it.
3. **`not_sharing` with the listener open.** When the listener is open but reports no
   address (no route), `api::codes` answers `not_sharing` with a message saying the
   listener is closed, and `hoard-server invite` advises starting without
   `--local-only`. Make the API's message and the command line's say which case it is.
   Check the listener's state for this, not the message text. Update server.md's
   `not_sharing` row to name both cases. A unit test of the message choice is enough;
   the no-route case cannot be made on this machine.
4. `library.rs`: `SOCKET_FILE` has two doc lines that say the same thing; keep one.
