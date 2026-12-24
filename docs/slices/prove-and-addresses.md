# Slice: prove-and-addresses

- Track: pairing-addresses, milestone M2
- Design areas: [auth.md](../design/auth.md#proving-the-library) (Proving the library, The API), [server.md](../design/server.md#http-api) (HTTP API, Database access, Where code goes), [core.md](../design/core.md) (What lives in the core)
- Issues taken: none (#298 closes with `android-addresses`)
- Model: large. The hardest decision is the proof: a security check of Hoard's own, where a slip (a key an outsider can compute, an answer that tells known devices from unknown in its shape, a token sent with the request) is silent.

## Goal

A running server gives its library's ID, proves to a paired device that it is that device's library without the token being sent, and tells a device every address it can be reached at.

## Acceptance checks

- [x] `GET /api/server-info` answers `library_id`, equal to the ID in the library's database, the same after a restart.
- [x] `POST /api/prove` with a paired device's ID and a challenge, with no credential, answers `library_id` and the proof a test computes by itself from the device's token.
- [x] The answer for an ID no device has, for a removed device and for the local device is 200 of the same shape. Its proof equals neither the removed device's old proof nor a hash keyed by anything the answer or the request holds; it is the same for the same question asked twice of one running server, and differs after a restart.
- [x] Two challenges give two proofs, and two devices give two proofs for one challenge.
- [x] A challenge that is not 64 hex characters, a missing field and an unknown field are 400 `invalid_request`.
- [x] `prove` does not mark the device as seen, and is declared `security(())` in the OpenAPI document.
- [x] `GET /api/me` answers `addresses` equal to `GET /api/sharing`'s while the listener is open, for a viewer too, and empty over the socket while it is closed.
- [x] A pairing code's link is as it was (`at`, one address): its existing tests pass unchanged.
- [x] `ApiClient::prove` sends no `Authorization` header, even from a client that holds a token.
- [x] `hoard-dev prove <device> <challenge>` prints the answer.
- [x] One fixed vector (token, challenge, proof) is written out in a test, for the core to be held to in `core-address-choice`.

## Out of scope

- The link with `to`, and anything the core does with `library_id` or `addresses`: `core-pairing-addresses`.
- Computing or checking a proof in the core, and BLAKE3 there: `core-address-choice`.
- Rate limits on `prove` (auth.md: none), HTTPS with a pinned certificate (#302), other addresses (#51).
- Raising `API_VERSION`: these are additions; an older app reads the new answers as before.

## Plan

1. **`hoard-api`** (`src/lib.rs`), doc comments on everything, since they become the document's:
   - `ServerInfo.library_id: String`, required: "The library's identity, 32 lowercase hex characters, the same whatever address it is reached at."
   - `Me.addresses: Vec<String>`, required: as `Sharing.addresses`.
   - `ProveRequest { device: i64, challenge: String }` (`deny_unknown_fields`) and `Proof { library_id: String, proof: String }`, both 64-hex fields described as such.
   - `pub const PROOF_LABEL: &[u8] = b"hoard library proof v1";`, documented with the whole rule: proof = BLAKE3 keyed hash, key = BLAKE3 hash of the token's 32 bytes, input = `PROOF_LABEL` then the challenge's 32 bytes. hoard-api gains no dependency.
   - Fix every place that builds or fakes a `ServerInfo` or `Me` (grep `library_name` and `sees_sensitive` in `crates/` and `android/`, JSON literals in tests included).
2. **`hoard_server::auth`** (`src/auth.rs`), beside `Token`, reusing `decode_hex` and `write_hex`; unit tests beside the existing ones:
   - `Challenge([u8; 32])` with `parse(&str) -> Option<Challenge>`.
   - `proof(key: &[u8; 32], challenge: &Challenge) -> String` (64 lowercase hex): `blake3::Hasher::new_keyed(key)`, the label, the challenge.
   - `StrangerKeys`: 32 random bytes in an `Arc`, `generate() -> Result<_, getrandom::Error>`, `key(device: i64) -> [u8; 32]` = keyed hash of the ID's little-endian bytes under the secret. `Clone`; `Debug` never shows the secret, as `Token`'s does not.
   - The fixed vector lives in a unit test here: token `00` × 32, challenge `11` × 32. Work its expected value out once outside the function under test (blake3 called by hand in a scratch program) and write it as a literal.
3. **`accounts::devices`**: `token_hash(connection, device_id) -> rusqlite::Result<Option<[u8; 32]>>`; `None` for no such device and for the local device, whose hash is NULL.
4. **`hoard_server::api::prove`** (new module, `src/api/prove.rs`), as `codes::read` is written: `POST /prove`, `operation_id = "prove"`, tag `pairing`, `security(())`, `Body<ProveRequest>`. Parse the challenge (else `invalid_request`), read the hash with `Database::read`, `unwrap_or_else` the stranger key, answer. One path for both cases: no branch in status, shape or logging. Register it in `api::routes()` after the codes.
5. **State**: `AppState` gains `library_id: Arc<str>` and `strangers: StrangerKeys`; `Server` holds both from `Server::open`, so `Server::state()` and `run` share one secret. `library_id` comes from `Identity`. A failing random generator is a new `StartError::Random`, with no `ServeFailure` of its own. The two `AppState` literals in `api/mod.rs`'s tests follow.
6. **`account::me`** takes `State<AppState>` and fills `addresses` from `state.sharing.state().addresses`; `server_info` fills `library_id`.
7. **`hoard-core`**: `ApiClient::prove(&self, request: ProveRequest) -> Result<Proof, ClientError>` in `api/calls.rs`, `"prove"` in `OPERATIONS`. It sends through a copy of the client with no token and no `answers`, so no caller can send the token by it. Exercise it in `tests/api_client.rs` beside `read_code`, and unit-test in `api/tests.rs` that a client holding a token sends no `Authorization` header.
8. **`hoard-dev`**: `Command::Prove { device, challenge }`, as `Command::Me` is written, printing the answer's JSON.
9. Run `cargo xtask openapi` (a generator, light) and commit `openapi.json`.
10. **Integration tests**, `crates/hoard-server/tests/prove.rs` for the proof checks (compute the expected proof with `blake3` directly from the token's text, not with `auth::proof`), `tests/api.rs` for `library_id`, `tests/auth.rs` or `tests/sharing.rs` for `addresses`. For the restart check see how `tests/binary.rs` or `TestServer` reopens one library.
11. **Documents**: auth.md and server.md already describe this. Add to server.md's "Where code goes" the `api::prove` module and what `auth` now holds; to auth.md the label's text, so another client can be written from it, and that the local device is answered as an unknown one; to core.md `ApiClient::prove` and `hoard-dev prove`. Correct whatever else disagrees with the code.

Tests to run: `cargo test -p hoard-api`; `cargo test -p hoard-server --lib auth`, `--test prove`, `--test api`, `--test auth`, `--test sharing`, `--test pairing`; `cargo test -p hoard-core --test api_client --test operations_cover_the_api`, `--lib api`, `--lib shell`, `--test libraries`; clippy for the crates changed. One command at a time, under `timeout`, with no second build running: other sessions build on this machine.

## Decisions made here

None beyond the design's (decision 0080).

## State

Approved by the owner, 2026-12-23.

Built: every step of the plan. The tests the plan names and clippy for the four changed
crates pass. `a_paired_device_over_tcp_calls_every_operation` (`api_client.rs`) failed once
with a connection reset at the first request after the test closes and reopens the
listener, and not in 600 later runs; the cause is not established.

## Next step

CI on the head commit, then close out. Checked 2026-12-23: every acceptance check shown by its
test, scope matches the plan, documents match. Reviewed on the extra-large model: no defect;
two missing tests added (`prove` with a token leaves the device unseen; `hoard-dev prove`
parses, a negative ID too), not reviewed again. Dropped: new required fields with no version
bump, which decision 0080 accepts (an older library cannot be used).
