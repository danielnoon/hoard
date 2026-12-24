# Slice: core-address-choice

- Track: pairing-addresses, milestone M2
- Design areas: [auth.md](../design/auth.md#proving-the-library) (Proving the library, Choosing an address), [core.md](../design/core.md#addresses) (A library's addresses; `ShellConnection`; Listeners), [dependencies.md](../design/dependencies.md)
- Issues taken: #77 (the stream retries at once when the platform says the network changed)
- Model: large. The hardest decision is the rule that no token goes to an address that has not passed, held while requests, the stream and a change of network overlap.

## Goal

A paired library is reached at whichever of its addresses proves to be it, chosen again when that stops being true, and its token goes nowhere else.

## Acceptance checks

The proof:

- [ ] The core computes the fixed vector in auth.md, and passes a real server's answer to a random challenge. A challenge is 32 bytes from the operating system and never used twice.
- [ ] An address passes only on a matching proof (compared in constant time), or, for `https://`, on the library's ID from `server-info` (any answer, for a library with no ID kept).

No token before a pass (a recording client that fails the test if an `Authorization` header reaches an address that has not passed since the last choice began):

- [ ] It holds at start, after a failed connection, after `network_changed()`, when another Hoard with another library answers at a kept address, and when one that claims this library's ID does.
- [ ] A media request made while no address is chosen carries no token.

Choosing:

- [ ] Many requests at once make one choice. A choice under way when the network changes is thrown away and made again; what waited for it gets the new one.
- [ ] A request that cannot connect makes the address be chosen again and is sent once more there; one that runs out of time makes it be chosen again and is not sent again.
- [ ] A 401 at a plain-HTTP address is not believed by itself: the address is chosen again. If one passes, the request is sent once more there, and a 401 to that one is believed. If the library no longer knows this device, the request fails as a 401 does. If nothing answers, it fails as no answer. So another machine's 401 never ends a connection. A 401 at an `https://` address is believed at once.
- [ ] No address passed, none was held back, every one answered or ran out of time, and one gave the library's own ID with a proof that does not match: the shell is `Ended { DeviceRevoked }`; `network_changed()` and a new `HoardCore` choose again, and the shell connects if an address then passes. A library with no ID kept is `Retrying` in the same case.
- [ ] Anything else that does not pass (another ID, no `prove`, not Hoard, an error) is `Retrying`, with `held_back` naming what the gate held back at that choice; each retry chooses again.
- [ ] `network_changed()` while `Retrying` tries at once (#77). While connected, a choice of another address opens the stream there; of the same address, leaves the stream alone.

After a choice:

- [ ] `LibraryEntry.address` is the chosen one, announced to the libraries' listeners, with no write to `libraries.json`.
- [ ] A grid's thumbnails and a viewer's files are given again with the new address through their listeners, with nothing read again for it.
- [ ] `me`'s addresses are merged into those kept and saved: the library's order first, then the earlier ones it did not name, most recently named first, eight at most; an empty list or an address that is no base URL changes nothing. A library with no ID keeps its one address.
- [ ] An upload that fails to connect goes on at the newly chosen address from the server's offset.
- [ ] `answered(url, 401)` from the app chooses again and is not taken as the library answering. An answer from an address that is not the chosen one makes the next attempt come at once, by the stream's present rule for that, and does not show `Connecting`.
- [ ] Pairing again revokes the replaced device at whichever address, of its entry's and the new link's, proves itself with the old token; a second server that claims the same ID is sent no token (slice 2's test, extended).

## Out of scope

- The Android gate, the network callback, the pages, cache keys that do not name the address: `android-addresses`.
- `hoard-dev --server`: the developer names the address, and it is asked with the token as before.
- Players already given an address: auth.md accepts what they send until they are given it again.
- HTTPS pinning (#302); a proof at pairing.
- GNOME's own network monitor calling `network_changed()`: its library is on the local socket.

## Plan

1. **Dependencies**, `hoard-core`: `blake3` (decision 0080; check the version again) and `getrandom` 0.4.4, both already in `Cargo.lock` through the server. Record in dependencies.md with the date.
2. **`addresses.rs`**, the proof: `fn proof(token, challenge) -> blake3::Hash`; `async fn prove(http, address, device_id, token, library_id) -> Result<Asked, ClientError>`, `Asked::{ Passed, NotKnownHere, NotThisLibrary }`, all through `ApiClient::anonymous(..).within(ASK_LIMIT)`. `choose` is slice 2's, with this as its question; `NotKnownHere` is kept apart in `Choice.failures`.
3. **`route.rs`** (new): `Route`, one for each library and device, kept in `Shared` by `Key`; it is the only thing that hands out an address together with a token.
   - `async fn current(&self) -> Result<Passed, ClientError>`: the chosen address, or a choice, one at a time and shared by all who wait. `Passed { address, epoch }`.
   - `fn doubt(&self, epoch)`: the address of that epoch is no longer trusted; ignored for an older one, so many failures of one address make one new choice. `fn network_changed(&self)`: voids the choice, the one under way included, and starts another.
   - `fn watch(&self) -> watch::Receiver<Epoch>`: each completed choice.
   - `fn peek(&self) -> Option<Passed>` for media requests; with `None` the request names the last address and carries no token.
   - None passed is `ClientError::NoAnswer { detail, asked, held_back }`, read everywhere `Http(Connect)` is read as no answer. No longer paired is `Refused { status: 401, code: Unauthenticated }`, so every view-model's present handling of a 401 stands.
4. **`ApiClient`**: its base and token become `Fixed` (the local socket, `with_token`, anonymous) or `Routed(Arc<Route>)`. `exchange_request` and `events` resolve the address last, put the token on only then, and tell the route of `Connect`, `Timeout` and 401. The one resend, after `Connect` or after a 401 that another choice followed, is here; both mean the library did nothing with the request.
5. **`events`**: a stream that ends its body by the idle limit doubts its address; the read loop also waits on the route's `watch` and reopens on another address. A new `Connection::Unpaired { error }`, for a 401 through a route: published as the shell's `Ended { DeviceRevoked }`, but the stream's task waits for the network to change instead of returning, so its subscribers stay.
6. **`libraries`**: `Shared::client` gives a routed client; `HoardCore::network_changed()` (exported, sync) for every live route; the entry's address after a choice; the merge in a method the shell's `read_me` calls; `answered`: as the acceptance check says. `forget`: "no longer paired" counts as revoked. A replaced device is revoked through a short-lived route of its own over its entry's addresses, then the new link's, asked for a proof with the old device's ID and token, the gate asked first as for any choice.
7. **Grid and viewer**: a follower of the route's `watch` rewrites the address and token of the requests they hold (`ApiClient::readdress(&mut HttpRequest)`), a change being announced as any other.
8. **`shell`**: `ShellConnection::Retrying { next_attempt_in_ms, held_back }`.
9. **Test doubles**: `http::testing` gets `proof_answer(token, library_id, request_body) -> String`, exported with the feature, so scripted servers in Rust and Kotlin can pass; the scripted servers of paired-library tests answer `prove` with it. The Android app's Kotlin follows only as far as it needs to build and pass (`Retrying`'s new field, `Doubles.kt`).
10. **Documents**: auth.md, core.md, dependencies.md and interaction.md's list to what the code does; auth.md and core.md hold the owner's decisions already. tooling.md's rule on time holds: the choice's tests use the paused clock or a client whose answers the test holds.

Tests to run, one at a time under `timeout`: `cargo test -p hoard-core --lib`, `--test libraries`, `--test shell`, `--test events`, `--test grid`, `--test viewer`, `--test upload_queue`, `--test uploads`, `--test sharing`, `--test api_client`; `cargo test -p hoard-dev`; clippy for `hoard-core` (with and without default features) and `hoard-dev`. GNOME's and Android's builds are CI's.

## Decisions made here

By the owner, 2026-12-23, with this plan:

- The 401 rule ([decision 0093](../decisions/0093-a-401-is-believed-from-an-address-that-just-proved-itself.md)), in auth.md and core.md.
- `getrandom` 0.4.4 in `hoard-core`, over rand and over asking each platform.
- A replaced device's token may go to any address that proves itself with it: its entry's, then the new link's (core.md, `look` and `pair`).

## State

Approved by the owner, 2026-12-23. All ten steps are built. The core's tests are in
`src/route/tests.rs`, `tests/addresses.rs` and `tests/libraries.rs`. The Kotlin was read
and not built: Android's and GNOME's builds are CI's.

## Next step

The orchestrator's checks: the core's tests rerun and pass; a refused connection counts as asked, as built. The review on the extra-large model is done (2026-12-23). To fix, each with its test, then report:

1. **Held media requests keep the token once a choice begins or fails.** `Route::watch` tells its followers when a choice begins as well as when an address passed (its value is `None` while nothing is in use), and `readdress` takes the token off a held request while nothing is in use, leaving its address. When an address passes both are given again. A thumbnail or file handed to an app is so never one that carries the token to an address that is not in use. `moved` in `events` ignores `None`. core.md says it.
2. **A late 401 to a request without a token must not start choice after choice.** With 1, an app may send such requests during a choice, and the library itself answers them 401. `answered(url, 401)` doubts the address only when it passed more than 10 seconds ago (a named constant, tested on the paused clock); it never counts as an answer.
3. **"No longer paired" is not for good in the upload list and the grid either.** `wait.rs`: rows waiting for their item keep waiting through `Connection::Unpaired` and settle when the stream is back. `DeviceRevoked` of a sending row and of a grid's read can be retried. A client with one fixed address ends as before.
4. **A refusal of the stream by another machine ends it for good.** Over a route and plain HTTP, a final 4xx other than 401 has the address chosen again and the stream tried again; it is `Ended` only when the address then chosen refuses it too, with no stream open between. As decision 0093 has it for a 401. core.md, "It stops only on".
5. **The merge** never drops the address in use: when eight others would push it out, it takes the last place. auth.md and core.md say it.
6. **A replaced entry with no ID** is revoked through a route that has the new library's ID, so that an `https://` address must give it.
7. **A panic in the choosing task** (a gate's or a client's) ends the choice as failed, so that who waits is told.
8. The module comment of `api/mod.rs` ("does no retrying").
9. Tests that do not show their check: nothing is read again when a grid and a viewer are given another address (look at the network's log); a library with no ID keeps its one address through a `me`; `HoardCore::answered` from an address not in use does not show `Connecting`; every route test asserts its list of leaked tokens, and the fake network voids what passed when the network changes, not at the next `prove`.

Left as it is: `network_changed()` called faster than a choice can end holds the choice off; the Android app calls it only for a real change.
