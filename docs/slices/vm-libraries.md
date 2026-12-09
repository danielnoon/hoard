# Slice: vm-libraries

- Track: core-client, milestone M1
- Design areas: [interaction.md](../design/interaction.md#libraries-and-pairing) (what the
  screen needs), [core.md](../design/core.md) (bindings, platform seams, listeners),
  [auth.md](../design/auth.md#pairing), [android.md](../design/android.md) only for how the
  JVM test runs
- Model: medium. The hardest decision left to the implementer is the shape of the first
  exported object and its async calls under UniFFI 0.33.0, which core.md's patterns and
  this plan fix; the rest follows `hoard_core::api` and `hoard_core::pairing`.

## Goal

The core holds the paired libraries and the active one, kept on the device between
uses, and pairs from a link after showing what the code carries; it is exported to
Kotlin as the first view-model, its listener safe against a Kotlin exception, and a
JVM test drives it from Kotlin.

## Acceptance checks

- [x] `cargo xtask check` passes, the Android step included, with the new JVM test.
- [x] Rust tests against a real `hoard-server` (`tests/libraries.rs`, through
  `tests/support`):
  - `look` on a device code's link gives the library's name, its address, the user's
    name and role, and the code is still usable; `pair` adds the library, makes it
    active, keeps its token under `pairing::token_key`, and the listener receives the
    new state;
  - a second `HoardCore` made on the same store directory and secret store lists the
    same libraries, the same one active;
  - `rename_this_device` changes the device's name on the server (`me`) and in the
    list; `switch` makes another library active; `forget` of a reachable library
    revokes its device (its token then gets 401), removes the token and the entry,
    and reports it was revoked; `forget` of an unreachable one removes them and
    reports it was not;
  - `look` and `pair` map a used code to `Used`, a withdrawn or unknown one to
    `NotAHoardCode`, text that is not a link to `NotAHoardCode`, and a dead address to
    `NoAnswer`; an expired code to `Expired` and a server of another API version to
    `UpdateApp` or `UpdateServer` (scripted with `MemoryHttpClient`).
- [x] The bundled library (desktop): a `HoardCore` made with a client bound to a
  server's local socket lists it first, named from the server's information, with no
  token kept; it cannot be forgotten (`CannotForget`); `rename_this_device` renames the
  local device.
- [x] A listener whose method returns `Err` is not called again and the others still
  are (Rust test).
- [x] JVM test (`android/app/src/test/...`, run by `cargo xtask android`): Kotlin
  implements `HttpClient` with canned answers for `server-info`, `codes/read` and
  `codes/use`, and `SecretStore` in memory; it makes a `HoardCore`, calls the
  suspend functions `look` and `pair`, and sees the paired library in `state()`; a
  listener that throws `IllegalStateException` is called once and then no more, while
  a second listener receives every change, and the test's JVM does not crash.
- [x] The store file is written whole (temporary file and rename) and a store
  directory with a damaged file starts with no libraries rather than failing (unit
  test).

## Out of scope

- Share With Other Devices (the listener switch, add-a-device codes): `vm-sharing`,
  the next slice (owner, 2026-12-09).
- Inviting another person, the list of devices, revoking another: M3.
- The platforms' real secret stores: #72, #73. The Android and GNOME apps' screens:
  M2.
- Watching the active library's event stream or connection: `vm-shell`.
- Refreshing a library's name or the user's name from the server after pairing (a
  library renamed in M3's Library Settings): an issue.

## Plan

Patterns: `hoard_core::http` for exported records, enums and foreign traits and the
`From<UnexpectedUniFFICallbackError>` mapping; `runtime::Core::run` for every async
export (core.md, "Async functions and the runtime"); `tests/support` and
`tests/api_client.rs` for a real server; the Android app's existing JVM contract test
(`android.md`, "The contract suite from Kotlin") for where a Kotlin test lives and how
it runs.

1. **`hoard_core::listener`** (`src/listener.rs`), exported:
   ```rust
   #[derive(Debug, Clone, uniffi::Error)] // plus Display, std::error::Error
   pub enum ListenerError { Failed { detail: String } }
   impl From<uniffi::UnexpectedUniFFICallbackError> for ListenerError { .. } // -> Failed
   ```
   and a small `Listeners<L: ?Sized>` holder (`Mutex<Vec<(u64, Arc<L>)>>`) with
   `add(Arc<L>) -> u64`, `remove(u64)`, and `notify(|l| l.method(..))` that calls each
   and removes any that returned `Err`. Listener methods are called on a core thread,
   never while a lock of the view-model is held.

2. **`hoard_core::libraries`** (`src/libraries/mod.rs`, `store.rs`, `records.rs`):
   - Exported records (view-model types, owner's choice 2026-12-09; converted from
     `hoard-api` in Rust): `LibraryEntry { id: String, name: String, address: String,
     user_name: String, device_name: String, bundled: bool }`; `LibrariesState {
     libraries: Vec<LibraryEntry>, active: Option<String> }`; `CodeLook { library_name:
     String, address: String, user_name: String, role: LibraryRole, kind: CodeKind,
     expires_at: i64 }`; `enum LibraryRole { Viewer, Editor, Admin, Other }` (a role
     this build does not know is `Other`); `enum CodeKind { Invite, Device, Other }`.
   - Exported errors: `PairingError { Used, Expired, NotAHoardCode, NoAnswer { detail },
     UpdateApp, UpdateServer, NameTaken, InvalidDeviceName, Failed { detail } }`, mapped
     from `ClientError`: `NotAPairingLink`, 404 → `NotAHoardCode`; `CodeUsed` → `Used`;
     `CodeExpired` → `Expired`; `Http(Connect | Timeout | ConnectionLost)` → `NoAnswer`;
     `ServerTooNew` → `UpdateApp`; `ServerTooOld` → `UpdateServer`; `NameTaken`;
     `InvalidRequest` → `InvalidDeviceName`; anything else → `Failed`.
     `LibraryError { NotFound, CannotForget, NoAnswer { detail }, Failed { detail } }`
     for the commands on a listed library.
   - Foreign trait `LibrariesListener: Send + Sync { fn on_change(&self, state:
     LibrariesState) -> Result<(), ListenerError>; }`.
   - Exported object `HoardCore`, the bindings' entry point, holding the `Core`, the
     platform's `HttpClient` and `SecretStore`, the store directory and the libraries:
     ```rust
     #[uniffi::constructor]
     pub fn new(http: Arc<dyn HttpClient>, secrets: Arc<dyn SecretStore>,
                store_dir: String, bundled: Option<Arc<dyn HttpClient>>)
         -> Result<Arc<HoardCore>, LibraryError>;
     pub fn state(&self) -> LibrariesState;
     pub fn watch_libraries(&self, listener: Arc<dyn LibrariesListener>) -> u64;
     pub fn unwatch_libraries(&self, id: u64);
     pub async fn look(&self, link: String) -> Result<CodeLook, PairingError>;
     pub async fn pair(&self, link: String, device_name: String)
         -> Result<LibraryEntry, PairingError>;
     pub fn switch(&self, id: String) -> Result<(), LibraryError>;
     pub async fn rename_this_device(&self, id: String, name: String)
         -> Result<LibraryEntry, LibraryError>;
     /// `true` if the library's device was revoked, `false` if it could not be reached.
     pub async fn forget(&self, id: String) -> Result<bool, LibraryError>;
     ```
     plus, Rust-only, `pub fn active_client(&self) -> Option<ApiClient>` for the
     view-models that follow. `bundled` is the desktop's client bound to the local
     socket: when given, `new` reads its server's information and `me` (on the core's
     runtime, before returning) and lists it first with `id` `"bundled"`, never
     stored in the file or the secret store; a failure there is
     `LibraryError::NoAnswer`. With no active library stored, the bundled one (or
     the first) is active.
   - A paired library's `id` is its base URL; pairing a URL already listed replaces
     the entry and its token.
   - `forget` on a paired library: `revoke_my_device` with its stored device id; 2xx
     or 401 (already revoked) counts as revoked, a transport error as not reached and
     still forgets; any other refusal is `Failed` and forgets nothing. Then remove the
     token, the entry, and if it was active, the first remaining becomes active.
   - Every command that changes the state writes the store, then notifies the
     listeners once with the new state.
   - Store (`store.rs`): `libraries.json` in `store_dir`: `{"version": 1, "active":
     ..., "libraries": [{"base", "name", "user_name", "device_name", "device_id"}]}`,
     written to a temporary file and renamed; a missing file is no libraries, and a
     file that does not parse is moved aside to `libraries.json.damaged` and treated
     as none. Nothing secret is in it.

3. **Kotlin JVM test** in the Android project, beside the HTTP contract test and run
   by the same Gradle task in `cargo xtask android`, against the `httpTesting` build of
   the bindings: as the acceptance check says. A Kotlin `HttpClient` that answers by
   path from canned `HttpResponse`s; `open` is not needed (throw).

4. **Documents**: interaction.md's cut table and the roadmap already carry the split
   (this plan's commit). core.md: "Bindings" names `HoardCore` as the entry point and
   the exported surface; "Listeners" replaces the sketch with `LibrariesListener` and
   the `Result` rule; "Platform seams" says the per-device store is `libraries.json` in
   the directory the platform gives; the finding on throwing listeners (this plan's
   commit) stays true.

## Decisions made here

By the owner, 2026-12-09, through the question tool, each the recommended option:

- `vm-libraries` is split: this slice holds the paired libraries and pairing, and
  `vm-sharing` holds Share With Other Devices (roadmap; interaction.md's cut table).
- View-models define their own records for Kotlin, converted from `hoard-api` in Rust;
  `hoard-api` takes no UniFFI derives (core.md, "Bindings").
- A Kotlin-implemented listener method returns `Result<(), ListenerError>`, whose error
  converts from `UnexpectedUniFFICallbackError`; a listener that returns an error, a
  Kotlin exception included, is dropped and the core goes on (core.md, "Listeners";
  the design README's open question closed). Rests on the finding below.

Finding, 2026-12-09, read in UniFFI 0.33.0's sources and written into core.md: Kotlin's
generated callback code catches every `Throwable`; for a method returning `()` or a
bare value Rust then panics ("Callback interface failure") in the calling thread; for
`Result<_, E>` with `From<UnexpectedUniFFICallbackError>` it is an `Err`.

## State

Approved by the owner, 2026-12-09 (implementer on the medium model). Built, 2026-12-09.

finish-slice, 2026-12-09:
1. Acceptance checks: all ticked. `tests/libraries.rs` (6) and the unit tests pass in
   the orchestrator's check. The Kotlin `LibrariesTest` ran under
   `testHttpTestingUnitTest` (its result file, 2026-12-09T16:24Z: 1 test, 0 failures;
   the test asserts the throwing listener was called once and the other got both
   changes).
2. Check command: passed, every step, android included.
3. Scope: every changed file is named by the plan, plus `tests/support/mod.rs`
   (`pub mod scratch`) and an android.md note on where view-model tests live. Departures
   accepted: `switch` notifies on the caller's thread (no runtime hop; core.md says so);
   the bundled entry's address is `http://localhost`; switching to the active library
   is a no-op; `forget` with no token forgets locally; a failed store write changes
   nothing in memory; `rename_this_device` maps a refused name to `Failed`; a store
   file of another version is set aside like a damaged one.
4. Documentation: core.md (Bindings, Listeners, Platform seams) and android.md match the
   code.
5. Review (large model) done. Defects, sent to the implementer:
   - D1, D7. Listeners can be told states out of order (two commits interleave between
     the lock's release and `notify`), one listener can be called from two threads at
     once, and `switch` calls listeners on the caller's thread, against the plan's
     "on a core thread". Fix: each commit publishes the new state on a
     `tokio::sync::watch` channel; one notifier task on the core's runtime, started by
     `HoardCore::new`, waits on it and calls the listeners with the latest state, so
     they are called in order, one call at a time, always on a core thread, never under
     a lock (the core coalesces: a listener may skip an intermediate state, never see
     an older one after a newer). `watch_libraries` hands the new listener the current
     state through the same task. core.md's "Listeners" goes back to "on a core
     thread". The Kotlin test waits (with a timeout) for the listener instead of
     asserting right after `pair` returns.
   - D2. `switch` can make a forgotten library active: the commit closure must check
     again that the entry exists (else `NotFound`, nothing written).
   - D3, D4, D5. Concurrent `pair` and `forget` of one address, and store failures,
     leave the token and the entry for different devices. Fix: one commit lock
     (`std::sync::Mutex<()>`, never held across an await or a listener call)
     serialises every step that changes the secret store and the state together:
     `pair` stores the token and commits the entry inside it, and if saving the store
     fails puts back the token that was there before (or removes it) before returning
     `Failed`; `forget`, after its revoke, inside it removes the entry first, saves,
     and only then removes the token, and does both only if the entry still has the
     `device_id` it started with (a library re-paired meanwhile is left as it is, and
     `forget` returns its revoke result). Rust tests for D2 and D3 that drive the
     interleaving deterministically (a scripted `HttpClient` that waits on a gate
     during `revoke_my_device`).
   - D6. A failure reading the bundled library in `new` is `LibraryError::NoAnswer
     { detail }` whatever it is, as the plan says; a test with a bundled client that
     refuses the connection.
   - D8. Keep moving a store file of another version aside (nothing is lost: it is in
     `libraries.json.damaged`), and say so in core.md's "Platform seams".
   - D9. android.md: the new paragraph is cut from the bullet list above it by a blank
     line.
   Hardening and the other missing tests, filed as an issue: see the close-out commit.

Review fixes D1 to D9, 2026-12-09, implementer: done. D1/D7: one notifier task on the
core's runtime reads the latest state and calls the listeners (`Listeners::notify(version, ..)`);
the notifier is woken by every commit and every `watch_libraries`. D2: `switch` checks
the entry inside the commit. D3 to D5: a commit lock; `pair` keeps its token itself
(through a capturing store given to `pairing::pair`) and restores the old one when the
save fails; `forget` removes the entry, saves, then the token, and only for the same
device id. D6: the bundled read failing is always `NoAnswer`. D8, D9: documents.
Tests: `tests/libraries.rs` (five new) and `LibrariesTest` waiting for the listener.
The D2 test is probabilistic (it races `switch` against `forget`); the interleaving
cannot be driven through the HTTP client.

Not verified: anything on a phone; the original tests were written after the code.

## Next step

Orchestrator: re-check the fixes, close the slice.
