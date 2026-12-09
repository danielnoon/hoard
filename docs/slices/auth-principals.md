# Slice: auth-principals

- Milestone: M1
- Design areas: [auth.md](../design/auth.md), [server.md](../design/server.md),
  [overview.md](../design/overview.md) (glossary), [dependencies.md](../design/dependencies.md)
- Model: large, set by the permission model and token handling (subtle correctness,
  auth), as the roadmap proposes. Run on: Opus 5.5

## Goal

Every API request becomes a principal at the boundary (the local socket as the owner on
this computer, anything else by a device's bearer token), every operation declares the
capability it needs in its `#[utoipa::path]` annotation, and users and devices are
managed over the API with both sensitive switches kept.

## Acceptance checks

- [ ] Migration `0002-users-and-devices` creates `users` and `devices` (STRICT, the
  schema conventions) with one owner user (admin, named "Owner") and one local device
  of theirs; the migration tests pass.
- [ ] A request over the local socket is the owner on the local device:
  `GET /api/me` answers 200 with role `admin`, every capability and `local: true`.
- [ ] A network request (tested in-process with the network peer) with no
  `Authorization` header, a malformed one, an unknown token, or the token of a revoked
  device is refused with 401 `unauthenticated` and `WWW-Authenticate: Bearer`; a valid
  token is that device's user.
- [ ] A principal without an operation's capability gets 403 `forbidden` (a viewer on
  `GET /api/users`, an editor on `DELETE /api/users/{id}`).
- [ ] An operation whose annotation declares no requirement is refused for everyone, and
  a unit test fails naming it; an annotation naming an unknown capability fails a test.
- [ ] `GET /api/server-info` stays public (no token over the network).
- [ ] Tokens: 32 bytes from the OS CSPRNG, 64 hex characters; only their BLAKE3 hash is
  stored (a test reads the row and finds no token).
- [ ] Users are managed by an admin: list, rename, change role, grant or withdraw
  sensitive, remove (with their devices); the owner cannot be removed or demoted
  (409 `permanent`); a name taken case-insensitively is 409 `name_taken`.
- [ ] Every user lists and revokes their own devices; another user's device is 404 to
  them; the local device cannot be revoked (409 `permanent`); an admin lists and revokes
  any user's devices.
- [ ] A user renames this device and turns sensitive items on or off for it;
  `sees_sensitive` in `GET /api/me` is true only when both the admin's grant and the
  device's opt-in are on.
- [ ] `last_seen_at` is set on an authenticated request when it is older than a minute.
- [ ] A body or path that does not parse or validate is 400 `invalid_request` in the
  error shape.
- [ ] `crates/hoard-api/openapi.json` shows each operation's requirement;
  `cargo xtask check` passes.

## Out of scope

- Issuing tokens to real devices: invites, add-a-device codes, reading a code, the
  invite on the command line, the TCP listener (`pairing`). This slice has the function
  that creates a device and its token, which `pairing` calls; tests call it directly.
- Applying the sensitive filter to items, media and thumbnails (`item-model`,
  `items-api`, `derivatives`): this slice gives them `Principal::sees_sensitive`.
- Server settings, custom fields, export: their slices declare `administer`,
  `define_fields`, `export_import`.
- A layer turning a handler's panic into `internal`.
- Passkeys and the web client (decision 0001).

## Plan

Each step test-first, refusals included.

1. **Dependencies.** `blake3` 1.8.9 and `getrandom` 0.4.4 in `hoard-server`; `tower`
   (already in the tree through axum) as a dev-dependency for in-process requests.
2. **Migration 0002-users-and-devices.**
   `users(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE COLLATE NOCASE, role
   CHECK IN ('viewer','editor','admin'), sensitive_granted bool, owner bool, created_at)`,
   at most one owner, the owner an admin. `devices(id AUTOINCREMENT, user_id → users ON
   DELETE CASCADE, name, token_hash BLOB UNIQUE (32 bytes, NULL only for the local
   device), local bool (at most one), shows_sensitive bool, created_at, last_seen_at
   NULL)`. Inserts the owner and the local device. AUTOINCREMENT so an id is never
   reused.
