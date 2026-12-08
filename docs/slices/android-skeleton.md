# Slice: android-skeleton

- Milestone: M0
- Design areas: [android.md](../design/android.md), [core.md](../design/core.md),
  [tooling.md](../design/tooling.md), [dependencies.md](../design/dependencies.md)
- Model: medium; the hardest decision is how the 16 KB check reads an APK and where it
  sits between `cargo xtask check` and CI, along a build path the spike already proved.
  Run on: Opus 5.5

## Goal

`android/` builds a minimal UniFFI surface of `hoard-core` into an APK with one Gradle
command, CI builds it, and the check fails when a packaged native library is not 16 KB
aligned.

## Acceptance checks

- [x] In a fresh `git clone` of the branch, with the toolchain from `tooling.md`,
  `cd android && ./gradlew assembleDebug` produces
  `app/build/outputs/apk/debug/app-debug.apk` holding `lib/arm64-v8a/libhoard_core.so`
  and `lib/arm64-v8a/libjnidispatch.so`.
- [x] A second `./gradlew assembleDebug` reports `cargoNdkDebug` and `uniffiBindgenDebug`
  `UP-TO-DATE`; changing a `.rs` file in `hoard-core` reruns both.
- [x] `cargo xtask android` builds the APK and passes, printing a verdict for each
  packaged library.
- [x] `cargo test -p xtask` has tests showing the 16 KB check fails for a library with a
  `LOAD` segment aligned to 4 KB, for one stored at an offset that is not a multiple of
  16 KB, and for one stored compressed; and passes for an aligned one.
- [x] `cargo xtask check` passes locally with every step, `android` included, and the
  `licences` step passes with UniFFI in the dependency graph.
- [ ] The CI `android` job builds the APK and runs the 16 KB check; it and `ci` are green
  on the pull request.
- [ ] The APK is installed on the owner's phone and launched once, showing the string
  `hoard-core` returns from Rust; or this is stated under "Not verified".
- [x] `android.md`, `core.md`, `tooling.md`, `dependencies.md` and `android/README.md`
  describe what was built.

## Out of scope

- R8 keep rules and a minified release build (#12).
- Running on a 16 KB system (#13).
- The local-network permission rule (#14).
- The HTTP trait's timeouts and cancellation (#15), and the HTTP trait itself: no
  OkHttp, no `INTERNET` permission and no network security config yet. The first slice
  whose app makes a request adds them as `android.md` describes.
- Release signing and which ABIs ship besides `arm64-v8a` (android.md, Open).
- Publishing the APK as a CI artifact; Kotlin lint or tests.

## Plan

1. **Core surface.** `uniffi = "=0.33.0"` as a workspace dependency. `hoard-core` builds
   as `lib` and `cdylib`, calls `uniffi::setup_scaffolding!()`, and exports one
   function, `core_version() -> String`, with a Rust test. `crates/hoard-core/uniffi.toml`
   sets package `dev.beaw.hoard.core` and `android = true`. A new crate
   `crates/hoard-uniffi-bindgen` builds the `uniffi-bindgen` binary from the same UniFFI.
   No `strip` in the release profile.
2. **Licences.** `deny.toml` admits UniFFI's MPL-2.0 and whatever else the binding
   generator brings, as the owner decides.
3. **Gradle project** from the spike (commit `5287c43`): wrapper, AGP, Compose plugin,
   the `CargoNdkBuild` and `UniffiBindgen` task classes pointed at the root workspace and
   `hoard-core`, inputs limited to the crates the app compiles. App ID `dev.beaw.Hoard`,
   namespace `dev.beaw.hoard`, `minSdk` 31, `targetSdk` 37, `compileSdk` 37.2,
   `arm64-v8a` (`-Pabis=` adds others). One Compose screen showing `coreVersion()`.
4. **16 KB check in xtask, test-first.** Reads the APK itself, with no new dependency:
   the zip's central directory gives each `lib/<abi>/*.so`; it must be stored
   uncompressed at an offset that is a multiple of 16 KB, and every `LOAD` segment of a
   64-bit library must be aligned to `0x4000` or more; 32-bit libraries are reported as
   exempt. `cargo xtask android` runs `./gradlew assembleDebug` and checks the APK; a new
   check step `android` does the same.
5. **CI.** The `check` job adds `--skip android`; the `android` job installs the pinned
   SDK packages, JDK, Rust targets and cargo-ndk, then runs `cargo xtask android`.
   Together they are still exactly `cargo xtask check --for-main`.
6. **Documents** as listed in the acceptance checks; tick the roadmap box.
7. **Verify** the acceptance checks; install on the owner's phone if they are available;
   `finish-slice`.

## Decisions made here

Owner, 2026-12-08, each to be written into the design file named:

- `deny.toml` allows MPL-2.0 and `Apache-2.0 WITH LLVM-exception` outright, over
  per-crate exceptions (dependencies.md, tooling.md).
- CI's JDK 21 comes from `actions/setup-java` v6.3.0 (commit
  `d1374f8ac74474200d16ef8ecee22c7ae7a51880`), Temurin, over the runner's preinstalled
  JDK (dependencies.md).
- CI caches Gradle with `gradle/actions/setup-gradle` v6.4.1 (commit
  `8da46b539cd8fe6ab27ca75128919a18d757604c`), over `actions/cache` or no cache
  (dependencies.md).
- CI installs the pinned SDK packages with the runner's own `sdkmanager`, over
  `android-actions/setup-android` (tooling.md).
- CI gets cargo-ndk with `cargo install --locked`, cached by rust-cache, over
  `taiki-e/install-action` (tooling.md).
- setup-gradle runs with `cache-provider: basic` (MIT), over its default proprietary
  provider or setup-java's `cache: gradle`. Asked again after finding that the default
  provider is proprietary, which the first question had not said (dependencies.md).
- The `android` check step fails with an install hint where the toolchain is missing,
  rather than skipping (tooling.md).
- Plan approved as written, size medium, in this session on Opus 5.5.

## State

Implemented and committed: core surface, licences, Gradle project, 16 KB check with
tests, CI job, documents. Draft pull request #17 opened early to run CI; its `check` job
fails on the `slices` rule until the slice file is deleted. Local `cargo xtask check`
passes with every step; a fresh clone of the pushed branch builds the APK with no
warnings. The 16 KB check agreed with `zipalign -c -P 16` on the real APK and on a copy
repacked without alignment (which it failed). The generated Kotlin for a sync-only
surface imports only JNA, so kotlinx-coroutines is not added yet. Independent review
running.

## Next step

Wait for the CI `android` job and the review; act on both; then finish-slice step 5
(tick the roadmap, delete this file, `cargo xtask check --for-main`) and step 6.
