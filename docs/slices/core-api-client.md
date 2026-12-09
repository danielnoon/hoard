# Slice: core-api-client

- Track: core-client, milestone M1
- Design areas: [core.md](../design/core.md) (platform seams, the API client, async
  functions and the runtime), [auth.md](../design/auth.md#pairing),
  [server.md](../design/server.md#http-api), [dependencies.md](../design/dependencies.md#core)
- Model: medium. The hardest decision left to the implementer is the shape of the
  runtime wrapper (spawn, abort on drop, panic to a typed error), which core.md and this
  plan fix; the rest is one typed call per endpoint over an established trait.

## Goal

The core has its own runtime and a Rust API client that calls every endpoint on `main`
except the tus uploads and the event stream, speaking `hoard-api` types over the HTTP
trait, pairs from a link and keeps the device token in a platform secret store, and a
developer command-line client, `hoard-dev`, drives all of it.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step included (the exported
  `SecretStore` trait generates Kotlin and the contract suite still passes).
- [x] `crates/hoard-core/tests/api_client.rs` runs a real `hoard-server` (a
  dev-dependency) on a scratch library and calls each operation in
  `hoard_core::api::OPERATIONS` through `ApiClient`: over the local socket as the owner,
  and over TCP as a device paired through `pairing::pair`. Each call's success is
  asserted on what the server returns, and at least one refusal per call family
  (`not_found`, `forbidden`, `code_used`, `name_taken`) arrives as
  `ClientError::Refused` with its `ErrorCode`.
- [x] A test reads `crates/hoard-api/openapi.json` and fails if it lists an
  `operationId` that is neither in `hoard_core::api::OPERATIONS` nor in
  `hoard_core::api::NOT_HERE` (the tus and event-stream operations, each with the slice
  that owns it), or if either list names one the document lacks.
- [x] Pairing: a link from `POST /api/me/codes` parses; `pairing::look` twice leaves the
  code usable; `pairing::pair` stores the token under `pairing::token_key(base)` in the
  `SecretStore` and `ApiClient::paired` then reads it back and `me` succeeds; a second
  `pair` with the same code is `Refused` with `CodeUsed`; a link whose `at` nothing
  answers on is `ClientError::Http(HttpError::Connect { .. })` and the code stays
  usable; text that is not a pairing link is `NotAPairingLink`.
- [x] `ApiClient::check_version` returns `ServerTooNew` for a scripted server reporting
  `API_VERSION + 1` and `ServerTooOld` for one reporting `API_VERSION - 1`
  (`MemoryHttpClient`), and the server's `ServerInfo` for an equal one.
- [x] A task that panics inside `Core::run` gives `ClientError::Internal` carrying the
  panic's message, awaited both from a tokio runtime and from a plain thread with no
  runtime; dropping the future returned by `Core::run` aborts the task (a test observes
  that the task's side effect never happens).
- [x] No `Debug` form shows a token or a code: `ApiClient`, `DeviceToken`,
  `PairingLink` and `hoard-dev`'s file store are formatted in a unit test and the secret
  is absent.
- [x] Observed by the orchestrator, run in the build container against
  `hoard-server serve` on a scratch library: `hoard-dev --socket <sock> info`,
  `sharing on`, `device-code`, then `hoard-dev --server <at> pair '<link>' --name dev`,
  `--server <at> me` and `items all`; the store file is mode 0600.

## Out of scope

- The tus endpoints (`OPTIONS`, `POST`, `HEAD`, `PATCH`, `DELETE /api/uploads`):
  `core-uploads`' tus client. The event stream: `core-events`.
- Exporting the client to Kotlin, and how `hoard-api` types cross the bindings:
  `vm-libraries`, the first slice that exports one (owner, 2026-12-09).
- The list of paired libraries, the active one, forgetting a library: `vm-libraries`.
- The real platform secret stores: the GNOME app's (Secret Service) and Android's
  (Keystore), each with the M2 slice that pairs from that app. An issue is filed for
  each when this slice closes.
- Retrying plain calls, and logging inside the core: each becomes an issue if a later
  slice wants it. HTTPS: issue #31.
- The endpoints of the `organising` track (tags, collections, custom fields, search):
  covered here only if that track merges before this track's pull request; otherwise
  that track adds them (roadmap).

## Plan

Patterns to follow: `crates/hoard-core/src/http/` for module layout, doc comments and
the `HttpError` shape; `crates/hoard-server/tests/support/mod.rs` for starting a server
on a scratch library (`TestServer::open`, `TestServer::sharing`, `TestServer::add_item`).

1. **Dependencies.** In `crates/hoard-core/Cargo.toml`: tokio becomes a plain dependency
   (`rt-multi-thread`, `time`, `sync`, plus what the features already listed need);
   `hoard-api`, `serde`, `serde_json` (workspace) and `serde_urlencoded = "0.7.1"` are
   added. The `reqwest` and `http-testing` features stop enabling `dep:tokio`.
   Dev-dependencies add `hoard-server` (path) for `tests/api_client.rs`. Update the
   "Async runtime" row in dependencies.md's Core table (tokio is no longer optional)
   — the `serde_urlencoded` row is written already.

2. **`hoard_core::runtime`** (`src/runtime.rs`): `pub struct Core` holding
   `Option<tokio::runtime::Runtime>` (multi-thread, `enable_time`, threads named
   `hoard-core`), as core.md's "Async functions and the runtime" shows.
   - `pub fn new() -> std::io::Result<Core>`.
   - `pub fn run<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static)
     -> impl Future<Output = Result<T, TaskFailed>> + Send + 'static`: spawns `work`,
     returns a future over an `AbortOnDrop(JoinHandle<T>)` that aborts the task when
     dropped. A `JoinError` that is a panic becomes `TaskFailed { detail }` with the
     panic payload's `&str`/`String` message (else "a core task panicked"); one that is
     cancelled (the runtime stopped) becomes `TaskFailed { detail: "the core stopped" }`.
   - `pub fn block_on<T: Send + 'static>(&self, work: …) -> Result<T, TaskFailed>`: for
     Rust callers with no executor of their own (the developer CLI); spawns and waits.
   - `Drop` takes the runtime and calls `shutdown_background`.
   - `TaskFailed` is a plain error struct; `impl From<TaskFailed> for ClientError` maps
     it to `ClientError::Internal { detail }`.
   - Not exported through UniFFI in this slice.

3. **`hoard_core::secrets`** (`src/secrets.rs`), exported:
   ```rust
   #[uniffi::export(rust, foreign)]
   pub trait SecretStore: Send + Sync {
       fn get(&self, key: String) -> Result<Option<String>, SecretStoreError>;
       fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError>;
       fn remove(&self, key: String) -> Result<(), SecretStoreError>;
   }
   #[derive(Debug, Clone, uniffi::Error)] // plus Display and std::error::Error
   pub enum SecretStoreError { Failed { detail: String } }
   ```
   with `From<uniffi::UnexpectedUniFFICallbackError>` mapping to `Failed`, as
   `HttpError` does.
   `pub struct MemorySecretStore` (a `Mutex<HashMap>`), always compiled, for tests and
   Rust callers; its `Debug` lists keys only.

4. **`hoard_core::api`** (`src/api/mod.rs`, with submodules as size suggests):
   - `pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30)`, used for every
     `send`.
   - `pub struct DeviceToken(String)`: `Debug` prints `DeviceToken(…)`; `as_str()`.
   - `pub enum ClientError` (`Debug`, `Display`, `std::error::Error`):
     `Http(HttpError)`; `Refused { status: u16, code: ErrorCode, message: String }`;
     `Protocol { detail: String }`; `ServerTooNew { server_api: u32 }`;
     `ServerTooOld { server_api: u32 }`; `NotPaired`; `NotAPairingLink`;
     `SecretStore(SecretStoreError)`; `Internal { detail: String }`.
   - A response with a success status is decoded as the operation's type (a body that
     does not decode is `Protocol`; an empty body for `()` operations). Any other
     status is `Refused` with the `ApiError` body's code and message, or, when the body
     is not an `ApiError`, `code: ErrorCode::Unknown` and an empty message (the client
     falls back on the status, server.md "Errors").
   - `pub struct ApiClient { http: Arc<dyn HttpClient>, base: String, token:
     Option<DeviceToken> }`, `Clone`, with a hand-written `Debug` that shows `base` and
     whether a token is held.
     - `pub fn local(http: Arc<dyn HttpClient>) -> ApiClient`: base
       `http://localhost`, no token; `http` is a client bound to the local socket.
     - `pub fn with_token(http, base: String, token: DeviceToken) -> ApiClient`.
     - `pub fn paired(http, base: String, secrets: &dyn SecretStore) ->
       Result<ApiClient, ClientError>`: reads `pairing::token_key(&base)`; none is
       `NotPaired`.
     - `pub fn base(&self) -> &str`.
     - Requests carry `Authorization: Bearer <token>` when a token is held, and
       `content-type: application/json` when they have a body; the base has no
       trailing slash.
     - `pub async fn check_version(&self) -> Result<ServerInfo, ClientError>`: reads
       server-info and compares `api_version` with `hoard_api::API_VERSION`.
     - One `pub async fn` per operation, named by its `operationId` where that reads
       well, taking and returning `hoard-api` types:
       `server_info`, `me`, `change_this_device(DeviceChange) -> Device`,
       `my_devices`, `revoke_my_device(i64)`, `users`, `change_user(i64, UserChange)`,
       `remove_user(i64)`, `devices_of(i64)`, `revoke_device(user: i64, device: i64)`,
       `sharing`, `change_sharing(bool)`, `invite(InviteRequest) -> CodeMade`,
       `device_code() -> CodeMade`, `read_code(&str) -> CodeContents`,
       `use_code(UseCode) -> PairedDevice`, `code_state(i64)`, `withdraw_code(i64)`,
       `item(ItemId) -> Item`, `change_item(ItemId, ItemStateChange) -> Item` (or what
       the server answers), `grid(GridPlace, GridQuery) -> GridRange`, where
       `pub enum GridPlace { All, Inbox, Trash }` maps to `/api/places/<place>/items`
       and the query string is `serde_urlencoded::to_string(&query)`. Check each
       return type against `openapi.json` and the handler.
     - `pub const OPERATIONS: &[&str]`: the `operationId`s these methods call.
       `pub const NOT_HERE: &[(&str, &str)]`: each excluded `operationId` with the slice
       that owns it (`events` → `core-events`; the five upload ones → `core-uploads`).

5. **`hoard_core::pairing`** (`src/pairing.rs`):
   - `pub struct PairingLink { at: String, code: String }` with getters; `Debug` hides
     the code. `pub fn parse(text: &str) -> Result<PairingLink, ClientError>`: trims
     whitespace; the scheme is `hoard`, the host `pair`, the query (read with
     `serde_urlencoded::from_str`) has `at`, an `http://` or `https://` URL, kept with
     any trailing `/` removed, and `code`, 32 hex digits, lowered. Anything else is
     `NotAPairingLink`.
   - `pub fn token_key(base: &str) -> String`: `"device-token " + base`.
   - `pub struct Look { pub server: ServerInfo, pub code: CodeContents }` and
     `pub async fn look(http: Arc<dyn HttpClient>, link: &PairingLink) ->
     Result<Look, ClientError>`: `check_version`, then `read_code`. Uses nothing up.
   - `pub struct Paired { pub client: ApiClient, pub user: User, pub device: Device,
     pub library_name: String }` (Debug safe through `ApiClient`'s) and
     `pub async fn pair(http, secrets: &dyn SecretStore, link: &PairingLink,
     device_name: String) -> Result<Paired, ClientError>`: `check_version`, `use_code`,
     store the token under `token_key(at)`, return a client holding it. A store that
     fails after the code was used is `ClientError::SecretStore`; the device stays
     paired on the server (say so in the doc comment).

6. **`ReqwestHttpClient::unix_socket(path: impl AsRef<Path>) -> ReqwestHttpClient`**
   (`#[cfg(unix)]`): the same settings with `ClientBuilder::unix_socket` (no reqwest
   feature needed in 0.13.5). Add a case to an existing reqwest test file showing a
   request reaches a Unix-socket server (the real hoard-server test covers it too).

7. **`crates/hoard-dev`**, a binary crate `hoard-dev` (the developer command-line
   client; never shipped). Depends on `hoard-core` (feature `reqwest`), `hoard-api`,
   `clap`, `serde`, `serde_json` (workspace).
   - Global options: `--socket <path>` (the owner, over the local socket) or
     `--server <base URL>` (a paired device; its token from the store); `--store <path>`,
     default `$XDG_CONFIG_HOME/hoard-dev/tokens.json`, else `$HOME/.config/…`.
   - `FileSecretStore` (in the crate): a JSON object of key to secret, written whole to
     a temporary file created with mode 0600 and renamed over the old one; the
     directory made if missing. `Debug` lists keys only.
   - Commands, each one call printed as pretty JSON on standard output: `info`,
     `look <link>`, `pair <link> --name <device>` (uses the link's `at`, no `--server`
     needed; prints the user, device and library, never the token), `me`,
     `device-change [--name] [--shows-sensitive <bool>]`, `devices`,
     `revoke-device <id>`, `users`, `user-change <id> [--name] [--role]
     [--sensitive-granted <bool>]`, `user-remove <id>`, `user-devices <id>`,
     `user-revoke-device <user> <device>`, `sharing [on|off]`, `invite <name> <role>`,
     `device-code`, `code-state <id>`, `withdraw-code <id>`,
     `items <all|inbox|trash> [--offset] [--limit] [--order] [--until]`, `item <id>`,
     `item-change <id> [--inbox <bool>] [--sensitive <bool>] [--trashed <bool>]`.
   - A `ClientError` prints to standard error and exits 1. Every call goes through
     `Core::block_on`.
   - Tests: clap's `Cli::command().debug_assert()`; `FileSecretStore` round trip, mode
     0600, and `Debug` without the secret.

8. **Tests in `hoard-core`.**
   - Unit tests: link parsing (good link, upper-case code, trailing slash, wrong
     scheme, missing or bad `code`, `at` not http); error decoding (an `ApiError` body,
     a non-JSON error body, an undecodable success body) with `MemoryHttpClient`
     scripted routes; `check_version` both ways; `Debug` redaction; the runtime cases.
   - `tests/api_client.rs` as the acceptance checks describe: open
     `hoard_server::Server` on a scratch directory (`local_only: false, port: 0`), fix
     its addresses to `http://127.0.0.1:<port>` as `TestServer::sharing` does, run it on
     the test's runtime, reach the socket with `ReqwestHttpClient::unix_socket` and TCP
     with `ReqwestHttpClient::new()`. Add an item through `hoard_server::items` as
     `TestServer::add_item` does, for `item`, `change_item` and `grid`. The test bodies
     await `ApiClient` directly on the test's tokio runtime; one test goes through
     `Core::run`.
   - `tests/operations_cover_the_api.rs`: the OpenAPI coverage check.

9. **Documents**, in the same pull request: core.md's workspace table gains
   `hoard-dev`; core.md's "What lives in the core" names the API client's module and
   "Platform seams" the `SecretStore` trait (both written in this plan's commit, check
   they match what was built); server.md's "Errors" or core.md says how the client
   reads an error. `cargo xtask check` output pasted into the State section.

## Decisions made here

All four by the owner, 2026-12-09, through the question tool, each the recommended
option:

- A core task that panics becomes a typed `Internal` error for its caller, carrying the
  panic's message (core.md, "Async functions and the runtime"; design README's open
  question narrowed to the listener).
- The API client is Rust-only in this slice; Kotlin reaches the server through
  view-models, and `vm-libraries` settles how `hoard-api` types cross the bindings
  (core.md, "What lives in the core").
- The developer CLI keeps tokens in a JSON file of mode 0600 in its own config directory
  (core.md, "Platform seams").
- `serde_urlencoded` 0.7.1 builds grid query strings and reads pairing links
  (dependencies.md, Core table).

## State

Approved by the owner, 2026-12-09. Built, steps 1 to 9; `cargo xtask check` passes, the Android step included (2026-12-09).

finish-slice, 2026-12-09:
1. Acceptance checks: all ticked. The orchestrator's `cargo xtask check` passed every
   step (strings, openapi, fmt, clippy, test, deny, android; slices skipped off main).
   The `hoard-dev` run was made in the build container against `hoard-server serve
   --local-only` on a scratch library: `info`, `sharing on`, `device-code` over the
   socket; `look`, `pair --name dev`, `--server <at> me`, `items all` over TCP at the
   Tailscale address the link carried; a second `pair` printed `refused with 410
   (CodeUsed)` and exited 1; `tokens.json` was `-rw-------`.
2. Check command: passed.
3. Scope: every changed file is named by the plan. Departures the implementer reported,
   accepted: `change_item` returns `()` (the server answers 204); `OPERATIONS` holds the
   real operationIds; `ApiClient::anonymous` (crate-private) for pairing; `json_body`
   returns a `Result`; the runtime also enables IO (reqwest needs it); `hoard-dev` is
   Unix-only.
4. Documentation: core.md and dependencies.md match the code. No decision record: the
   owner's four choices were the recommended options, uncontested.
5. Review (large model) done. Defects, sent to the implementer:
   - D1. `tests/api_client.rs` does not call each operation both ways, as the second
     acceptance check reads. Over TCP the paired device (the owner's) calls every
     operation in `OPERATIONS`; over the socket the owner calls every one except
     `use_code` (needs no peer) and `revoke_my_device`, which over the socket asserts the
     local device's refusal, `permanent`.
   - D2. `pairing::parse` accepts an `at` that is not a URL (`http://` alone) or one
     carrying a query or fragment. Require a non-empty host after `://` and refuse `?`
     and `#` in `at`; unit tests for each.
   - D3. Case: the scheme and host of `at` keep their case, so a mixed-case link stores
     the token under a key `--server` cannot find; and `HOARD://PAIR?…` is refused
     though URL schemes ignore case. Lower-case `at`'s scheme and host (not its path);
     match the `hoard://pair?` prefix without regard to case; unit tests.
   - D4. core.md's "Async functions and the runtime" snippet shows `run` returning
     `T`; bring it to `Result<T, TaskFailed>` and the example method's error with it.
   - D5. tokio's `net`, `io-util` and `macros` became unconditional in `hoard-core`, so
     the Android library links them; gate each on the feature or test that needs it
     (`reqwest`, `http-testing`, dev-dependencies) and keep only what the runtime needs
     unconditional.
   Hardening and tests, filed as issues: see the close-out commit.

Not verified: the Android app on a phone with tokio now linked; `hoard-dev`'s default
store path (every run used `--store`).

## Next step

Orchestrator: D1 to D5 are fixed (2026-12-09) and `cargo xtask check` passes; re-check the diff of the fix commit and close the slice.
