# Slice: server-skeleton

- Milestone: M1
- Design areas: [server.md](../design/server.md), [auth.md](../design/auth.md) (local
  trust only), [tooling.md](../design/tooling.md),
  [dependencies.md](../design/dependencies.md)
- Model: large; the hardest decisions are the ones every later server slice copies: the
  error shape, how the local socket is kept to its user, and how an endpoint and its
  OpenAPI entry stay in step. Run on: Fable 5.2 (planning), Opus 5.5 (implementation, owner's choice after the session's model changed)

## Goal

`hoard-server serve --library <dir>` starts on a library directory and answers
`GET /api/server-info` over a Unix socket in that directory, with the API's types, its
one error shape and a checked-in OpenAPI document in `hoard-api` that
`cargo xtask check` keeps current, and cargo-deny checking bans and sources as well as
licences.

## Acceptance checks

Each is shown by the named test or command.

- [ ] Started on a directory that does not exist, the server creates it (mode 0700),
  listens on `<dir>/server.sock` (mode 0600), and `GET /api/server-info` over that
  socket returns 200 and `{"api_version":1,"server_version":"<crate version>"}`. Test
  against the built binary, and `curl --unix-socket` by hand.
- [ ] On SIGTERM the server exits with status 0 and the socket file is gone. Test
  against the built binary.
- [ ] A second server on the same library fails to start, says the library is in use,
  and leaves the first one answering. Test.
- [ ] A socket file left by a server that was killed is replaced on the next start.
  Test.
- [ ] `--socket <path>` puts the socket there instead; a path too long for a Unix
  socket fails with a message that names `--socket`. Tests.
- [ ] A request for an unknown path gets 404 and a wrong method gets 405, both with a
  JSON body `{"code": ..., "message": ...}` whose code is `not_found` or
  `method_not_allowed`. Tests.
- [ ] `ErrorCode` reads a code it does not know as `Unknown` instead of failing, so an
  older core survives a newer server. Test in `hoard-api`.
- [ ] `crates/hoard-api/openapi.json` is checked in, describes `/api/server-info`, and
  every operation in it names the error shape as its `default` response. Test.
- [ ] `cargo xtask openapi` rewrites that file from `hoard-server openapi`; the
  `openapi` step of `cargo xtask check` fails on a stale file and names the command.
  Unit test of the comparison, and by hand: edit the file, run the check, see it fail.
- [ ] `cargo deny --all-features check licenses bans sources` passes as the `deny` step
  (the old `licences` step and CI job, renamed); `deny.toml` limits the graph to Linux
  and Android targets, warns on duplicate versions, denies wildcards and any source but
  crates.io, and allows BSD-3-Clause.
- [ ] `cargo deny check advisories` is clean today or its findings are recorded, and
  the hygiene skill runs it.
- [ ] `server.md` says how a later slice adds an endpoint, an error code and a test,
  and where the library directory, the socket and the lock are.
- [ ] `cargo xtask check --for-main` passes, the `android` step included.

## Out of scope

- The database, and what makes a directory a library: `database`.
- Principals, capabilities and checking who is on the other end of the socket:
  `auth-principals`. This slice only creates the socket so that no other user can open
  it.
- The TCP listener and sharing: `pairing`.
- Turning a bad request body or query into the error shape: the first slice whose
  endpoint takes input adds the extractor; `server.md` says so.