3. **`hoard_server::auth`.** `Capability` (one per row of auth.md's table: `view`,
   `edit_items`, `create_tags_and_collections`, `triage`, `reshape`, `manage_tags`,
   `define_fields`, `empty_trash`, `export_import`, `administer`, plus `own_account`
   for what every user may do with their own account); `Role` with its bundle;
   `Token` (generate, hex form, parse, hash); `Principal` (user, role, device, both
   switches; `can`, `sees_sensitive`).
4. **Queries.** `hoard_server::users` and `hoard_server::devices`: create, list, find,
   rename, change role, grant, remove; create a device returning its token, find by
   token hash with its user, list by user, revoke, set name and opt-in, touch last seen.
5. **The boundary.** `Peer::{Local, Network}` from axum's connect info: the local
   listener's connections are `Local`; a request with no peer is treated as `Network`
   (fails closed). A `route_layer` middleware built from `routes()`'s own document maps
   each (method, matched path) to its requirement: `security(())` is public;
   `security(("device" = ["<capability>"]))` needs that capability; an operation with
   neither is refused with `internal` for everyone. It resolves the principal (local:
   the owner and local device read fresh; network: the bearer token's device), checks
   the capability and puts the `Principal` in the request for handlers to extract.
6. **Errors.** Codes `unauthenticated` (401, `WWW-Authenticate: Bearer`), `forbidden`
   (403), `invalid_request` (400; JSON body and path rejections become it), `name_taken`
   (409), `permanent` (409).
7. **Endpoints.** `GET /me`, `PATCH /me/device` (`own_account`); `GET /devices`,
   `DELETE /devices/{id}` (`own_account`, own devices only); `GET /users`,
   `PATCH /users/{id}`, `DELETE /users/{id}`, `GET /users/{id}/devices`,
   `DELETE /users/{id}/devices/{device}` (`administer`). `server-info` declared public.
   Times are integer milliseconds; lists are whole.
8. **Test harness.** `TestServer` sends bodies and headers, adds users and devices
   (returning tokens), and sends in-process requests as a network peer with or without a
   token.
9. **Documents.** auth.md (capabilities, owner and local device, tokens, the boundary,
   the endpoints), server.md (Authorization, errors table, times, list exemption,
   "Building on the server": declaring a capability, new modules, harness), glossary
   (owner, capability, role, principal), dependencies.md, a decision record for where
   capabilities are declared and what the socket is.

## Decisions made here

Owner's answers, 2026-12-08, to be written into the design files in step 9:

- An operation declares its capability as its OpenAPI security requirement in
  `#[utoipa::path]`; enforced from the same route list; undeclared is refused and fails
  a test (auth.md, server.md, decision record).
- The local socket is a real owner user (admin, "Owner" until renamed, cannot be
  removed or demoted) on a tokenless local device that cannot be revoked (auth.md).
- Token hash: blake3 1.8.9. Randomness: getrandom 0.4.4 (dependencies.md).
- API times are integer milliseconds since the epoch, as stored (server.md).
- Lists bounded by the number of people (users, devices) are returned whole; cursor
  pagination comes with the first unbounded list (server.md).
- Revoking a device deletes its row (auth.md).

## State

Steps 1 to 9 done and committed: migration 0002, `auth`, `accounts`, `api::boundary`,
`api::extract`, the nine endpoints, the harness, the design files and decision 0029.
Unit and integration tests pass (`tests/auth.rs`, 30 tests). Additions found on the way:
axum's `matched-path` feature (the boundary looks requirements up by matched path),
serde as a direct dependency (the `Body` and `Params` extractors), triggers that keep the
owner and the local device in the schema itself.

## Next step

Run `cargo xtask check`, then the `finish-slice` skill.
