# Slice: core-libraries

- Track: backlog-core, Backlog
- Design areas: [core.md](../design/core.md) ("Platform seams": the per-device store;
  "Bindings": `HoardCore`, pairing, `LibraryEntry`), [android-screens.md](../design/android-screens.md)
  ("Settings"; "Reasons in words"), [strings.md](../design/strings.md) (the catalog)
- Issues taken: #79, #159.
- Model: medium. The hardest decision left is the shape of the re-entrancy test for the
  state lock (plan step 1), which the plan spells out; the rest follows existing
  patterns.

## Goal

The paired libraries in the core no longer block or deadlock on the secret store, start
from a damaged or odd store directory instead of failing, revoke a device they replace,
follow the library's and user's names, say which library needs pairing again, and tell
a pairing that fails for an unreadable answer apart from one this device could not save;
the Android app says each.

## Acceptance checks

Each is a named test passing in CI unless it says otherwise.

- [ ] #79 lock: `HoardCore::active_client`, and the active library's client the grid,
  viewer, shell and uploads take (`Shared::active`), call `SecretStore::get` with the
  libraries' lock released. Test in `tests/libraries.rs`: a `SecretStore` whose `get`
  calls `HoardCore::state()` (the core reached through a `OnceLock<Weak<HoardCore>>` set
  after `new`) answers; the call runs on a thread the test joins with a deadline of a
  few seconds, a failed join being the deadlock (a time limit, which tooling.md allows).
- [ ] #79 inside a runtime: `HoardCore::new` with a bundled client, called inside a
  tokio runtime, fails with `LibraryError::Failed` instead of panicking
  (`#[tokio::test]`).
- [ ] #79 store files (`filestore.rs`, used by `libraries.json` and `kept.json`): the
  temporary file's name is unique to the process and the write (`<name>.<pid>.<n>.tmp`);
  the directory is synced after the rename (Unix); a `libraries.json` that is a directory,
  or that cannot be moved aside to `.damaged`, starts the core with no paired libraries
  instead of failing `new`. Unit tests in `filestore.rs` for the directory case and the
  name; the sync is a code read.
- [ ] #79 duplicates and empty dir: a `libraries.json` listing the same base twice loads
  it once (the first); `HoardCore::new` with an empty `store_dir` fails with
  `LibraryError::Failed` (tests in `tests/libraries.rs`).
- [ ] #79 re-pair: pairing an address already listed revokes, best effort, the device
  the old token stood for: after the second pairing, a request with the first token is
  refused 401, and the second works. A failure to revoke changes nothing about the
  pairing (test with the revoke answered 503 through the fake client).
- [ ] #79 names: when the shell reads the library's info and `me`, a library name or
  user name that differs from the entry's is saved and announced, as the role is
  (`note_role` becomes `note_identity`); test: rename the library on the server, show
  it, `state().libraries[..].name` follows and a listener is told.
- [ ] #79 forget: a revoke that loses the connection (`ConnectionLost`) or fails with
  `HttpError::Unexpected` forgets the library and answers `Ok(false)`, as no connection
  does now (tests through the fake client).
- [ ] #79 needs pairing: `LibraryEntry` has `needs_pairing: bool`, true for a paired
  library whose token the secret store does not hold (read once when the core is made,
  outside the lock; set false on pairing; set true when a client cannot be made for
  want of a token); the bundled library's is false. Test: a store missing one library's
  token lists that library with `needs_pairing: true`.
- [ ] #79 missing tests: `pair` against an older server gives `UpdateServer`; `pair`
  with a taken name gives `NameTaken` and with a 65-character name `InvalidDeviceName`;
  `forget` whose revoke the server answers 401 forgets and answers `Ok(true)`.
- [ ] #159: `PairingError` gains `Unreadable { detail }` (an answer the core could not
  read: `ClientError::Protocol`) and `Storage { detail }` (this device's secret store
  failing, and `libraries.json` not saved); `Failed { detail }` is left for an internal
  error and any other refusal. Unit tests of the mapping in `libraries/records.rs`, and
  `tests/libraries.rs`' unsavable-libraries case now expects `Storage`.