- Per-request logging (tower-http's trace layer): the slice that first needs it.
- The core's call for server-info and the developer client: `core-api-client`.
- How the GNOME app starts the server and learns it is ready: M2.
- A Windows implementation of the local endpoint: an issue.
- Serving the OpenAPI document over HTTP.

## Plan

1. Manifests: `hoard-server` becomes a library and a binary; add the dependencies
   below; a dependency more than one crate uses moves to `[workspace.dependencies]`.
   Allow BSD-3-Clause in `deny.toml`.
2. `hoard-api`, test-first: `API_VERSION`, `ServerInfo`, `ApiError`, `ErrorCode` with
   its wire names and the unknown-code rule.
3. `hoard-server::library`, test-first: open or create the library directory and hold
   its lock file (`std::fs::File::try_lock`).
4. `hoard-server::local_endpoint`, test-first: the one module that knows the endpoint
   is a Unix socket. Bind, restrict to mode 0600 before listening (tokio's
   `UnixSocket`: bind, chmod, listen), replace a stale socket (safe because the library
   lock is held), refuse a path that is too long, remove the socket on shutdown.
5. `hoard-server::api`, test-first through the socket: the router under `/api`, the
   server-info handler, 404 and 405 in the error shape, the mapping from error code to
   status in one place. Test support: start a server on a scratch library, a small
   client over the socket (hyper).
6. The binary: clap command line (`serve`, `openapi`), tracing to stderr, shutdown on
   SIGTERM and SIGINT. Tests against the built binary.
7. OpenAPI: the document built from the router (utoipa-axum), `hoard-server openapi`,
   the checked-in file, `cargo xtask openapi` and the `openapi` check step.
8. cargo-deny: targets, bans, sources; step and CI job renamed to `deny`; the hygiene
   skill runs the advisories check. The `check` command's help names every step (which
   is issue #24).
9. Documents: `server.md` (command line, library directory, local endpoint and its
   seam, API conventions, how to add an endpoint, how to test), `auth.md`,
   `tooling.md`, `dependencies.md`, `core.md`'s line for `hoard-api`, a decision record
   for advisories, the Windows issue.
10. `finish-slice`.

## Decisions made here

All by the owner through the question tool, 2026-12-08.

| Decision | Goes into |
|---|---|
| Error shape: a JSON object with `code` (closed snake_case enum in `hoard-api`) and `message` (English, for logs), over RFC 9457 problem details | server.md |
| API paths sit under `/api`; no version in the path | server.md |
| server-info reports `api_version`, one integer raised only by a breaking change, and `server_version` | server.md |
| The local channel is a Unix socket behind a seam; Windows would implement the same module as a named pipe. Not `interprocess`, not loopback TCP with a token | server.md, auth.md |
| The socket is `<library>/server.sock`, mode 0600, with `--socket <path>` to override | server.md |
| Windows support for the server is filed as an issue with no milestone, and server.md names the seam | issue, server.md |
| axum 0.8.9 (features `http1`, `json`, `tokio`; `query`, also proposed, waits for the first endpoint that reads a query); BSD-3-Clause joins the allow-list for its router, matchit | dependencies.md, deny.toml |
| utoipa 6.0.0 and utoipa-axum 0.3.0; `hoard-api` derives `ToSchema` unconditionally, no feature | dependencies.md, server.md |
| tokio 1.54.1 in the server with narrow features (`rt-multi-thread`, `net`, `signal`, `macros`); later slices add what they use | dependencies.md |
| clap (derive) for the server's command line | dependencies.md |
| serde and serde_json 1.0.157 for the API types | dependencies.md |
| Logging: tracing 0.1.44 and tracing-subscriber 0.3.23 to stderr, minimal; per-request logging later | dependencies.md, server.md |
| Tests speak HTTP over the real socket with hyper's client (hyper, hyper-util, http-body-util as dev-dependencies) | dependencies.md, server.md |
| The OpenAPI document is `crates/hoard-api/openapi.json`; `cargo xtask openapi` writes it by running `hoard-server openapi`, and an `openapi` check step compares | tooling.md, server.md |
| Advisories: Dependabot alerts and security updates (both on) cover vulnerabilities; `cargo deny check advisories` runs in the hygiene pass for unmaintained, unsound and yanked crates. Not a gate, not a scheduled workflow | decision record, tooling.md, hygiene skill |
| Duplicate crate versions warn; wildcards and unknown sources fail | tooling.md, deny.toml |
| cargo-deny judges Linux and Android targets only | tooling.md, deny.toml |
| The check step and CI job `licences` are renamed `deny` | tooling.md |

## State

Implemented and documented (2026-12-08): `hoard-api` types, `hoard-server` (library
lock, local socket, `/api/server-info`, error shape, command line), the OpenAPI file and
its check step, cargo-deny's `deny` step, the hygiene skill's advisories step, decision
0021, issue #33 (Windows). serde held at 1.0.228 because 1.0.229 is yanked (owner's
choice). Rebased onto `main` after the `dependabot` slice merged, which took decision
0020.

## Next step

Run `finish-slice`: the full check, the independent review on Fable, close-out.
