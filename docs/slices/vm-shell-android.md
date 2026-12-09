# Slice: vm-shell-android

- Track: shell-and-query, milestone M1
- Design areas: [android-screens.md](../design/android-screens.md#what-this-adds-to-what-the-core-and-the-server-are-asked-for)
  (its `vm-shell` row; the account list, Settings, About Hoard),
  [core.md](../design/core.md) (Bindings, Platform seams), [server.md](../design/server.md#http-api)
  (`server-info`), [auth.md](../design/auth.md#the-api) (`PATCH /api/me/device`)
- Model: medium. The hardest decision left to the implementer is writing a role read by
  the shell back into the libraries' state and file without a second announcement or a
  lock held across an await; the pattern is `Shared::commit` in `hoard_core::libraries`.

## Goal

The shell gives the version of the library being shown; each paired library's entry
keeps the user's role there, refreshed whenever the shell reads it; and renaming this
device tells a name the library refused from a library that did not answer.

## Acceptance checks

- [ ] `cargo xtask check` passes, the Android step included (the changed records
  compile into the Kotlin bindings, and `LibrariesTest` still passes).
- [ ] Core, against a real `hoard-server` (`tests/shell.rs`, `tests/libraries.rs`):
  - the shell's state gives `server_version`, the server's `server_version`, once read,
    and `None` before, and again `None` after a switch until the new library's is read;
  - a library paired with an invite of the role `viewer` has `role: Some(Viewer)` in its
    `LibraryEntry` at once; the bundled library has `Some(Admin)` when the core is made;
  - after the library's admin changes that user's role to `editor` and the shell reads
    it again (its stream reconnects, or a `reset`), the entry's role is `Some(Editor)`,
    the libraries' listener is told, and a new `HoardCore` on the same directory reads
    `Some(Editor)` from `libraries.json`;
  - a `libraries.json` written before this slice, with no role, loads with `role: None`
    for each library and is not moved aside;
  - `rename_this_device` with an empty or all-space name, or one over 64 characters,
    is `LibraryError::NameRefused`; with the server stopped it is `NoAnswer`; a good
    name is kept as before.

## Out of scope

- Reading the role of a library that is not being shown: the role is refreshed only
  when the shell reads `me` for the active library, as android-screens.md asks; one
  never shown since pairing keeps the role it was paired with.
- The app's version and the phone's details on About Hoard: the Android app's.
- Checking a device's name in the core before sending it: the server's refusal is
  enough for the dialog, which stays open with the reason.
- A Kotlin test of the new fields: the records compile into the bindings.

## Plan

Patterns: `hoard_core::libraries` (`Shared::commit`, `store.rs`, its records), and
`hoard_core::shell` (`reload`, `ShellState`), `tests/shell.rs` and `tests/libraries.rs`.

1. **The library's version.** `ShellState` gains `server_version: Option<String>`, set
   from `server_info` in `reload`, `None` in `ShellState::unread`.
2. **The role per library.**
   - `LibraryEntry` gains `role: Option<LibraryRole>`; `StoredLibrary` gains
     `#[serde(default)] role: Option<…>` stored as the role's lowercase name, so a file
     written before reads as `None` and the file's version stays 1. An unknown role read
     back is `Other`.
   - Set at `pair` from `PairedDevice.user.role`, and for the bundled library from
     `me` when the core is made.
   - The shell, after it reads `me` for the active library, hands the role to the
     libraries through a crate-private `Shared::note_role(key: &(String, i64), role:
     LibraryRole)` that commits only when the entry with that id and device id has
     another role (saved, then announced to the libraries' listeners as any change), and
     does nothing for an entry that is gone or re-paired meanwhile. A failure to save is
     ignored there (the next read tries again).
3. **A refused name.** `LibraryError` gains `NameRefused`; `rename_this_device` maps
   the server's `invalid_request` (and `name_taken`, should a server send it) to it;
   other errors as now. Display text and `From` as the other variants.
4. **Tests** as the acceptance checks list; the admin's role change through
   `PATCH /api/users/{id}` with the owner's client; the old `libraries.json` as a
   string literal in a test.
5. **Documents**: core.md, Bindings (`LibraryEntry.role`, `LibraryError::NameRefused`,
   `ShellState.server_version`) and Platform seams (`libraries.json` keeps each
   library's role). android-screens.md's row stays true; interaction.md needs no change.

## Decisions made here

By the owner, 2026-12-09, through the question tool: the three asks that
`design-android` added to `vm-shell`'s line while it was being built become this
slice, the third of the track, built before the pull request (recommended), over a
later slice in another track. ROADMAP.md.

The orchestrator's, for the owner's approval with this plan: the role refreshed only
through the shell's reads of the active library; `invalid_request` on renaming read as
`NameRefused`, with no check in the core.

## State

Approved by the owner, 2026-12-09. Built: steps 1 to 5; `cargo xtask check` passes.

## Next step

The orchestrator checks and reviews the diff.
