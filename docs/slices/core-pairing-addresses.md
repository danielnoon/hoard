# Slice: core-pairing-addresses

- Track: pairing-addresses, milestone M2
- Design areas: [auth.md](../design/auth.md#pairing) (Pairing, Choosing an address), [core.md](../design/core.md#addresses) (Platform seams: the per-device store and a library's addresses; Bindings: `pairing_link`, `state`, `look`, `pair`), [server.md](../design/server.md#listening) (the addresses reported)
- Issues taken: none (#298 closes with `android-addresses`)
- Model: large. The hardest decision is the choice among addresses asked at once: its timing, which failure speaks for all of them, and that no token goes anywhere new.

## Goal

A pairing code names every address of its library, and a device pairs over whichever it can reach, keeping the library by its ID with all of them.

## Acceptance checks

Server:

- [x] A link is `hoard://pair?to=<address>&to=<address>&code=<code>`, one `to` for each address `GET /api/sharing` reports, in its order, and has no `at`; for an invite, an add-a-device code and `hoard-server invite`.

The link in the core:

- [x] `pairing_link(text)` gives the normalized addresses in the link's order, a repeated one once, the first eight at most; `OlderLibrary` for a link with a good code, `at` and no `to`; `None` for anything else, a link with any `to` that is not an `http` or `https` base URL included.
- [x] `look` and `pair` of an older link are `UpdateServer`, with no request sent.

Choosing (unit tests on the paused clock, with a client whose answers the test holds):

- [x] Every address is asked at once. The earliest-listed that passes within 1 second of the first pass is chosen; a later-listed one is chosen once that second is over; at once when every address before it has already failed.
- [x] An address that has not answered in 3 seconds has not passed, and with none passed the answer comes no later than 3 seconds.
- [x] An address the gate holds back gets no request of any kind, and is named in `held_back`. A gate that fails holds its address back.
- [x] What `look` and `pair` fail with when none passed: `UpdateApp` or `UpdateServer` when an address answered with another API version (the first listed such); else `NoAnswer` when an address was held back or none answered; else the first listed answer's own failure (`Unreadable`, `Failed`). `NoAnswer` carries `asked` and `held_back`, in the link's order.
- [x] An answer to `server-info` whose `library_id` is not 32 lowercase hex characters does not pass, and is `Unreadable`.

Pairing (against real servers over loopback, `tests/libraries.rs`):

- [x] With a link naming a dead address first and the server's second, `look` gives the library's ID and the address that answered, and `pair` pairs; the entry's `id` is the library's ID, `address` the one that answered, `addresses` every address of the link in order. The dead address alone is `NoAnswer`.
- [x] Pairing again a library listed by its ID replaces its entry in place and its token, and revokes the old device. Pairing one listed without an ID, at an address the link names, does too: the entry takes the new id, what `kept.json` held moves to it, and the token under the old key is gone. `CodeLook.replaces` named that entry beforehand, and is `None` for a library not listed.
- [x] The old device's token is sent only to the address the old entry was using, never to an address known only from the new link (a test with a second server that claims the same ID and records what it is sent).
- [x] `libraries.json` is written as version 2. A version 1 file loads with every library kept at its one address, its token found and `active` the same, and is not rewritten until a change. A damaged file and an unknown version are set aside as now.
- [x] A failed save after the code was used leaves the entries and the tokens, under both keys, as they were.

Clients:

- [x] `hoard-dev look` prints the address that answered and the library's ID; `hoard-dev pair` keeps the token for every address the link names, so `--server` takes any of them.
- [ ] The Android app builds, its host tests pass, and it pairs from a `to` link; what it does about several addresses beyond that is `android-addresses`.

## Out of scope

- The proof, choosing an address for a library already paired, merging the addresses in `me`, `network_changed()`, `ShellConnection.held_back`: `core-address-choice`. Until then a paired library is used at the address it was paired over, and after a restart at the first it keeps.
- Proving the old address before the old device is revoked: `core-address-choice`.
- The Android gate, prompt order and pages (No answer naming every address, `replaces` on the confirmation): `android-addresses`.
- A gate on the desktop: none is needed.
- Proving a library at pairing (auth.md: a new device has no token yet).

## Plan

1. **Server**, `api/codes.rs`: `link(addresses: &[String], code)`; `first_address` becomes `addresses(&state)`, refused `not_sharing` when empty. Update the doc comments, the `CodeMade.link` description in hoard-api and `openapi.json`, and the server's tests that take a link apart (`tests/pairing.rs`, `tests/binary.rs`). A test with two addresses through `Sharing::fix_addresses`.
2. **`hoard_core::pairing`, the link.** `PairingLink { addresses: Vec<String>, code }`, `addresses()` in place of `at()`; `parse` reads pairs (`serde_urlencoded` into `Vec<(String, String)>`), ignores keys it does not know, wants exactly one `code`. `ClientError::OlderLink` for `at` without `to`; `PairingError::UpdateServer` from it. Exported, in place of `pairing_link_address`: `pairing_link(text: String) -> Option<LinkRead>`, `enum LinkRead { Addresses { addresses: Vec<String> }, OlderLibrary }`.
3. **`hoard_core::addresses`** (new, `src/addresses.rs`): the choice, which `core-address-choice` uses again with the proof as its question, so it knows nothing of pairing.
   - `#[uniffi::export(foreign)] #[async_trait] pub trait AddressGate: Send + Sync { async fn may_ask(&self, address: String) -> Result<bool, ListenerError>; }`: a `Result` for the reason core.md gives in "A listener that throws".
   - `pub(crate) const ASK_LIMIT: Duration` (3 s), `PREFER_WITHIN` (1 s), `pub const MOST: usize = 8`.
   - `pub(crate) async fn choose<T, F, Fut>(addresses: &[String], gate: Option<&dyn AddressGate>, ask: F) -> Choice<T>` where `F: Fn(String) -> Fut`, `Fut: Future<Output = Result<T, ClientError>>`. `Choice<T> { chosen: Option<(String, T)>, failures: Vec<(String, ClientError)>, held_back: Vec<String> }`, both lists in the listed order; `asked()` is every address not held back. One future per address runs its gate, then its question, all within `ASK_LIMIT` of the start; run them together in one task (no `spawn`; a new dependency is not needed: tokio's `JoinSet` wants `'static`, so poll a `Vec` of pinned futures by hand or make the futures `'static` with owned clones, whichever reads better). Dropping what is left when one is chosen cancels its request. A limit that passes is `ClientError::Http(HttpError::Timeout)`.
4. **A time limit per client**: `ApiClient` gains a private `limit: Duration`, `REQUEST_TIMEOUT` unless `pub(crate) fn within(self, limit) -> ApiClient` sets it, used in `exchange_request`.
5. **`pairing::look` and `pair`** take `gate: Option<&dyn AddressGate>` and go through `choose` with `ApiClient::anonymous(http, address).within(ASK_LIMIT).check_version()`, the `library_id` checked there; then `read_code` or `use_code` at the chosen address under the usual limit. A failure is `Unpaired { error: ClientError, asked: Vec<String>, held_back: Vec<String> }`, by the order of the acceptance check; `PairingError: From<Unpaired>`, `PairingError::NoAnswer { detail, asked, held_back }`. `Look` gains `address`; `Paired` becomes `{ address, library_id, token: DeviceToken, user, device, library_name }`: `pair` no longer keeps the token, its caller does, and `CapturedToken` goes. A use whose answer is lost is not tried at another address.
6. **`libraries`**:
   - `token_key(id)`: the library's ID, or the base for an entry without one; the key's text is as it was. `ApiClient::paired(http, base, secrets)` becomes `paired(http, base, key_id, secrets)` or its callers read the token themselves, whichever changes less.
   - `HoardCore::new` gains `gate: Option<Arc<dyn AddressGate>>`, last, with UniFFI's `default(gate = None)` so Kotlin's calls stand; Rust callers pass `None`.
   - `Entry` keeps `library_id: Option<String>`. `LibraryEntry` gains `addresses: Vec<String>` (empty for the bundled library); `address` is the one in use, or the first. `id` is as core.md says. `CodeLook` gains `library_id` and `replaces: Option<String>`.
   - Requests go to `record.address`, never to `record.id`: find every use of an id as a base.
   - Which entries a pairing replaces: the one with the same `library_id`, and every one without an ID whose address the link names. The new entry takes the place of the first listed; the others go, with their tokens and `kept.json` entries. `kept.json`: the entry with the same ID keeps its own, else the first replaced one's moves (`Kept::rename(old, new)`, one write). `CodeLook.replaces` is the first listed.
   - Order under `commit_lock`: set the new token, commit the entries, then remove old keys and move `kept`, best effort. A failed commit restores the token that was under the new key.
   - Each replaced device is revoked, detached and best effort, by a client at the replaced entry's own `address` with its own token.
7. **`libraries/store.rs`**, version 2: `StoredLibrary { library_id: Option<String>, addresses: Vec<String>, name, user_name, device_name, device_id, role }`, `active` the entry's `id`. Version 1's shape (`base`) is a private type converted on load; `filestore::load`'s version check admits both. A version 2 entry with no address is dropped.
8. **`hoard-dev`**: as the acceptance check says; the token under `token_key(address)` for each of the link's addresses, since `--server` names an address and the tool keeps no list of libraries.
9. **GNOME**: `HoardCore::new`'s new argument, and the link in `qr.rs`'s test, now with two addresses so that a real link's length is what is tested.
10. **Android**, only what keeps it building and behaving as before: a Kotlin helper `linkAddress(text)` beside `Pairing`, the first of `LinkRead.Addresses`, in place of `pairingLinkAddress`; "is this a link" is `pairingLink(text) != null`, so an older library's link goes through to `look`, whose `UpdateServer` has its page; `redactedLink` writes the `to` form with every address and no code; the fields added to `CodeLook`, `LibraryEntry` and `NoAnswer` in tests; test links in the `to` form. Generated bindings are not committed.
11. **Documents**: core.md, auth.md and server.md already say this; correct what the code made different (the gate's signature, `LinkRead`, that several entries can be replaced, eight at most from a link too) and what core.md says of the developer client.

Tests to run, one at a time under `timeout`: `cargo test -p hoard-server --test pairing`, `--test binary`; `cargo test -p hoard-core --lib pairing`, `--lib addresses`, `--lib libraries`, `--test libraries`, `--test api_client`, `--test sharing`, `--test shell`; `cargo test -p hoard-dev`; clippy for `hoard-server`, `hoard-core`, `hoard-dev`. GNOME's and Android's builds are CI's.

## Decisions made here

By the owner, 2026-12-23, with this plan:

- The first eight addresses of a link are used (auth.md, Pairing).
- Pairing again replaces every entry the link matches, not one (core.md, `look` and `pair`).
- A replaced device's token is sent only to its own entry's address (core.md, `look` and `pair`).

## State

Approved by the owner, 2026-12-23.

Steps 1 to 11 are built and committed, 2026-12-23. The tests and lints the plan names pass
locally. Android and GNOME were changed and not built here: their builds and tests, and
the last acceptance check, are CI's.

## Next step

Push, read CI's run (the `android` and GNOME parts above all), then review.