- [ ] Android, #159: `problemFor` maps `Unreadable` and `Failed` to `Problem.Failed`
  (today's sentence) and `Storage` to a new `Problem.Storage`, whose page is "Couldn’t
  pair" with the body "This device couldn’t save the pairing" (new catalog string
  `couldnt_save_pairing_body`; `couldnt_pair_body`'s note no longer points at #159).
  Host test of `problemFor` for the three.
- [ ] Android, needs pairing: in Settings, the group of a library with `needs_pairing`
  shows, in place of "This device’s name", a row "Pair again" (`qr_code_scanner`) with
  the supporting text "This device is no longer paired", which opens the scanner as the
  No longer paired page's Pair again does; Forget stays. Host test of the settings
  view-model's rows for such a library, if the screen's rows are built in testable
  code; otherwise a code read, and the look is for the owner's eyes.
- [ ] Design: core.md, android-screens.md ("Settings", "Reasons in words") and the
  strings catalog say all of the above; the generated string files are regenerated.
- [ ] `cargo test -p hoard-core --lib --test libraries --test shell` and the Android
  unit tests of the files changed pass locally where they can; CI green on the slice's
  last commit.

## Out of scope

- Running the foreign `SecretStore`'s calls and the store file's fsync on blocking
  threads (#79's "if a platform's store turns out slow"): a new issue.
- Splitting `LibraryError::NameRefused` into `NameTaken` and `InvalidDeviceName` (#79):
  already settled as `NameRefused` with `vm-libraries`' owner choice; dropped.
- The developer client and the core's other tests (#70, #71, #89): `dev-client-hardening`.
- A GNOME view of paired libraries: GNOME shows only its bundled library until M3.

## Plan

Core first (`crates/hoard-core`), each step test-first; then Android; then design.

1. **The state lock** (`libraries/mod.rs`). `HoardCore::active_client` and
   `Shared::active` clone the `Entry` they need under `state.lock()`, drop the guard,
   then call `Shared::client(&entry)`. Grep for any other `self.client(` / `client(entry)`
   reached with the guard held and do the same. Test in `tests/libraries.rs` as the
   acceptance check says: a `ReenteringStore` wrapping `MemorySecretStore` whose `get`
   calls `core.state()` through a `OnceLock<Weak<HoardCore>>` set after `new`; the call
   to `active_client()` runs on a `std::thread` joined through a channel's
   `recv_timeout(Duration::from_secs(10))`.
2. **Inside a runtime** (`HoardCore::new`): before `core.block_on`, when
   `tokio::runtime::Handle::try_current().is_ok()`, answer `LibraryError::Failed {
   detail: "HoardCore::new was called inside an async runtime" }` (only the bundled path
   blocks; check only there). Test with `#[tokio::test]` and a bundled memory client.
3. **Store files** (`filestore.rs`). `save`: the temporary name is
   `format!("{name}.{}.{}.tmp", std::process::id(), n)` with `n` from a process-wide
   `AtomicU64`; after the rename, on Unix, open `dir` and `sync_all()` it (ignore an
   error from opening it on platforms that refuse). `load`: a read that fails for any
   reason other than `NotFound` (a directory, no permission), and a parse failure whose
   move to `.damaged` fails, answer `Ok(None)` after trying to move the path aside
   (`rename`, then for a directory nothing more), so the core starts empty rather than
   failing; keep the moving aside where it works. Unit tests in `filestore.rs` (it has
   none yet; add a `#[cfg(test)] mod tests` with a temp dir under `std::env::temp_dir()`
   named by the test and pid, removed at the start): a `libraries.json` that is a
   directory loads as `None`; two saves leave no `.tmp` file behind.
4. **Loading** (`HoardCore::new`): refuse an empty `store_dir` first
   (`LibraryError::Failed { detail: "no store directory was given" }`). Drop a stored
   library whose `base` was already taken (keep the first; the next save writes the
   file without it). Compute `needs_pairing` for each stored library with
   `secrets.get(token_key(base))`, before the state is built (no lock held): `Ok(None)`
   is `true`; `Ok(Some(_))` and `Err(_)` are `false` (a store that fails now may answer
   later, and the shell then shows the library as it does today).
5. **`needs_pairing`** (`libraries/records.rs`, `LibraryEntry`): a new field
   `pub needs_pairing: bool`, documented "a paired library whose token this device no
   longer holds: pair again". Not stored in `libraries.json` (computed). Set `false` on
   the bundled entry and on the entry `pair` writes. In `Shared::client`, when
   `ApiClient::paired` answers `NotPaired` for an entry whose `needs_pairing` is false,
   set it true through `commit` (announced) after the lock is released; do it from the
   callers that hold no lock (`active`, `active_client`, `forget`), not inside `client`.
   Tests: a store missing one token lists that library with `needs_pairing: true`; after
   pairing it again it is `false`.
6. **Re-pair revokes the replaced device** (`HoardCore::pair`): inside the existing
   `commit` closure, when an entry with the same id is replaced, return its old
   `device_id` alongside the record. After the commit succeeds, when there was an old
   entry and `before` (the old token) is `Some`, spawn on the core a best-effort
   `ApiClient::with_token(http, base, DeviceToken::new(before)).revoke_my_device(old_id)`
   whose result is ignored. Test: pair twice with the same address; poll inside a
   deadline (tooling.md's pattern) until a request with the first token is refused 401,
   and a request with the second succeeds; a second test where the fake client answers
   the revoke 503 shows the pairing succeeded and the entry is the new device's.
7. **Names follow the server** (`Shared::note_role` → `note_identity(key, library_name:
   &str, user_name: &str, role: LibraryRole)`): saves and announces when any of the
   three differs. `shell/mod.rs` calls it where it now calls `note_role`, with
   `info.library_name` and `me.user.name`; if the shell reads `info` and `me` at
   different moments, call it once both are known, with the latest of each. Test in
   `tests/shell.rs` or `tests/libraries.rs` (where `note_role`'s test lives): rename the
   library on the server (the harness's server state, as the shell tests do), show it,
   wait for a listener to see the new name in `state().libraries`.
8. **Forget** (`HoardCore::forget`): the revoke's failure arms that forget and answer
   `false` are `HttpError::Connect`, `Timeout`, `ConnectionLost` and `Unexpected`;
   `Cancelled` and every refusal other than 401 still forget nothing. Tests through the memory client: `ConnectionLost` and `Unexpected` each
   forget and answer `Ok(false)`; a revoke answered 401 forgets and answers `Ok(true)`.
9. **Missing tests** (`tests/libraries.rs`): `pair` against an older server gives
   `UpdateServer` (as `look`'s test does); `pair` with a name already used by another
   device of the user gives `NameTaken`; with a 65-character name
   `InvalidDeviceName`.
10. **#159** (`libraries/records.rs`): `PairingError::Unreadable { detail }` and
    `PairingError::Storage { detail }`, with `Display` "the library's answer could not
    be read: …" and "this device could not keep the pairing: …". `From<ClientError>`:
    `Protocol` → `Unreadable`, `SecretStore` → `Storage`; the rest as now. In `pair`,
    the `failed` closure for `secrets.get`/`set` and the `commit` failure become
    `Storage`. Unit tests of the mapping; the unsavable-libraries test expects
    `Storage`.
11. **Android** (`android/`):
    - `ui/pairing/Pairing.kt`: `Problem.Storage` (`@Serializable data object`);
      `problemFor` maps `Unreadable` and `Failed` (and `InvalidDeviceName`, as now) to
      `Problem.Failed` and `Storage` to `Problem.Storage`. `PairingProblemScreen.kt`:
      its page is `warning`, "Couldn’t pair", body `couldnt_save_pairing_body`. Host
      test of `problemFor` beside the existing pairing tests.
    - `ui/settings/Settings.kt`: `SettingsGroup` gains `needsPairing: Boolean` from the
      entry. `SettingsScreen.kt`: for such a group, the name row is replaced by a
      `ListItem` with `qr_code_scanner` headline `pair_again`, supporting text
      `no_longer_paired_title` ("This device is no longer paired"; the drawable
      `qr_code_scanner.xml` exists); clicking it calls a new `onPairAgain` the screen takes, which
      `HoardNavigation.kt` wires as the library frame's `onPairAgain` is wired. Host test
      in `SettingsTest.kt`: `settingsGroups` carries `needsPairing`.
    - Strings: `couldnt_save_pairing_body` = "This device couldn’t save the pairing"
      in `strings/catalog.toml` (with a note), `couldnt_pair_body`'s note no longer
      names #159; run `cargo xtask strings` and commit the generated files.
12. **Design**: `docs/design/core.md` (the `LibraryEntry` fields, `PairingError`'s
    list, `new`'s refusals, the store files' writing, the re-pair revoke, names
    following the server, `forget`'s unreached cases) and
    `docs/design/android-screens.md` ("Settings" row; "Reasons in words") were updated
    with this plan; correct them where the code differs.

## Decisions made here

- Split from the roadmap's `core-libraries`: `dev-client-hardening` takes #70, #71, #89
  (owner, 2026-12-18; ROADMAP.md).
- #159's Android words: `Unreadable` keeps today's sentence, `Storage` gets "This device
  couldn’t save the pairing" (owner, 2026-12-18; android-screens.md, catalog).
- #79: a re-pair revokes the replaced device; names follow the server; a forget whose
  revoke loses the connection or fails unexpectedly forgets and answers false; a library
  with no token kept says it needs pairing again, in the core and Android's Settings
  (owner, 2026-12-18; core.md, android-screens.md).

## State

Approved by the owner, 2026-12-18. All plan steps built; core tests pass locally; Kotlin
written but not compiled here. Awaiting the orchestrator's check and CI.

- Orchestrator: CI run 50428214099 on 876ef610 green (the Kotlin compiles; Android unit
  tests pass); local `cargo test -j 2 -p hoard-core --lib --test libraries --test shell`
  236/24/24 passed. Departures accepted: `catch_unwind` around the bundled read's
  `block_on` (a `Handle::try_current` check would refuse `spawn_blocking` threads;
  no workspace profile sets `panic = abort`), `note_identity` with optional fields.
- Review (large model, one pass) done; fixes below. The owner chose, 2026-12-18, that
  the Storage page offers only Scan another code (its code is spent).
- Not verified: the review fixes are not reviewed again; the Settings row's and the
  Storage page's look need the owner's eyes; the directory sync is a code read.

## Next step

The implementer makes these fixes, test-first where a test can show them, then reports:

1. `filestore::save`: once the rename has succeeded, a failure to open or sync the
   directory is ignored (`let _ =`), never returned: the new file is in place.
2. `filestore::save`: remove the temporary file on any failure of create, write, sync
   or rename (one closure, `remove_file` on `Err`), so failed saves leave no `.tmp`.
3. `HoardCore::new`: a comment at the `catch_unwind` saying the refused case prints
   tokio's panic message to stderr through the panic hook.
4. Android: `Problem.Storage`'s page has no Try again, only Scan another code (check
   `HoardNavigation.kt` around its `onTryAgain` and the problem page so Scan another
   code is the filled button, as for a used code). `docs/design/android-screens.md`:
   a row of its own in the pairing problems table, `warning`, "Couldn’t pair", "This
   device couldn’t save the pairing", "Scan another code", with "(owner, 2026-12-18:
   the code is spent)"; and rewrite the paragraph near line 303 that still says
   "until the core gives typed reasons for a pairing that fails (issue #159)": the
   Anything else row's sentence is for `Unreadable` and `Failed`.
5. Test `a_revoke_that_fails_changes_nothing_about_the_new_pairing`: `Rigged` signals
   when it answers the DELETE (a `Notify` or channel); the test waits for that inside a
   deadline, then asserts the state still lists only the new device and the new token
   works. Remove the self-comparing `eventually`.
6. Test `the_secret_store_is_called_with_the_libraries_lock_released`: also go through
   `Shared::active` (e.g. `core.grid(..)` or another public call that reaches it) on
   the joined thread.
