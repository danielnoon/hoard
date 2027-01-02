# Slice: windows-token-store

- Track: windows-library, milestone M3
- Design areas: [windows.md](../design/windows.md#tokens), [core.md](../design/core.md) (the platform's secret store), [dependencies.md](../design/dependencies.md#windows)
- Issues taken: none
- Model: large. It holds the tokens, and its `unsafe` calls hand memory to Windows and take memory back

## Goal

`hoard-windows` keeps the core's secrets in Windows Credential Manager, on that PC only.

## Acceptance checks

Each but the last is shown by a named test in CI's `windows` job, on the pushed head.

- [ ] A secret is kept, read by another `CredentialStore` of the same name, replaced, and removed; reading one that is not there is `None`, and removing it is no error.
- [ ] The entry, read straight from Windows, is a generic credential with `CRED_PERSIST_LOCAL_MACHINE`, under `<name>/<key>`.
- [ ] Two keys are two entries: removing one leaves the other.
- [ ] A secret Windows refuses (longer than 2,560 bytes), a key that holds a NUL and an entry that is not UTF-8 are each `SecretStoreError::Failed`, whose text and whose store's `Debug` hold no secret; the refused secret leaves what was there.
- [ ] No test touches an entry of the app's own name, and each removes what it wrote, a failed test too.
- [ ] `hoard-windows` has no dependency it did not have, and still none on `uniffi`.

## Out of scope

- Making the core with it, and the app's pairing: the slices cut after `spike-windows-bindings`.
- What `vm-libraries-desktop` changes in the `SecretStore` trait.
- Removing entries when the app is uninstalled: a packaged app runs no code then (windows.md, "Packaging").
- Wiping the token from memory: the core holds it as a plain `String` for as long as it runs.

## Plan

1. `crates/hoard-windows/src/secrets.rs`, re-exported from `lib.rs`; `windows-sys` gains the feature `Win32_Security_Credentials` in the crate's manifest.

   ```rust
   /// The core's secret store over Windows Credential Manager: one generic credential for each key, kept on this PC only.
   #[derive(Debug)]
   pub struct CredentialStore { name: String }

   impl CredentialStore {
       /// The app's own: entries begin with "Hoard/".
       pub fn new() -> CredentialStore;
       /// One whose entries begin with `name` and a slash.
       fn named(name: impl Into<String>) -> CredentialStore;   // for tests
   }
   impl hoard_core::secrets::SecretStore for CredentialStore { /* … */ }
   ```

   - `set`: `CredWriteW` with `CRED_TYPE_GENERIC`, `CRED_PERSIST_LOCAL_MACHINE`, the secret's UTF-8 bytes as the blob, no user name. It replaces.
   - `get`: `CredReadW`; `ERROR_NOT_FOUND` is `None`; the buffer is freed with `CredFree` on every path, by a guard as `Local` is in `hoard-pipe`'s `user.rs`. An empty blob may have a null pointer.
   - `remove`: `CredDeleteW`; `ERROR_NOT_FOUND` is no error.
   - Errors are `SecretStoreError::Failed` with what was being done and Windows' own message, never the secret.
   - Each `unsafe` block has its `SAFETY` comment. Target names are compared without regard to case; a comment says why no two keys collide (library ids and addresses are kept in lower case: check that in `hoard-core`, and return with a question if it is not so).
2. Tests in the module, `cfg(windows)`, one per check. Each takes a store of a name of its own (`Hoard-test-<pid>-<n>`) that removes its keys on drop. The virtual machine is reached over SSH, whose sign-in may have no Credential Manager (`ERROR_NO_SUCH_LOGON_SESSION`): that is then a finding about the machine, to be written in tooling.md, and CI's runner decides. **If the runner has none either, return with that as a question**: the roadmap sends it back to the owner.
3. Documents: windows.md "Tokens" as built (the entry's name, the limit, what was observed) and its Open table; core.md's sentence that the Windows store "will be"; dependencies.md's "Token store" row and the users of windows-sys.

## Decisions made here

- Credential Manager is called through `windows-sys`, over the keyring crates (owner, 2027-01-02; dependencies.md).

## State

Approved by the owner, 2027-01-02.

Steps 1 to 3 are built (2027-01-02). `secrets.rs` and its seven tests pass clippy for
`x86_64-pc-windows-gnu`, with `--lib` and with `--tests`. In the virtual machine the one
test that calls no Credential Manager passes; the other six fail with
`ERROR_NO_SUCH_LOGON_SESSION`, as step 2 foresaw (written in tooling.md). No test has yet
shown the store to work: CI's runner decides.

A question is open, for step 1's comment on case. Library IDs are checked to be 32
lowercase hex characters (`is_library_id` in `hoard-core`'s `pairing.rs`), but addresses
are **not** wholly in lower case: `normalize` there keeps the path's case. An address is a
key only for a library from a libraries file of version 1, which no Windows app ever wrote.
Recommended: accept that, as the comment on `CredentialStore::target` and windows.md now
say. Otherwise: encode the key so that case shows in the entry's name.

The question of two addresses that differ only in the case of their path is settled: accepted as
documented, since no Windows app wrote such a libraries file (orchestrator, 2027-01-02).

`finish-slice`: 85512653 is pushed and CI is running on it. Scope held against the plan, every file
accounted for. The review (Fable) ran on 85512653: no defect of behaviour, of `unsafe`, or of a secret
shown. Dropped: a test of `Debug` in two more tests, which the struct makes trivially true, and tests
of the reading and removing failures' texts, which cannot be provoked.

## Next step

The implementer makes these fixes from the review, in `secrets.rs` and windows.md, and commits:

1. The comment on `target` and windows.md's bullet: a library named by its address is one **first kept**
   in a libraries file of version 1; a file of version 2 can go on holding it.
2. The test of the entry reads it straight from Windows and compares the blob's bytes (of a secret that
   is not all ASCII) and `TargetName`. The assertion on `Type` goes: the read was by that type. A user
   name that is null or empty passes.
3. `Scratch` says on standard error when an entry could not be removed.
4. A test that `set("K")` is what `get("k")` reads, which the comment and windows.md rely on.

Then: read the `windows` job. If it passes, windows.md's Open table no longer asks whether the runner has
a Credential Manager, and "Tokens" says that it has; if it fails with 1312, back to the owner.
