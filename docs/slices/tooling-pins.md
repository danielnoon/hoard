# Slice: tooling-pins

- Track: `backlog-tooling`, milestone Backlog
- Design areas: [tooling.md](../design/tooling.md), [strings.md](../design/strings.md), [dependencies.md](../design/dependencies.md) (Tooling), [android.md](../design/android.md) (the `compileSdk` line), [core.md](../design/core.md) (the entry point)
- Issues taken: #26, #154, #158
- Model: medium. Every part follows an existing pattern; the hardest choice left is how to read three lines of the Gradle file.

## Goal

The Android SDK packages are pinned only in `android/app/build.gradle.kts`, the
title-case rule handles its three known edge cases, and the unused `core_version` is gone.

## Acceptance checks

- [x] `cargo xtask android-sdk` prints exactly, one per line on standard output:
  `platforms;android-37.2`, `build-tools;37.0.0`, `ndk;30.0.16248370`.
- [x] It fails, naming `android/app/build.gradle.kts` and the setting, when one of the
  three cannot be read (unit tests).
- [x] `git grep -nE 'platforms;android-|build-tools;[0-9]|ndk;[0-9]' -- .github docs/design`
  finds nothing: neither the workflow nor the design documents repeat a package name.
- [ ] CI's `android` job installs what the command prints and passes.
- [x] Unit tests of `title_case`: "show/hide sidebar" gives "Show/Hide Sidebar",
  "sort a–z" gives "Sort A–Z", "open on iPhone" gives "Open on iPhone".
- [x] A `dialog = true` text that already ends in "…" is refused, with a message that
  says to remove it (unit test).
- [x] After `cargo xtask strings`, the two generated files differ from `main` only by the
  removal of `core_version`.
- [x] `git grep -niE 'core_?version' -- crates android strings docs/design` finds nothing.

## Out of scope

- `dialog`, `gnome` and `android` on a plural: they stay refused (owner, below).
- Changing any pinned version.
- cargo-ndk's version and the JDK's, still written in the workflow.
- One kind of apostrophe across the catalog: #214.
- Checking that the local SDK holds the pinned packages.

## Plan

1. **`xtask/src/android_sdk.rs`**, a new module with `pub fn run(root: &Path) ->
   Result<(), String>`, which reads `android/app/build.gradle.kts` and prints the
   packages, and a private `fn packages(build_file: &str) -> Result<[String; 3], String>`
   that the tests call. Read the file line by line, trimmed, with `str` methods; no
   regex crate, no new dependency:
   - `compileSdk { version = release(<major>) { minorApiLevel = <minor> } }` gives
     `platforms;android-<major>.<minor>`. Both numbers are required; any other shape is
     an error.
   - `buildToolsVersion = "<version>"` gives `build-tools;<version>`.
   - `ndkVersion = "<version>"` gives `ndk;<version>`. The file has other lines that name
     `ndkVersion`; only this assignment counts.

   Tests first: the three lines in a small fixture that also holds
   `abstract val ndkVersion: Property<String>`; each setting missing; `compileSdk`
   without a minor level; and one test that the repository's real file can be read,
   asserting the three prefixes and not the versions, so that a bump breaks no test.
2. **`xtask/src/main.rs`**: the subcommand `AndroidSdk`, documented like its neighbours.
3. **`.github/workflows/ci.yml`, `android` job**: move the SDK step to after the
   toolchain and `rust-cache` steps, since it now needs cargo. Capture the command's
   output in a variable first, so that a failure of it fails the step, then split it into
   an array with `mapfile` for `sdkmanager --install`. Bring the job's comments to what is
   now true.
4. **`xtask/src/strings/capitals.rs`**: split a word at `-`, `/` and `–`, keeping each
   separator; a part that starts with a lowercase letter and has an uppercase letter
   later in it is left as it is. Tests first. The small-word lookup stays as it is, for
   the whole word.
5. **`xtask/src/strings/catalog.rs`**, `single_forms`: refuse `dialog` when `text` ends
   in "…". Test first, beside the other `dialog` tests.
6. **`core_version`**: remove the export and its test module from
   `crates/hoard-core/src/lib.rs`, the key from `strings/catalog.toml`, and its assertion
   from `crates/hoard-gnome/src/main.rs`; run `cargo xtask strings`.
7. **Documents**, to the present state, with no history:
   - tooling.md: the Android toolchain table (`sdkmanager "platform-tools" $(cargo xtask
     android-sdk)`, run from the repository's root), "The Android job's toolchain" and the
     sentence after its table, and "A newer Android SDK" (one place to change, then the
     same command locally).
   - dependencies.md: the list of pins Dependabot cannot follow, and the "CI: Android
     SDK" row. The "Version seen" columns stay.
   - android.md: `compileSdk` is pinned in the build file and must be 37.1 or later for
     Compose 1.13.
   - strings.md: the capitals rule and the `dialog` rule.
   - core.md: the sentence that lists the exported surface.

Run locally: `cargo test -p xtask`, `cargo clippy -p xtask --all-targets`,
`cargo xtask android-sdk`, `cargo check -p hoard-core`, `cargo fmt --all`. One command at
a time, each under `timeout 900`: other sessions are building on this machine. No Gradle
run and no build of `hoard-gnome` here; CI covers both.

## Decisions made here

Owner, 2026-12-23:

- The build file stays the pin and an xtask command prints the packages, over `sed` in
  the workflow and over leaving the download to the Android plugin (tooling.md, by step 7).
- `core_version` is removed, over showing it in both apps' About (core.md, by step 7).
- A plural takes `label` only, as it does now; `dialog` and the overrides wait for a
  string that needs them (strings.md already says so).

## State

Built in 57b9117f and pushed. finish-slice steps 1, 3 and 4 are done, 2026-12-23. The
review (step 5) ran on 57b9117f; its findings are the list under Next step, to be fixed in
one round and not reviewed again. Dropped: the implementation commit's one-line "Closes",
since the close-out commit and the pull request carry a line per issue. CI run
51488304540 was still going.

## Next step

Implementer, test first where it is code:

1. `docs/design/strings.md` "Capitals" and the doc comment of `title_case`: say that each
   part of a split word is judged on its own, by its own first letter and its own later
   capitals: "wi-Fi" gives "Wi-Fi", "iPhone-ready" gives "iPhone-Ready", and in
   "(mon–fri)" only "fri" is raised. Behaviour stays; add those three as tests in
   `capitals.rs`.
2. `xtask/src/android_sdk.rs`, `version`: accept only ASCII digits and dots, so
   `ndkVersion = "$ndk"` fails naming the setting. Tests: that, and an unquoted
   `buildToolsVersion`.
3. `xtask/src/strings/catalog.rs`: refuse `dialog` on a text ending in "..." as on "…".
   Extend the test, and the rule's sentence in strings.md.

Then the orchestrator pushes, reads CI and closes the slice.
