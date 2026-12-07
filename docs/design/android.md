# Android app

Kotlin and Jetpack Compose over the UniFFI bindings to `hoard-core`.

## Targets

- Android 12 or later (`minSdk` 31). Thumbnails are AVIF, which Android decodes natively
  from 12.
- `targetSdk` 37 (Android 17). `compileSdk` is 37.2: Compose 1.13 does not compile
  against 37.0.
- No Google Play Services anywhere, so the app can ship on F-Droid, as a direct APK, and
  on Play.
- Native libraries must be 16 KB page-size compliant; the check command verifies it
  ([how](#16-kb-page-size)).
- ABIs: `arm64-v8a`. Which others ship is **open**; the spike also built `x86_64`.

## Building the core in

Two Gradle tasks, written in `android/app/build.gradle.kts`, build the core into the
app. No third-party Gradle plugin sits between the build and the Rust toolchain; the
only plugins applied are the Android application plugin and the Compose compiler plugin.
The `spike-android-bindings` spike built this on 2026-12-06 with the versions in
[dependencies.md](dependencies.md#tooling), with no warnings.

1. **`cargoNdk<Variant>`** runs
   `cargo ndk -t <abi> --platform <minSdk> -o <dir> build --release --locked -p <crate>`
   with `ANDROID_NDK_HOME` set from the Android plugin's NDK directory. Its output
   directory has the `jniLibs` layout (`<abi>/lib<name>.so`).
2. **`uniffiBindgen<Variant>`** runs the workspace's own `uniffi-bindgen` binary (a crate
   whose `main` is `uniffi::uniffi_bindgen_main()`) on the host:
   `generate <dir>/<abi>/lib<name>.so --language kotlin --no-format --out-dir <dir>`.
   Its input is the first task's output, so the bindings and the library packaged
   beside them come from the same build.

Both are task classes with declared inputs and outputs, registered per variant and wired
in with the Android plugin's own API:

```kotlin
androidComponents {
    onVariants { variant ->
        val cargoNdk = tasks.register<CargoNdkBuild>("cargoNdk…") { /* sources, abis, ndk */ }
        variant.sources.jniLibs!!.addGeneratedSourceDirectory(cargoNdk, CargoNdkBuild::outputDir)

        val bindgen = tasks.register<UniffiBindgen>("uniffiBindgen…") {
            jniLibs.set(cargoNdk.flatMap { it.outputDir })
        }
        variant.sources.kotlin!!.addGeneratedSourceDirectory(bindgen, UniffiBindgen::outputDir)
    }
}
```

- The tasks' inputs are the Rust sources, `Cargo.toml`, `Cargo.lock`, each crate's
  `uniffi.toml` and `rust-toolchain.toml`. A second build reports both tasks
  `UP-TO-DATE`; a change to a `.rs` file reruns both. The configuration cache is on.
- **Cargo must not strip the library.** With `strip = true` in the release profile the
  generator reports "No UniFFI metadata found". The Android plugin strips the copy it
  packages.
- The generator reads the built library ("library mode"). It runs on the x86_64 host
  against the arm64 library, and its output is the same whichever ABI it reads.
  `generate src:<crate>`, which needs no build, omits the checksum verification that
  library mode generates, so it is not used.
- `uniffi.toml` sets `[bindings.kotlin]` `package_name` and `android = true`.
- The generated Kotlin calls the library through JNA, taken as the AAR
  (`net.java.dev.jna:jna:<version>@aar`), which carries `libjnidispatch.so`.
- **Without cargo-ndk** the same library comes from plain cargo with one variable:
  `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=<ndk>/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android31-clang`
  and `cargo build --release --target aarch64-linux-android`. Same size, same `NEEDED`
  list, same alignment, identical bindings. cargo-ndk is kept for what it adds: the
  `jniLibs/<abi>/` copy, the loop over ABIs, and the `CC` and `AR` variables a crate
  with C code needs.

The spike's task classes, app and stub core are in commit `5287c43` on the repository,
under `android/`. The `android-skeleton` slice builds the kept version from them.

### 16 KB page size

Checked on the APK, with tools from the SDK and NDK:

- `zipalign -c -P 16 -v 4 app.apk` passes: uncompressed libraries sit on 16 KB
  boundaries in the archive.
- `llvm-readelf -lW` on each 64-bit library shows every `LOAD` segment aligned to
  `0x4000` or more.

On 2026-12-06 all three libraries in the spike's APK passed, for `arm64-v8a` and
`x86_64`: the Rust library (NDK r30 links 16 KB-aligned with no flags added), JNA
5.19.1's `libjnidispatch.so`, and Compose's `libandroidx.graphics.path.so`. The Android
plugin reports that it cannot strip `libjnidispatch.so` and packages it as it is.

**Not observed: the app running on a 16 KB system.** The owner's phone runs 4 KB pages
and stays stock. The 16 KB emulator image for Android 17
(`system-images;android-37.0;google_apis_ps16k;x86_64`, revision 8) did not finish
booting in the build container on 2026-12-06: `system_server` crash-looped on an
unknown feature flag. No other image was tried.

## Scope

1. **Basic** (alongside the basic GNOME app): pair with a server, browse, search, view.
2. **Parity**: everything the desktop app does, including organizing, bulk operations,
   slideshows and administration.

## Platform pieces

- **HTTP:** one OkHttp client, shared three ways: it implements the core's HTTP trait,
  and it backs the image loader and the media player. The trait's shape, and what its
  implementation must do, is in [core.md](core.md#the-http-trait).
- **Core updates:** each listener the core offers is wrapped once as a Flow
  ([core.md](core.md#listeners)).
- **Images:** Coil 3, with per-request auth headers, and its companion zoom library in
  the viewer.
- **Video and audio:** AndroidX Media3, with a media session service for background
  audio.
- **Slideshows:** images are drawn by the image loader in Compose while a separate
  player in the service runs the soundtrack.
- **Pairing:** QR codes scanned with CameraX and zxing-cpp.
- **Adding media:** a share target for single and multiple items, and an in-app picker.
  Shared content is copied into app storage before upload, because the read permission
  ends with the sharing activity.
- **Uploads:** run under WorkManager as a foreground data-sync task so they survive the
  app leaving the screen. The worker drives the core's upload queue.
- **Token storage:** the platform keystore.

### The HTTP trait in Kotlin

What the spike's OkHttp implementation needed, beyond calling OkHttp:

- A call is awaited with `suspendCancellableCoroutine`, and `invokeOnCancellation`
  cancels the OkHttp call. That is the whole path by which a cancelled core task closes
  the connection.
- Blocking reads of a body run on `Dispatchers.IO`.
- A response body handed to the core holds the OkHttp response open until the core
  calls `release`, which cancels the call and closes the response. A release can arrive
  while a read is blocked on another thread; cancelling the call ends that read.
- Exceptions are classified in one function: `ConnectException`, `UnknownHostException`
  and `NoRouteToHostException` to `Connect`, `SocketTimeoutException` to `Timeout`,
  other `IOException`s to `Unexpected`. A read that fails because the core released
  the body is `Cancelled`.

## Network

The server may be reached over plain HTTP at an address the user supplies, so the app
permits cleartext traffic for every host, through a network security config:

```xml
<network-security-config>
    <base-config cleartextTrafficPermitted="true" />
</network-security-config>
```

`android:usesCleartextTraffic` is not used: it is deprecated, and ignored for apps that
target API 38 or later.

**Local-network permission.** Android 17 blocks an app that targets 37 from addresses on
the local network until the user grants `ACCESS_LOCAL_NETWORK`. The app declares the
permission and shows the system prompt only when the server address the user gives is
local: a private or link-local address, or a `.local` name
([decision 0013](../decisions/0013-local-network-permission-when-needed.md)).

- A server reached at its Tailscale address needs no permission.
- A blocked connection is not refused: it times out. When a local address times out,
  the app checks whether it holds the permission, so it can say which of the two
  happened.

## Observed on the owner's phone

2026-12-07, `spike-android-bindings`. Pixel 11 Pro, Android 17 (API 37.0), stock, 4 KB
pages, Tailscale connected, Wi-Fi on the desktop's LAN. A debug APK, `arm64-v8a`,
installed with `adb` over wireless debugging. The test server was plain HTTP on the
owner's desktop. Results were read from the app's log over `adb`; the owner confirmed
the screen showed every row filled in and none failed.

| Question | Observed |
|---|---|
| An async Rust function as a suspend function | Works. The call ran on the core's runtime threads and resumed the caller on the main thread. Cancelling the coroutine dropped the Rust future within 2 ms |
| The HTTP trait implemented with OkHttp | Works. The core made a GET through it and parsed the answer. Bodies of 64 KiB, 1 MiB and 4 MiB arrived intact in both directions. A refused connection, an exception thrown in Kotlin and a 404 each arrived in Rust as the expected typed result. Cancelling the core's task cancelled the OkHttp call 14 ms later and the server saw the connection close |
| A stream of updates as a Flow | Works. 1,000 callbacks arrived in order; cancelling the collection stopped the core's task. Each callback arrives on a new Java thread object: 100,000 took 5.3 seconds |
| A streamed HTTP response through the trait | Works in both shapes tried, each collected for 60 seconds from a server sending an event every 250 ms: pushed into a sink, 239 events; pulled by the core, 240. None batched. The pulled shape is the design ([decision 0012](../decisions/0012-streamed-responses-are-pulled.md)) |
| Built by a plain Gradle task | Works, as [above](#building-the-core-in) |
| 16 KB | Alignment verified on the APK. Not run on a 16 KB system |
| Plain HTTP over Tailscale | Works with the network security config above, to the desktop's `100.x` address, with no permission declared |
| The local-network permission | Not involved for the Tailscale address. Required for the desktop's LAN address (`192.168.x`): the connection timed out without it, whether the permission was undeclared or declared and not yet granted, and worked once the owner tapped Allow. The same LAN address answered from the phone's `adb` shell throughout |

Not observed:

- the app on a 16 KB system;
- a MagicDNS name in place of the `100.x` address;
- mobile data with Wi-Fi off;
- a tailnet subnet router in front of a LAN address;
- Android 16 or earlier;
- a minified release build.

## Open

- **R8 rules.** JNA and the generated bindings are reached by reflection and from native
  code. The spike ran a debug build only; the first minified build has to find the keep
  rules they need.
- **A run on a 16 KB system**, on an emulator image that boots or a device set to 16 KB.
- **MagicDNS names.** A tailnet name resolves to a `100.x` address, which worked; the
  name itself was not tried.
