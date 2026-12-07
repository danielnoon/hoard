# Slice: spike-android-bindings

- Milestone: M0
- Design areas: [core.md](../design/core.md), [android.md](../design/android.md),
  [tooling.md](../design/tooling.md), [dependencies.md](../design/dependencies.md),
  [decision 0005](../decisions/0005-platform-http-behind-a-trait.md)
- Model: large. The hardest decision is the shape of the HTTP trait and of the callback
  stream across the binding layer, which the whole core will be built on. Run on:
  Fable 5.2

## Goal

Each risky assumption about the Android app calling a Rust core through UniFFI has an
answer observed on the owner's Pixel (Android 17), written with its date into
`android.md` and `core.md`, with the trait and callback shapes that worked described for
the real core to follow.

## Acceptance checks

Checks marked **phone** are observed on the owner's phone: I read them from logcat over
adb, and the owner confirms what the app's result screen shows. Each result is recorded
in **State** with its date before it goes into a design file.

Build:

- [x] `./gradlew :app:assembleDebug` in `android/`, from a clean tree, produces an APK
  holding `lib/arm64-v8a/libhoard_spike.so` and the generated Kotlin bindings. The only
  Gradle plugins applied are `com.android.application` and
  `org.jetbrains.kotlin.plugin.compose`; the Rust build and the binding generator run in
  tasks written in the build file.
- [x] A second `./gradlew :app:assembleDebug` with nothing changed reports the Rust and
  bindgen tasks `UP-TO-DATE`, and touching a `.rs` file reruns them. If not achievable,
  the reason is recorded.
- [x] The same library builds with no cargo-ndk, using only cargo's linker environment
  variables, or the failure is recorded. The finding says whether cargo-ndk earns its
  place.

Bindings (**phone**):

- [x] An async Rust function that awaits a tokio timer is called as a Kotlin `suspend
  fun` and returns its value.
- [x] Cancelling the calling coroutine drops the Rust future: a drop guard in Rust logs
  it.
- [x] `HttpClient`, a Rust trait with async methods, is implemented in Kotlin with
  OkHttp. Through it the core GETs a JSON body from the desktop server and returns a
  value parsed in Rust.
- [x] A 4 MiB request body and a 4 MiB response body cross the trait intact (BLAKE3 or
  length-plus-checksum computed on both sides match). The time taken is recorded, as
  input to the tus chunk size.
- [x] Errors cross as typed values: a refused connection arrives in Rust as the trait's
  connect error, and an unexpected Kotlin exception arrives as the catch-all error, not
  a crash.
- [x] Cancelling a core call that is waiting on HTTP cancels the OkHttp call: the server
  logs the client disconnect.
- [x] A listener callback delivers 1,000 ticks from a core task, in order, to a Kotlin
  `Flow`. Cancelling the collection stops the Rust task (logged). The thread the
  callback arrives on is recorded.
- [x] A streamed HTTP response crosses the trait: the server's event stream arrives in
  Kotlin as a `Flow` by way of OkHttp, the trait, a parser in Rust and the listener.
  Events arrive as they are sent (timestamps, not one batch), for at least 60 seconds;
  cancelling closes the connection (server log). Both candidate shapes are tried (see
  Plan step 5) and one is recommended, with the reason.

Platform:

- [x] `zipalign -c -P 16 -v 4` passes on the APK, and `llvm-readelf -lW` shows every
  `LOAD` segment of every arm64 `.so` in it (ours and JNA's `libjnidispatch.so`) aligned
  to 0x4000. The phone's own page size (`adb shell getconf PAGE_SIZE`) is recorded.
- [x] **phone**: with cleartext permitted by a network security configuration, a
  plain-HTTP request to the desktop's Tailscale address (`100.86.205.45`) succeeds.
- [x] **phone**: the local-network permission, with the app targeting API 37: (a) the
  Tailscale address without `ACCESS_LOCAL_NETWORK`; (b) the desktop's LAN address
  (`192.168.0.141`) without it, as the control that shows the restriction is active;
  (c) the LAN address with the permission granted. All three outcomes are recorded.

Close-out:

- [x] Every item above has a dated finding in `android.md` or `core.md`;
  `dependencies.md` carries the versions used and the new entries; anything that
  contradicts decision 0005 or a design file went through the `pivot` skill.
- [x] The roadmap has the `android-skeleton` slice with a pointer to the commit that
  holds the spike's code, and this slice's box is ticked.
- [ ] The spike's code and this file are deleted, and `cargo xtask check --for-main`
  passes.

## Out of scope

- **Keeping the Android project.** The owner wants the Gradle task and project skeleton
  kept. That is the next slice, `android-skeleton` (added to the roadmap here): `android/`
  restored from this spike's history and cut down, a minimal UniFFI surface in
  `hoard-core`, the CI `android` job building it, the 16 KB check in the check command,
  MPL-2.0 in `deny.toml`. This slice's pull request is documents only.
- The real HTTP trait contract and the shared test suite both platforms pass: M1,
  "Core: HTTP trait and API client". This slice hands it a recommended shape.
- A minified release build (R8 keep rules for JNA and the generated code), signing, and
  the 32-bit and x86 ABIs: `android-skeleton` and M2. Recorded as open in `android.md`.
- TLS, secure storage, sharing the OkHttp client with Coil and Media3, WorkManager.
- The experimental JNI backend added in UniFFI 0.33: noted as a fact, not tried.
- Booting the owner's phone in 16 KB mode. The owner's phone stays stock.

## Plan

Everything the spike builds lives under `android/` and is deleted at the end:
`android/` is the Gradle project (`settings.gradle.kts`, `app/`), `android/spike/` is a
standalone Cargo workspace (stub core `hoard-spike`, and a `uniffi-bindgen` binary) so
the root workspace, `Cargo.lock` and `cargo xtask check` are untouched, and
`android/spike/server.py` is the desktop test server (Python standard library only).

1. **Toolchain in the container** (owner approved each; nothing on the host image):
   `sudo apt install openjdk-21-jdk-headless`; Android command-line tools unpacked to
   `~/Android/Sdk/cmdline-tools/latest`; licences accepted on the owner's behalf
   (authorised 2026-12-06) for `platform-tools`, `platforms;android-37.2`,
   `build-tools;37.0.0`, `ndk;30.0.16248370`; `rustup target add aarch64-linux-android`;
   `cargo install --locked cargo-ndk@4.1.2`; Gradle 9.9.3 fetched once to generate the
   wrapper, pinned with its SHA-256.
2. **Stub core** (`android/spike/core`, UniFFI 0.33.0 proc macros, tokio 1.54.1,
   async-trait 0.1.92). Written test-first against an in-memory `HttpClient`, which also
   shows the trait can be faked as decision 0005 expects. Surface:
   - `Core::new(http: Arc<dyn HttpClient>)`, owning a multi-thread tokio runtime.
   - `async fn ping(delay_ms)`; `async fn fetch_hello(base_url)`;
     `async fn echo(base_url, size)`; a deliberately slow call for the cancel checks.
   - `fn subscribe_ticks(listener) -> Arc<Subscription>` and
     `fn watch_events(base_url, listener) -> Arc<Subscription>`; `Subscription::cancel`.
   - `HttpClient` (`#[uniffi::export(foreign)]`, `#[async_trait]`): records for request
     and response, a `HttpError` enum with a catch-all that implements
     `From<UnexpectedUniFFICallbackError>`.
   - Two ways to run exported async work are compared and one recommended: awaiting
     directly under `async_runtime = "tokio"`, and spawning on the core's own runtime
     and awaiting the handle with abort-on-drop. This decides what "the core owns its
     runtime" means in practice.
3. **Gradle project** (AGP 9.5.3, Kotlin 2.4.21, Gradle 9.9.3, compileSdk and targetSdk
   37, minSdk 31, NDK r30, arm64-v8a only). Two task classes in `app/build.gradle.kts`
   with declared inputs and outputs: one runs `cargo ndk ... build --release` into a
   `jniLibs` layout, one runs the binding generator against the built library. Wired
   with `variant.sources.jniLibs` and `variant.sources.kotlin`
   `.addGeneratedSourceDirectory`. If Gradle 9.9.3 or Kotlin 2.4.21 fails with AGP 9.5.3,
   fall back (Gradle 9.8.2) and record the pair that works.
4. **App**: one Compose screen (Compose BOM 2026.12.00, activity-compose 1.13.0,
   kotlinx-coroutines-android 1.11.0, OkHttp 5.5.1, JNA 5.19.1 as AAR). A server URL
   field, a "Run checks" button, one row per check with pass or fail and detail; every
   result also goes to logcat under one tag, and the checks can be started by an intent
   extra so I can run them over adb. Cleartext through `networkSecurityConfig`.
5. **The streaming shapes.** Tried in this order; the write-up recommends one:
   - *Push*: `async fn stream(request, sink: Arc<dyn BodySink>)`, Kotlin feeding chunks
     to a Rust object whose `async fn on_chunk` gives backpressure. This is what
     `core.md` describes today.
   - *Pull*: `async fn open(request) -> Arc<dyn ResponseBody>` with
     `async fn next_chunk() -> Option<Vec<u8>>`, the Rust side pulling. Cancellation is
     dropping the body.
   Judged on: works at all, backpressure, cancellation reaching OkHttp, error paths,
   threads involved, how much hand-written Kotlin each needs.
6. **Static checks** on the APK (16 KB), then the cargo-ndk comparison.
7. **Phone session** with the owner (steps and checklist below).
8. **Write-up**: findings into `android.md` (build, 16 KB, cleartext, local-network
   permission, versions that work together) and `core.md` (the recommended trait,
   callback and runtime shapes, as Rust and Kotlin signatures); `dependencies.md`
   updated; `pivot` skill for anything that changes a design file's decision.
9. **Close-out** with `finish-slice`: merge `main` (the parallel `spike-avif-throughput`
   slice touches the roadmap, `dependencies.md`, the open-questions table and the
   decision index; renumber a decision record if the number was taken), independent
   review, delete the spike code and this file, `cargo xtask check --for-main`, pull
   request.

### Phone session: what the owner does

Prerequisites: the phone on the same Wi-Fi/LAN as the desktop, Tailscale connected on
the phone, Developer options enabled.

1. Settings > System > Developer options > **Wireless debugging**: on. Tap **Pair device
   with pairing code**. Tell me the IP address, port and six-digit code shown (or run
   the `adb pair` command I give you yourself).
2. On the Wireless debugging screen, tell me the **IP address & port** shown at the top
   (it differs from the pairing port). I connect and install the app.
3. Open **Hoard spike** if it is not already open. I start the checks over adb.
4. Confirm for each row what the screen shows:
   - [ ] async call: pass
   - [ ] cancel drops the Rust future: pass
   - [ ] GET through OkHttp: pass
   - [ ] 4 MiB echo: pass, with a time
   - [ ] typed errors: pass
   - [ ] cancel reaches OkHttp: pass
   - [ ] 1,000 ticks as a Flow: pass
   - [ ] event stream, push shape: events counting up live for 60 s
   - [ ] event stream, pull shape: events counting up live for 60 s
   - [ ] Tailscale address without the permission: pass or blocked
   - [ ] LAN address without the permission: pass or blocked
5. For the local-network round I install a build that declares the permission. When
   Android asks to allow access to devices on the local network, tap **Allow**, then
   confirm:
   - [ ] LAN address with the permission: pass
6. Tell me anything that looked wrong: a crash dialog, a frozen screen, rows that
   stayed empty.
7. Afterwards: uninstall **Hoard spike**, and under Wireless debugging remove the paired
   computer if you want it gone.

## Decisions made here

All from the owner on 2026-12-06. Each is written into the named file during step 8.

| Decision | Goes into |
|---|---|
| Android SDK, NDK and JDK live in the session container (`~/Android/Sdk`, apt JDK), not on the host | tooling.md |
| The APK reaches the phone by adb wireless debugging; the phone is a Pixel on Android 17, stock | android.md |
| SDK licences accepted on the owner's behalf for the four packages in Plan step 1 | this file only |
| UniFFI 0.33.0 with the standard JNA Kotlin generator (MPL-2.0 accepted as a dependency licence) | dependencies.md |
| tokio 1.54.1 as the core's runtime | dependencies.md |
| async-trait 0.1.92 for async methods on Kotlin-implemented traits | dependencies.md |
| cargo-ndk 4.1.2, and record whether a build without it works | dependencies.md, android.md |
| OpenJDK 21; Gradle 9.9.3 (fall back and record if it fails); AGP 9.5.3; Kotlin 2.4.21 | dependencies.md |
| OkHttp 5.5.1; JNA 5.19.1 (taken under Apache-2.0); kotlinx-coroutines 1.11.0; Compose BOM 2026.12.00 with activity-compose 1.13.0 | dependencies.md |
| NDK r30 (30.0.16248370); compileSdk and targetSdk 37, minSdk 31; build-tools 37.0.0 | dependencies.md, android.md |
| The phone is not put into 16 KB mode | android.md |
| The Android skeleton is kept, in a separate slice `android-skeleton` after this one | ROADMAP.md |

| Try a 16 KB emulator in the container, time-boxed (approved with the plan); after the Android 17 image proved broken, stop there (2026-12-07) | android.md |
| SDK platform 37.2 in place of 37.0, because Compose 1.13 needs it (told to the owner 2026-12-06 with the build report) | dependencies.md |
| The streamed response is pulled, not pushed (owner, question tool, 2026-12-07, through the `pivot` skill) | decision 0012, core.md |
| Declare `ACCESS_LOCAL_NETWORK` and ask only for a local server (owner, question tool, 2026-12-07, through the `pivot` skill) | decision 0013, android.md |

## Research read on 2026-12-06 (to verify, not yet findings)

- Android 17 enforces `ACCESS_LOCAL_NETWORK` (runtime, NEARBY_DEVICES group) only for
  apps targeting 37. The definition of "local network" lists 100.64.0.0/10 but excludes
  VPN interfaces; whether a tailnet peer needs the permission is not stated anywhere.
  A blocked TCP connect is said to time out.
- `android:usesCleartextTraffic` is deprecated and ignored for apps targeting 38 and
  later; `networkSecurityConfig` is the mechanism to use.
- UniFFI 0.33: `#[uniffi::export(foreign)]` is the current spelling (`with_foreign`
  deprecated; `callback_interface` soft-deprecated). Async trait methods need
  `async_trait`. Kotlin drives the polling of exported futures; cancelling the coroutine
  frees the Rust future. Generated code needs minSdk 28 unless `java_8_compatible` is
  set. No stream type.
- NDK r28 and later link 16 KB-aligned by default. JNA 5.17.0 and later are reported
  16 KB-clean.
- AGP 9.x has Kotlin built in; applying `org.jetbrains.kotlin.android` fails the build.
  AGP 9.5 names Gradle 9.6.0 as minimum; Kotlin's table does not yet list AGP 9.5 or
  Gradle 9.9.
- cargo-ndk has had no release since 4.1.2 (2025-08-09); its repository had commits up
  to 2026-10-17.

## State

2026-12-06, before the phone session. Toolchain installed in the container (JDK 21 by
apt; SDK at `~/Android/Sdk` with platform-tools 37.0.3, platform 37.2, build-tools
37.0.0, NDK r30; Rust targets `aarch64-linux-android` and `x86_64-linux-android`;
cargo-ndk 4.1.2). The spike is written and builds: `android/` (Gradle project),
`android/spike/` (Rust workspace, `server.py`, `check-16kb.sh`). 22 Rust tests pass
(`cargo test` in `android/spike`). Environment needed for every Gradle run in this
container: `ANDROID_HOME=$HOME/Android/Sdk` and
`JAVA_TOOL_OPTIONS=-XX:-UseContainerSupport` (see the first finding).

Observed so far (to be written into the design files in step 8):

- **Build passes** with Gradle 9.9.3, AGP 9.5.3, Kotlin 2.4.21, Compose BOM 2026.12.00,
  JDK 21: no warnings, no fallback needed. `./gradlew :app:assembleDebug` builds the
  Rust library and the bindings; plugins applied are only the Android application
  plugin and the Compose compiler plugin.
- **This container only:** the JVM prints a cgroup warning on stdout here, and AGP's
  JDK-image step parses `jlink --version` output and fails on it ("Could not determine
  Java version"). `JAVA_TOOL_OPTIONS=-XX:-UseContainerSupport` silences it. Not a
  project problem; goes into tooling.md as a note on the build environment.
- **Compose BOM 2026.12.00 (Compose 1.13.1) needs compileSdk 37.1 or later.** Platform
  `android-37.0` was swapped for `android-37.2`
  (`compileSdk { version = release(37) { minorApiLevel = 2 } }`). The owner approved
  "platform 37"; this is a different minor of it and they are to be told.
- **Up-to-date checks work:** second build reports `cargoNdkDebug` and
  `uniffiBindgenDebug` `UP-TO-DATE`; appending a line to a `.rs` file reruns both.
  Configuration cache is on and reused.
- **The binding generator needs an unstripped library.** With `strip = true` in the
  cargo release profile it reports "No UniFFI metadata found". Cargo must not strip; AGP
  strips the packaged copy itself.
- **Library mode against the arm64 `.so` works on the x86_64 host**, and the output is
  byte-identical whichever build produced the library. `generate src:<crate>` (new in
  0.33, no build needed) gives the same API but omits the checksum verification that
  library mode generates, so library mode is the one to use.
- **cargo-ndk 4.1.2 works with NDK r30 and Rust 1.100.1.** Without it, one variable is
  enough for this pure-Rust crate:
  `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=<ndk>/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android31-clang`
  with `cargo build --target aarch64-linux-android`: same size, same `NEEDED` list, same
  alignment, identical bindings. cargo-ndk adds the `jniLibs/<abi>/` copy, the
  multi-ABI loop and the `CC`/`AR` variables a crate with C code would need.
- **16 KB, static:** `zipalign -c -P 16 -v 4` passes; all three arm64 libraries in the
  APK have `LOAD` alignment 0x4000: `libhoard_spike.so` (no linker flags added),
  JNA 5.19.1's `libjnidispatch.so`, and Compose's `libandroidx.graphics.path.so`.
  AGP reports it cannot strip `libjnidispatch.so` and packages it as is.
- **UniFFI 0.33.0 shape findings from compiling:**
  - A Kotlin-implemented trait's async method cannot return `Arc<dyn OtherTrait>`
    directly: "implementation of `FfiConverterArc` is not general enough". Returning a
    record that holds the `Arc<dyn OtherTrait>` compiles.
  - A trait method named `close` (or `destroy`) collides with the `AutoCloseable` class
    generated for the trait: "Conflicting overloads". Named `release` instead.
  - An error variant field named `message` shadows `Throwable.message` in Kotlin, which
    then reads `message=...`. Named `detail` instead.
  - An error enum can be passed as a value (`Option<HttpError>` arrives as
    `HttpException?`).
  - The generated code imports `androidx.annotation` and launches Kotlin
    implementations of async trait methods on `GlobalScope`.

- **16 KB emulator, not observed.** Tried 2026-12-06 in the container (KVM usable),
  emulator 37.3.10 with `system-images;android-37.0;google_apis_ps16k;x86_64` rev 8
  (5.3 GB unpacked, more than the 3 GB the owner was told). With
  `-gpu swiftshader_indirect` the emulator segfaults about 17 s in. With
  `-gpu swangle_indirect` it stays up and `getconf PAGE_SIZE` reports 16384, but
  `system_server` crash-loops (`IllegalArgumentException: Invalid feature flag:
  android.security.aapm_feature_disable_insecure_wifi_autojoin`), so Android never
  finishes booting and no app can be installed. The image and the AVD were deleted. An
  x86_64 build of the APK (`-Pabis=arm64-v8a,x86_64`) passes the static 16 KB check
  too. Another image (Android 16, `android-36.1` ps16k) is a further multi-GB download:
  ask the owner before trying it, and only if the phone reports 4 KB pages.

**Phone session, 2026-12-07.** Pixel 11 Pro, Android 17 (API 37.0, build
CD1A.261005.003), stock, 4 KB pages (`getconf PAGE_SIZE` 4096), Tailscale connected
(`tun0` 100.95.194.119), Wi-Fi on the desktop's LAN (192.168.0.39). Debug APK, arm64.
Results read from logcat over adb; the owner confirmed the screen showed the rows
filling in with no red and no dialog.

| Check | Result |
|---|---|
| Library loads | pass |
| Async call as suspend fun | pass, both runtime shapes. Direct: polled on Kotlin's threads. Spawned: ran on `hoard-core`. The caller resumed on `main` |
| Cancel drops the Rust future | pass, 2 ms in both shapes |
| GET through OkHttp | pass: 200, `n=42` parsed in Rust |
| Bodies each way | pass: 64 KiB 19 ms, 1 MiB 124 ms, 4 MiB 217 ms round trip, intact both ways (server and core agree) |
| Typed errors | pass: refused port -> `Connect`; `IllegalStateException` thrown in Kotlin -> `Unexpected`; 404 -> `Ok 404` |
| Cancel reaches OkHttp | pass: call cancelled and Rust task dropped 14 ms after cancel; server logged the disconnect at 1.0 s |
| 1,000 ticks as a Flow | pass, in order; 1,001 Java threads over 2 OS threads; task stopped on cancel. 3.9 s for 1,000 ticks at a 1 ms interval |
| Callback throughput | 100,000 callbacks in 5.3 s (18,800/s), each on a new Java thread object |
| Event stream, push | pass: 239 events in 60 s, first after 278 ms, gaps 100-411 ms; server logged the disconnect at 59.8 s |
| Event stream, pull | pass: 240 events in 60 s, first after 31 ms, gaps 60-406 ms; server logged the disconnect at 60.0 s |
| Tailscale address, permission not declared | `Ok 200` (server saw 100.95.194.119) |
| LAN address, permission not declared | connect timeout after the 5 s limit |
| Both, permission declared but not granted | same: Tailscale `Ok 200`, LAN timeout |
| LAN address, permission granted (owner tapped Allow in the system dialog) | `Ok 200` (server saw 192.168.0.39) |
| Control: LAN address from the phone's adb shell (`nc`) | answered, so the path and firewall were open while the app timed out |

Other things seen in the session:

- The first run froze the screen: the app tried to draw a row holding 200,000 thread
  names. An app bug, fixed (rows now show counts, capped at 600 characters). It is how
  the per-callback thread behaviour was noticed.
- `adb pair` to the phone's Tailscale address failed ("protocol fault"); pairing and
  connecting on its LAN address, found by `adb mdns services`, worked.
- 16 KB: the owner chose on 2026-12-07 not to try a second emulator image. Alignment is
  verified statically; no run on a 16 KB system was observed.
- Not observed: a MagicDNS name instead of the 100.x address; mobile data with Wi-Fi
  off; a minified release build.

Cleaned up: app uninstalled from the phone, adb disconnected, test server stopped,
emulator package removed. `~/Android/Sdk` (2.7 GB) stays for `android-skeleton`.

All acceptance checks above **Close-out** are done.

## Next step

2026-12-07: the findings are written (`core.md`, `android.md`, `tooling.md`,
`dependencies.md`, decisions 0012 and 0013, the roadmap, the open-questions table) and
`main` is merged in. What remains is `finish-slice`: independent review on Fable, delete
`android/` except `README.md` (restore it from `main` and point it at
`android-skeleton`) and this file, `cargo xtask check --for-main`, pull request. The
spike's code stays reachable in commit `5287c43`.
