# Android app

Kotlin and Jetpack Compose over the UniFFI bindings to `hoard-core`. The Gradle project
is `android/`: application ID `dev.beaw.Hoard`, Kotlin package `dev.beaw.hoard`, and the
generated bindings in `dev.beaw.hoard.core`. The app makes the core, holds its screens
on a Navigation 3 back stack and opens on the first pairing screen while no library is
paired ([The app's structure](#the-apps-structure)). Its text comes from
`res/values/strings.xml`, generated from the strings catalog ([strings.md](strings.md))
and never edited by hand.

The screens M2 builds are designed in [android-screens.md](android-screens.md). This
file is the platform under them.

## Targets

- Android 12 or later (`minSdk` 31). Thumbnails are AVIF, which Android decodes natively
  from 12.
- The app shows the [set](server.md#formats) with the platform's own decoders and
  bundles none: every item's file is in a format Android's documents promise from
  Android 12, or one of the five the set takes beyond them (H.264's High profile, FLAC
  beyond stereo at 48 kHz, AV1 on Android 12 and 13, an AVIF with full chroma, a WAV
  of more than 16 bits: [server.md](server.md#the-set)). What a phone has no decoder for
  never reaches it, because the library converts it
  ([decision 0071](../decisions/0071-hoard-takes-only-media-in-a-fixed-set-of-formats.md)).
  Read on 2026-12-16: HEIC and 10-bit AVIF are "device optional", and the platform has
  no JPEG XL, TIFF or APNG; none of Media3's software decoder modules is published as
  a library (each is built from source with the NDK), so they are not a way round.
- `targetSdk` 37 (Android 17). `compileSdk` is pinned in `android/app/build.gradle.kts`
  and must be 37.1 or later: Compose 1.13 does not compile against 37.0.
- No Google Play Services anywhere, so the app can ship on F-Droid, as a direct APK, and
  on Play.
- Native libraries must be 16 KB page-size compliant, [checked on the debug and release
  APKs](#16-kb-page-size) by `cargo xtask check` and by CI whenever a change can affect
  the app. A plain `./gradlew assembleDebug` does not check.
- ABIs: `arm64-v8a` alone ships
  ([decision 0102](../decisions/0102-ci-signs-the-android-release-on-a-tag.md)).
  `-Pabis=arm64-v8a,x86_64` adds the emulator's.

## Building the core in

`versionName` is the text of the repository's `VERSION` file, which About shows, and
`versionCode` is what `.github/scripts/version.sh code` makes of it
([tooling.md](tooling.md#the-version-a-build-shows)). A name the script refuses fails the
Gradle build.

`release` is minified and resource-shrunk by R8 (`proguard-android-optimize.txt` and
`android/app/proguard-rules.pro`) and unsigned: `./gradlew assembleRelease` writes
`app/build/outputs/apk/release/app-release-unsigned.apk`. CI signs it with the release key
when a tag `v*` is pushed ([tooling.md](tooling.md#signing-the-android-release)); Gradle
never has that key, and no build on a computer is signed with it. A third build type, `profile`, is
`release` signed with the debug key, with the same application id, so it installs over a
debug build and keeps its data. It is the build to run on a phone and judge speed by: a
debug build is never used for judging speed (it ran All at 7.9% janky frames where an
unminified `profile` ran it at 0.49%, 2026-12-11). `./gradlew assembleProfile` builds it.
For `arm64-v8a` it is 12.2 MB minified and 47.6 MB without minifying (2026-12-24).

**The keep rules** (`proguard-rules.pro`) cover what R8 cannot see the use of. The JNA AAR
ships none (read in 5.19.1); kotlinx.serialization and zxing-cpp ship their own.

| Rule | Why |
|---|---|
| All of `com.sun.jna`, and the public members of what extends a JNA type; `-dontwarn java.awt.*` | JNA's native library looks its classes and members up by name (JNA's FAQ) |
| In `dev.beaw.hoard.core`: the classes that extend a JNA type and the names of `native` methods; every `Callback` | JNA reads `Structure` fields by the names their `FieldOrder` lists, binds the `external` functions `Native.register` is given to the core's symbols by name, and calls a callback's method from native code |
| `-keepnames` for every implementation of `NavKey` | Navigation 3 saves a key's class name with the back stack and restores it with `Class.forName`, so a name R8 chose would differ after an update |
| `-keepnames` for every `Parcelable`, and for Material 3's `SheetValue` and `NavigationSuiteScaffoldValue` | Saved state names each `Parcelable` by class (Compose's snapshot state is one) and each enum saved as itself; the bottom sheet's and the navigation bar's savers save those two |

**Saved state and updates** (emulator, API 37, 2026-12-24). The last two rules are for a
build restoring what another build saved, which has not been seen to happen: `adb install`
over the app removed its activity, and the saved state with it, whether the app was
stopped with its process alive or already dead. Text typed into Pair with a link came back
after `am kill`, and did not after an install: debug to minified, minified without these
rules' `Parcelable` to minified with it, and a build over itself. Nothing crashed. Android
12 to 16 were not tried.

A rule added later names the failure it answers. `mapping.txt`, under
`app/build/outputs/mapping/release/`, shows what each class was renamed to, and reads an
obfuscated stack trace.

**The minified app on the emulator** (`android-release-build`, API 37, 2026-12-24, the
`profile` build for `x86_64` with a scratch library): paired with a link; thumbnails; a
picture; an AV1 video; a FLAC sound, which played on after Home; a tag
searched for; an item's details; Settings, About, Licence and Open-source licences; an
item added to the library appearing without a reload; `am kill` on Settings and on
Open-source licences each returning there. The log held no `ClassNotFoundException`,
`NoSuchMethodError`, `UnsatisfiedLinkError` or serialization error from the app. The
emulator's H.264 and VP9 decoders failed on the test videos, as
[before](android-screens.md), and so did the debug build's on the H.264 one.

`cd android && ./gradlew assembleDebug` builds the APK, with the toolchain in
[tooling.md](tooling.md#android-toolchain). Two Gradle tasks, written in
`android/app/build.gradle.kts`, build the core into the app. No third-party Gradle plugin
sits between the build and the Rust toolchain; the only plugins applied are the Android
application plugin, the Compose compiler plugin, the Kotlin serialization plugin, for
[the back stack's keys](#platform-pieces), and AboutLibraries' Android plugin, for the
[open-source licences](#the-apps-structure). Versions are in
[dependencies.md](dependencies.md) (its Android and Tooling tables).

1. **`cargoNdk<Variant>`** runs, in the repository root,
   `cargo ndk -t <abi> --platform <minSdk> -o <dir> build --release --locked -p hoard-core`
   with `ANDROID_NDK_HOME` set from the Android plugin's NDK directory, adding
   `--features http-testing` for the `httpTesting` build type only
   ([below](#the-contract-suite-from-kotlin)). Its output
   directory has the `jniLibs` layout (`<abi>/libhoard_core.so`).
2. **`uniffiBindgen<Variant>`** runs the workspace's own `uniffi-bindgen` binary, from
   the `hoard-uniffi-bindgen` crate (its `main` is `uniffi::uniffi_bindgen_main()`), on
   the host: `cargo run --quiet --locked -p hoard-uniffi-bindgen -- generate
   <dir>/<abi>/libhoard_core.so --language kotlin --no-format --out-dir <dir>`.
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

- `cargoNdk` reads the root `Cargo.toml` and `Cargo.lock`, `rust-toolchain.toml`,
  `VERSION`, `.cargo/`, `hoard-core` with its `uniffi.toml`, and `hoard-api` and
  `hoard-query`,
  which the core depends on. `uniffiBindgen` reads
  the same plus `hoard-uniffi-bindgen`. The same crates make CI's `android` job run
  ([tooling.md](tooling.md#path-filters)); a crate the core comes to depend on joins
  both lists. A second build reports both tasks `UP-TO-DATE`; a
  change to a `.rs` file reruns both (Gradle compares contents, so touching a file does
  not). The configuration cache is on.
- **Cargo must not strip the library.** With `strip = true` in the release profile the
  generator reports "No UniFFI metadata found". The Android plugin strips the copy it
  packages.
- The generator reads the built library ("library mode"). It runs on the x86_64 host
  against the arm64 library. Its output was byte-identical from the `arm64-v8a` and the
  `x86_64` library (compared 2026-12-07), so the task reads the first ABI's.
  `generate src:<crate>`, which needs no build, omits the checksum verification that
  library mode generates, so it is not used.
- `crates/hoard-core/uniffi.toml` sets `[bindings.kotlin]` `package_name` and
  `android = true`.
- The generated Kotlin calls the library through JNA, taken as the AAR
  (`net.java.dev.jna:jna:<version>@aar`), which carries `libjnidispatch.so`. Async
  functions and foreign traits also import `androidx.annotation` and
  `kotlinx.coroutines`; the app declares `kotlinx-coroutines-android`. Compose brings
  `androidx.annotation`; a module without Compose declares it.
- **Without cargo-ndk** the same library comes from plain cargo with one variable:
  `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=<ndk>/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android31-clang`
  and `cargo build --release --target aarch64-linux-android`. Same size, same `NEEDED`
  list, same alignment, identical bindings. cargo-ndk is kept for what it adds: the
  `jniLibs/<abi>/` copy, the loop over ABIs, and the `CC` and `AR` variables a crate
  with C code needs.

### 16 KB page size

`cargo xtask android` builds the debug APK and the release APK and checks every
`lib/<abi>/*.so` in each; it is also the `android` step of `cargo xtask check`, and CI's `android` job runs it
([tooling.md](tooling.md#the-check-command)). It reads the APK itself, in
`xtask/src/page_size.rs`, with no tool from the SDK:

- Each library is stored uncompressed, at an offset in the archive that is a multiple of
  16 KB. This is what `zipalign -c -P 16 -v 4 app.apk` checks; on 2026-12-08 both
  reported the same offsets, on the real APK and on a copy repacked without alignment.
  A compressed library fails, 32-bit or not, since the check does not decompress it:
  the Android plugin stores libraries uncompressed for `minSdk` 23 and later, so one
  arriving compressed means the build changed.
- Every `LOAD` segment of a 64-bit library is aligned to `0x4000` or more, as
  `llvm-readelf -lW` shows. Uncompressed 32-bit libraries are reported as exempt.
- `lib/arm64-v8a/libhoard_core.so` is present, so a build that lost the core fails.

`cargo xtask android --apk <path>` checks a given APK instead of building one. The
check's tests build small zip archives and ELF files in memory to show each failure.

Every library in the APK passes, among them the Rust library (NDK r30 links 16 KB-aligned
with no flags added), JNA 5.19.1's `libjnidispatch.so`, and Compose's
`libandroidx.graphics.path.so`. The spike also saw them pass for `x86_64`. The Android
plugin reports that it cannot strip `libjnidispatch.so` and packages it as it is.

**On a 16 KB system** (`android-release-build`, 2026-12-24): the Android 17.2 image
(`system-images;android-37.2;google_apis_ps16k;x86_64`, revision 8, 8.2 GB unpacked) booted
in 30 seconds with emulator 37.3.10 and `-gpu swangle_indirect`, `getconf PAGE_SIZE` read
16384, and the minified app paired with a link and showed the grid's thumbnails. Playback,
the scanner and the rest were not tried there, and the image was deleted afterwards. The
owner's phone runs 4 KB pages and stays stock. The Android 17.0 image
(`android-37.0;google_apis_ps16k`, revision 8) did not finish booting on 2026-12-06:
`system_server` crash-looped on an unknown feature flag.

## The app's structure

- **`HoardApplication`** (the manifest's `android:name`) holds the app's one
  `OkHttpClient`, which the image loader and the player share, and its one
  `HoardCore`, made by `CoreStartup` (`CoreStartup.kt`) on `Dispatchers.IO`, started in
  `onCreate`, so no code constructs it on the main thread: `OkHttpHttpClient` over that
  client, `KeystoreSecretStore` in the no-backup directory, and `files/core` as the
  core's store directory. `MainActivity` keeps Android's splash screen up (an
  `OnPreDrawListener` on `android.R.id.content`, returning `drawn`) and calls
  `setContent`, and creates the ViewModels that read the core, only after
  `CoreStartup.await()` returns it; a link that arrives before then (by `onNewIntent`, or at a cold start) is
  held in `pendingLink`, saved with the activity's state so a restore keeps it, and opened
  after `await` (the newest wins); the first frame is released after `setContent`, and
  `LinkViewModel` is made before it, not inside the first composition. A core that cannot be made is caught
  where `await` rethrows it (not `CancellationException`), logged under the tag `Hoard`, and
  `CoreFailedPage` is set in place of the app, the splash screen let go once it is drawn;
  its Try again calls `CoreStartup.restart()` (a new make, only when the last one
  failed) and waits again. It also holds
  `openElsewhere`, the viewer's Open in another app over the same HTTP client.
- **Backup**: Android's backup and device-to-device transfer leave out `files/core`
  (`res/xml/backup_rules.xml` for `android:fullBackupContent`,
  `res/xml/data_extraction_rules.xml` for `android:dataExtractionRules`), as they leave
  out the no-backup directory the tokens are in: a restored phone holds no token, so it
  opens on the first pairing screen rather than listing libraries that no longer accept
  it. The app's preferences (tile size, repeat, details open) are backed up (owner's
  choice, 2026-12-18, over no backup at all and over listing the libraries to pair
  again; issue #153).
- **Flows** (`dev.beaw.hoard.flows`): `HoardCore.libraries()` and the `states()` of
  `ShellModel`, `GridModel`, `ItemViewer` and `UploadQueue` wrap the core's listeners,
  each a `callbackFlow` that
  watches, `trySend`s, unwatches when closed and conflates
  ([core.md](core.md#listeners)). `UploadQueue.states()` leaves out the end of a batch.
  `SharingModel` is the desktop's and is not wrapped.
- **The window**: one activity, `ui.MainActivity`, drawn edge to edge
  (`enableEdgeToEdge`), in `HoardTheme`, the system's dynamic colours, light or dark as
  the system is. The XML theme `Theme.Hoard` is the platform's Material theme, light
  with a dark `values-night`, so Android's own splash screen, the launcher icon on the
  theme's background, follows the system too. The launcher icon is a placeholder
  (`inventory_2` on a plain colour) until issue #46.
- **Destinations** (`ui/Destinations.kt`): each screen's key is a `@Serializable`
  `NavKey`: the data objects `FirstPairing`, `PairAnother`, `Scanner`, `PairWithLink`, `Library`, `Settings`, `About`, `Licence` and `OpenSourceLicences`, and
  `ConfirmPairing(link, look, origin)` and `PairingProblem(problem, link, origin,
  deviceName)`; and `PlaceKey(library, place)`, a place on a tab's stack in the library
  frame, `SearchKey(library, id)`, a search's results on it
  (`place` is `token(Place)`, a string, since the core's place is not serializable). `look` is a `@Serializable` copy of the core's `CodeLook`
  (`LookedCode`), so the confirmation needs no second look; `Viewer(library, grid,
  position, depth)`, the viewer over a grid (`grid` is a `GridRef`, `OfPlace(place)`,
  `OfOver(id, place)` for a place over a viewer, or `OfSearch(id, place, text,
  everywhere)`, enough to make the grid again after process death; `position` is the
  item's among the grid's items when opened); `PlaceOver(library, place, depth)`, a tag's or
  collection's place as a page over the viewer it was followed from (`place` is
  `token(Place)`; `depth` is the stack's size at the push, so two pages of the same thing
  are two keys); `problem` is one row of
  [the pages' table](android-screens.md#when-pairing-does-not-work) (`Problem`);
  `deviceName` is set when the failure came while pairing, so Try again repeats the
  pairing, not the look, and `look` is what the code said then, so a retried pairing
  has its facts (a name the library refuses on a retry returns to the confirmation, its
  key carrying `refusedName`); `origin` is where pairing was started (`PairingOrigin`: `Link`,
  `Scanner`, `External`). The pairing keys keep the whole link, code included, in the
  activity's saved state, which goes back only to Hoard, so a pairing cut short by the
  process dying comes back where it was; their `toString()` shows the code as `…`, as the
  core's `Debug` does, and the entry's content key (`pairingContentKey`) is the class's name and a SHA-256 digest of the link and the key's text, so two links give two keys
  (owner's choice, 2026-12-18, over keeping the link out of saved state; issues #166 and
  #167). `HoardNavigation` holds them on `rememberNavBackStack`,
  starting at `FirstPairing` when the core's state lists no library and at `Library`
  otherwise, in a `NavDisplay` with the saveable-state and ViewModel-store entry
  decorators and, for its three transitions (pushed, popped, the back gesture),
  `pageTransition` (`ui/Motion.kt`) for a page pushed or popped. The back gesture is
  drawn by `BackMotion` (`ui/BackMotion.kt`), which follows the navigation event
  dispatcher's `transitionState` (progress, the finger's height, the edge) and tells a
  commit from a cancel by whether the back stack's top changed, and
  `rememberBackGestureDecorator`, an entry decorator that moves, scales and rounds the
  page closing and the page returned to, taking each page's part from
  `LocalNavAnimatedContentScope`, and draws the scrim under the closing one; Navigation
  3's own predictive-back transform only keeps both pages (`heldForBackGesture`). The
  frames are `gestureFrame` and `settleFrame` (`ui/BackFrame.kt`, no Android types,
  `BackFrameTest`), with AOSP's values ([android-screens.md](android-screens.md#back)). Back pops; with one screen left, Navigation 3 lets back through and it
  leaves the app. `PairAnother` is the first pairing screen over the library, drawn with
  a top bar and a close button; Close and back pop it (`closePairAnother`, only when it
  is on top), and what pairing pushes goes over it and leaves back to it, as over
  `FirstPairing`. `Library` is the frame ([below](#the-librarys-frame)); `Settings` and `About` are pushed over it by the account list's rows, which close the list first, and `Licence` and `OpenSourceLicences` over `About` (Settings and About, below).
- <a id="the-librarys-frame"></a>**The library's frame** (`ui/library/`). `Library` draws `LibraryFrame`: a
  `NavigationSuiteScaffold` (`material3-adaptive-navigation-suite`) whose `layoutType` the
  app sets, `NavigationRail` from 600 dp, and under it `NavigationBar`, or none while a
  search's results are shown, holding the four
  `PlaceTab`s (`All`, `Inbox`, `Collections`, `Tags`) with labels always shown and the
  filled icon on the chosen one; the Inbox's `Badge` is `inboxBadge(count)`. The tabs'
  back stacks are one `TabStacks` (`rememberSaveable` keyed by the library, saved as a list of
  strings) that starts at the place last kept for it (`startPlace`, nested places included),
  so a switch opens the library where it was left; the place and position shown are kept
  before a switch or Pair with another library, on a serial IO queue in
  `LibraryViewModel` (the write syncs a file). Inside, the search bar (`HoardSearchBar`,
  Search below) with the view options and the avatar (`AvatarButton`: `avatarLetter` of
  the user's name) at its end, over the place (the grid, below). The avatar opens
  `AccountList`, a
  `ModalBottomSheet` under 600 dp, opened fully expanded, and a `Popup` card under the
  avatar from 600 dp, its end at the avatar's end and its height held to the room between
  the avatar and the navigation bar, scrolling when the list is longer (`cardPlace`); whether
  it is open is `rememberSaveable`, so a turn or resize shows it as the other form. A
  row's action closes it in that saved state at once and keeps the sheet drawn while it
  hides (`listLeaving`, not saved), so it slides away over the page the action opens.
  `ForgetDialog` is the "Forget <library>?" dialog, for the frame and Settings; the account
  list ends with a divider, Settings and About Hoard.
  The logic has no Android types (`Frame.kt`, `FrameTest`). `framePage(connection,
  shownSomething, onLocalNetwork, address, dismissed)` is the rule for what the
  connection shows: `NoLibrary`, `Connecting` and `Connected` leave the place alone; a
  `Retrying` with an address held back for want of the permission, on Wi-Fi or Ethernet, is
  the local-network page (`FramePage.LocalNetwork`), which can be dismissed where the place
  has shown something, and there, once dismissed, `FramePage.LocalNetworkBanner`; any other
  `Retrying` is the banner (`FramePage.Banner`) once the place has shown something, else
  Can't reach; `Ended(DeviceRevoked)` is No longer paired and any other
  `Ended` Couldn't open. `shownSomething` is whether the grid of the place shown, whichever it is, has shown
  anything (`GridView.shownSomething`: Ready or Empty at least once since the grid was
  made). Any answer from the library ends `Retrying` in the core, and so the banner on every
  page at once ([core.md](core.md#listeners); owner, 2026-12-22); the app tells the core of
  the answers to the requests it sends itself (`AnswerReporter`, below). While a banner is
  the page, a tab switch calls `retryNow` once (`retryOnActivity`), so the banner does not
  wait out the core's backoff, which doubles to 30 s, when nothing is being asked of the
  library (owner, 2026-12-16). Not while the local network's page is, which has
  buttons of its own. Nor does it wait for the person to do anything: while the
  connection is `Retrying` and the app is on screen (`repeatOnLifecycle(STARTED)`, in
  `HoardNavigation`), `checkWhileRetrying` asks `GET /api/server-info` of each of the
  library's addresses that is not held back, all at once, then again 2 seconds after each
  round, and an answer ends `Retrying` as any other does (owner,
  2026-12-22). `LibraryCheck` sends it, through `reportingOkHttp` with a 5-second limit, a new
  connection each time (a kept one may be dead without saying so) and a dispatcher of its own
  (so it does not queue behind thumbnails that hang). It is a request of its own and not a
  `retryNow`, which cannot cut short an attempt that is hanging and would undo the backoff
  from a server that opens the stream and drops it. In the background nothing is checked, and
  the core's backoff runs alone. `pageOverViewer(connection)` is the rule for a place opened
  over a viewer: the banner whenever `Retrying`, the local network's by the rule above, else
  the place, which says itself that it
  could not load. Which libraries' page was dismissed is kept by `LibraryFrameLogic`, in
  memory, and forgotten for a library when it is `Connected`
  ([decision 0098](../decisions/0098-the-local-networks-page-covers-every-place.md)). `LibraryFrameLogic` (over
  the core) combines `ShellModel.states()` and
  `HoardCore.libraries()` into `FrameState`, which reads the default network's transport
  while an address is held back,
  logs a refusal that ended the connection once under the tag `Library`, and does
  `switch` and `retryNow` (`ShellModel.retry_now()`, which the Try again buttons call).
  Forgetting is `ForgetLogic` (`ui/library/Forgetting.kt`), which the frame and Settings
  share: forgetting the shown library, while another remains, first shows the one after
  it in the list as it was (`shownAfterForget`) so that no other flashes, and shows it
  again if the forgetting fails. One `Forgetter`, held by an activity-scoped `ForgetViewModel`, serves the frame and
  Settings: one forget at a time, its work finishing whichever screen is left (the switch
  back after a failure runs even when cancelled), its outcome (`ForgetReport`) kept for
  the screen showing to act on (`ForgetEffect`, by `forgetAction`: a snackbar, or the
  first pairing screen with a `Notice` when no library is left), consumed once acted on. `LibraryViewModel` wraps the frame's
  logic, one for the activity, whose state the frame and the places over a viewer read. The place the frame opens at is `startPlace(shell.lastShown())` (any
  place of the four tabs at its position; the Trash opens All), kept by
  `keepLastShown(place, position)` (the core's position of the first tile in view,
  `GridHolder.firstPosition`) when the place shown changes and at `ON_STOP`. `StatusPage` (`ui/StatusPage.kt`) is the
  page of a grid's states.
- **Search** (`ui/search/`, [android-screens.md](android-screens.md#search)).
  `HoardSearchBar` expands into `ExpandedDockedSearchBar` in a window at least 600 dp wide
  and 480 dp high, else `ExpandedFullScreenSearchBar`; inside a collection or a tag,
  `PlaceBar`'s search button puts it in the bar's place. `SearchLogic` (no Compose types,
  `SearchLogicTest`) holds the text, the core's check of it, the suggestions, the recent
  searches and the submit. A submit makes a grid of its own (`GridsViewModel.searchHolder`)
  and waits for the library's answer: with mistakes the typing view stays and the grid is
  dropped, otherwise the results are shown as the tab's one `ShownSearch` in `TabStacks`,
  drawn over the place as a `SearchKey` entry.
- **The places** (`ui/library/TabStacks.kt`, `Places.kt`, `PlaceBar.kt`). `TabStacks` (no
  Android types, `TabStacksTest`) is the shown tab and each tab's stack of `Place`s, each
  starting at the tab's top: `open(place)` pushes (a place already on the stack cuts it
  back to that place), `back()` drops the tab's search if it has one, else pops, else at
  a top other than All shows All, else is null and the app is left, `tap(tab)` shows
  another tab as it was, goes to the top from deeper or from a search, dropping it, and
  at the top says to scroll
  (`Tapped.scrollToTop`). `open` and `back` take the page they come from (`from`) and do
  nothing when it is not the shown one, so a page that is leaving, still on screen and
  touchable, cannot open or close a second level. `restore(place)` is the stacks of an app
  opened at a nested place (`[top, place]`); `withPath(place, path)` puts the ancestors read
  from `GridState.path` beneath it, once; `lost(place)` is for a kept place that answered
  `Gone` or `NotAllowed` (All is shown, that tab back at its top, unless the user has gone
  elsewhere meanwhile). The frame applies the last two to the place the app opened at, on its
  first state that is Ready, Empty or such a failure. `PlacesArea` draws the shown tab's stack
  in the area beside the navigation with a `NavDisplay` over a list of `PlaceKey`s, one display
  for each library and tab (`key(library, tab)`, so changing either moves nothing), with `pageTransition`,
  `heldForBackGesture`, the saveable-state decorator and a `BackMotion` of its own
  following the dispatcher's back events, so the gesture shrinks this area only; its
  `onBack` is `TabStacks.back`. A `BackHandler` shows All from the top of the Inbox,
  Collections or Tags; at All's top nothing handles back and it leaves the app. Each
  place's page (`PlacePage`) holds its own banner and bar, which slide by its own
  `BarScroll` (at the very top the bar is shown in full). The banner is drawn first, at the
  very top, with its error container colour reaching under the status bar (it pads for the
  top inset itself); while it is shown the bar below pads no more for the status bar. Both
  slide away together, and the colour leaves the status bar with them; the local network's
  banner stays, and only the bar slides, under it. The bar is: the search bar at a top level,
  `PlaceBar` (a `TopAppBar`: back, the name, the parent's name beneath) in a collection or
  tag; so the bar moves with its page. `GridsViewModel` holds a `GridHolder` for each
  `Place` shown. A place's grid is closed only when the place is on no tab's stack
  (`retain`), a search's when it is on no tab and waits for no answer, a page over a
  viewer's when that page leaves the back stack (`retainOver`); and none while a
  page draws it (`attach`/`release`, from each page's `DisposableEffect`), so a page that is
  leaving always reads an open grid. The page for a connection is computed for each page
  from its own grid (`pageForGrid`); whether it is the local network's is read from the connection's `held_back` and the
  default network's transport (`FrameState.onLocalNetwork`: Wi-Fi or Ethernet, under a VPN too).
  The place the app opened at (`start`, with whether it is settled) is saved across a turn
  and process death, so only that place can be lost. The account list is drawn once by the
  frame, placed by the avatar's bounds in the window, not by each page's search bar.
- **The grid** (`ui/grid/`). Every place draws the core's `GridModel`
  ([android-screens.md](android-screens.md#tiles)). `Tiles.kt` (no Android types,
  `TilesTest`) holds `TileSize`, `gridColumns` (the table of the design, in a JVM test),
  `thumbnailRequest` (the 256 px request for a tile up to 256 px, else the 512 px one),
  `badgeOf`, `lengthText` and `MissingThumbnails`; `MostSizeCells` is the `GridCells` that
  shares the width. `GridLogic` (`GridLogic.kt`, no Android types, `GridLogicTest` over the
  real core with canned HTTP) makes the `GridModel` for a place, offers its states as a
  Flow, `views()`, of `GridView` (the state, the `GridPage` to draw by `gridPage`, and
  `shownSomething`), `show`, `tiles`, `reload` and `refresh` (a reload the user asked
  for: running from the call until the core's present state, read under `GridLogic`'s own
  lock, is without `GridState.refreshing`, and a `Failed` status then comes once on
  `failures`, also when the reload failed before `refresh` returned; `GridView.pulling`
  drives the pull indicator, which a quiet reload does not). Nothing is drawn for the
  first second of a count with none, restarted each time the count starts over
  (`COUNT_SLOW_MS`, a function the logic is given so a test needs no clock), then a
  progress ring; a known count is the grid, its tiles empty wells until they load.
  `NewItemsRule` is the rule for `may_have_changed`: a quiet reload at the top, once per
  flag, the "New items" pill when scrolled down. `GridsViewModel`, the activity's (so the
  viewer, an entry of its own, reaches the same grids; `HoardNavigation` closes them all when
  `Library` leaves the back stack), holds a `GridHolder` for each place once shown (the logic, what it
  draws, and the grid's `LazyGridState`, so a place left and returned to is where it was and
  the frame can read where the shown one is); a library switched to closes them all.
  Folder tiles and items are one `LazyVerticalGrid` in the item tiles' columns
  (`MostSizeCells`, 3 dp gaps): one lazy item for each folder tile, then, when the folder
  tiles do not fill their last row (`fillerAfter`), one filler item spanning the rest of
  that row, which draws nothing, so the items begin on a new row, then the items. The core
  counts the tiles in one space, children first;
  `lazyToPosition`, `positionToLazy` and `positionsShown` (`Tiles.kt`, `FolderTilesTest`)
  map between it and the lazy items (the filler maps to the first item's position), for
  the tiles asked of the core, the position kept
  (`GridHolder.firstPosition`) and the scroll to a position opened at (`settle`, applied
  before the first frame; it also keeps the tile in view when a turn or the tile size
  changes the columns, `columnChangeTarget`). A folder tile's icon, text and padding follow
  its width (`folderStyle`: 100 dp or wider, or narrower). When the shown library's
  connection leaves `Ended` for `Connecting` or `Connected` (`connectionStartsOver`, as when
  it is paired again), `GridsViewModel.follow` (told by `LibraryFrame`, and remembering the
  last connection itself, since pairing again is a screen over the frame) calls `startOver()`:
  it closes every grid, keeps the library and the places retained, and raises `generation`,
  which the pages key their grids on (and an open viewer follows, `ViewerViewModel.followGrids`,
  moving to the new grid at its item), so they make new ones at the positions the places were
  at, so a place that failed because
  the device was refused loads again without restarting the app. `gridPage` also takes the place and gives `EmptyCollection`,
  `EmptySmartCollection`, `EmptyTag`, `NoCollections` and `NoTags`, waiting (Blank) for the
  name of a collection or tag not yet read; a place is a grid once both counts are known (`countKnown`), else blank, then the ring.
  `GridArea` (`Grid.kt`) is the grid, `PullToRefreshBox` over a `LazyVerticalGrid` of
  `MostSizeCells` with 3 dp gaps, which asks the core for the tiles in view
  (`snapshotFlow` over its layout) and again when `tiles_version` rises. A tile is the
  well with Coil's `AsyncImage`, `ContentScale.Fit`, over a request made from the core's
  `HttpRequest` (its URL and each header). A 404 is kept in `MissingThumbnails`, held by
  `HoardApplication`, one for the process, so the thumbnail is never asked for again and
  the tile shows its kind's icon; any other failure is `broken_image` until the grid's
  next reload, which is a count (`GridHolder.reloads`) that ends it, or until the core
  gives another request for it ([Network](#network)). The image loader is
  `HoardApplication`'s `SingletonImageLoader.Factory`: Coil's `OkHttpNetworkFetcherFactory`
  over the app's `reportingOkHttp`, with Coil's default memory and disk caches, and
  Coil's `AnimatedImageDecoder` (Android's `ImageDecoder`), so an animated GIF or WebP
  plays. An item tile opens the viewer (`GridArea`'s `onOpenItem`, a position among the
  grid's items) and tells `LocalTileSpots` where it is in the window and which thumbnail it
  loaded, both forgotten when the tile leaves composition (`TileSpotsTest`). The
  frame lays the grid out under the status bar and, in the rail layout, the gesture bar:
  only the horizontal insets are padded around it, its `contentPadding` puts the first
  row under the banner and search bar (measured) and the last above the gesture bar, and
  the banner and search bar, over it, slide up and down (the local network's banner stays) by `BarScroll`, a
  `NestedScrollConnection` on the grid's area that follows what the grid consumed. The
  pull indicator and the pill ride with the bar; the pill never goes above the status
  bar's bottom, since the status bar takes the touches over it (seen on the emulator,
  2026-12-11).
- **View options and the scroll handle** (`ui/grid/`). `ViewOptions.kt` (no Android types,
  `ViewOptionsTest`) holds the rules: `sortName` (a built-in key's name in the catalog, a
  custom field's own name, a key this build does not know as it is), `sortOptions` (the
  core's `GridState.sortable` in its order, "Collection order" first when `own_order`, then
  Random), `directionsFor`/`firstDirection` (the two buttons worded for a field's kind, and
  the direction a new field starts in), `orderOnChoosing` and `shuffled`, and for the
  handle `handleGeometry`, `draggedFraction`, `scrollTarget` (a drag to a fraction scrolls to the
  offset `fraction * (content - viewport)`, as a row and the pixels into it, so the handle
  reads that fraction back), `rowsOf`/`lazyRow`/`firstIndexOfRow`/`contentHeight`
  (the grid measured as every lazy item, folder tiles and the filler included),
  `shownWhileActive` (the 1.5 s fade, a flow whose time a test gives) and `labelKind`,
  `handleLabel` and `labelAt` (the label made from the `sort_value` of the item at the top of
  the view, the month and year in the locale's best pattern for `yLLLL`). The order in force is `GridState.order`; `GridLogic.setOrder` calls the core's
  `set_order`, which keeps the order for the place and reads it again, and
  `GridHolder.setOrder` then scrolls the grid to its top. `ViewOptions` (`ViewOptionsSheet.kt`)
  is one content in a `ModalBottomSheet` under 600 dp or a 360 dp `Popup` card from 600 dp (not shown until the button's bounds are known),
  placed by the button's bounds as the account list is (`BelowEnd`); whether it is open is
  `rememberSaveable` in `PlacePage`, which draws it for its own grid. The button
  (`ViewOptionsButton`) is in the search bar of All and the Inbox and in `PlaceBar` inside a
  collection or tag, not at the top of Collections and Tags. The tile size is the app's, in
  a `TileSizeStore` (`HoardApplication.tileSizes`, `SharedPreferences` file `view`, key
  `tile-size`; Medium until set): `LibraryFrame` reads its `StateFlow` and hands the size
  to every page, whose grid takes its columns and tile width from it, so a change moves
  every grid at once and `settle` keeps the tile at the top in view. `ScrollHandle`
  draws the handle over the grid: a track 48 dp wide at the end edge, and the touch target
  on the handle only (48 dp wide, its length), so the rest of the strip is the grid's; the
  finger's place is read on the track, since the handle moves under it. A drag calls
  `requestScrollToItem(index, offset)` from `scrollTarget`, over the grid's real rows (the
  widest cell, the gap in pixels).
- **The viewer** (`ui/viewer/`, [android-screens.md](android-screens.md#the-viewer)).
  `PlacePage` and the results push `Viewer` over `Library` (only when `Library` is on top).
  Its entry is drawn by `OverlaySceneStrategy` (`ViewerScene.kt`) as an `OverlayScene`, so
  the library stays composed under it; it is marked `OVERLAY_ENTRY`, which
  `rememberBackGestureDecorator` passes through, and its content key is
  `overlayContentKey(key)`. Navigation 3 gives back only to the scene under an overlay, so the
  viewer handles back itself (`NavigationBackHandler`), shrinking the media with the
  gesture's progress. `ViewerViewModel` finds its grid's `GridHolder` in `GridsViewModel`
  (through `ViewerGrids`, so `ViewerViewModelTest` can watch the order), `attach`es it while
  on the back stack and `release`s it in `onCleared` after closing its `ItemViewer`;
  `GridsViewModel` is the activity's, and `closeAll` (when `Library` leaves the back stack)
  also forgets the library and the connection last seen, so a first `follow` after it does
  not start over; while it is open the grid does not reload quietly for another device's change
  (`GridHolder.viewers`, `NewItemsRule`'s `viewerOpen`), since the viewer's positions are the
  grid's, and the last viewer to close checks again; the position it is on, whether the bars are hidden and whether it has grown
  from its tile are in its `SavedStateHandle`, so a turn or process death opens it at the
  item last shown. `ViewerLogic` (no Android types, `ViewerLogicTest` over the real core)
  opens the core's `ItemViewer` at the tile (`children + position`, or at 0 then `go` when
  the grid has no state yet), offers `views()` (the state, the `ViewerPage` to draw by
  `viewerPage`, the title, a retry count) until closed, and does `next`, `previous`, `go`,
  `retry` and `imageFailed` (Coil's failure for the item, by `imageFailure`: only a decoder
  that cannot read the data, `ImageError.CannotRead`, is the "can't show" page; a source
  that ends early, a failed fetch and anything unknown are Couldn't load with Try again);
  `positionLine`, `pageCount` (at least one page, so an empty grid's Gone has its page) and
  `neighbourTile` are its rules. `Gestures.kt` (no Android types, `GesturesTest`) holds the gesture rules:
  `dragIntent` (the first 8 dp decide: sideways pages, down closes, up opens the
  details), `dragAction` (what a decided drag does: up opens the details, down with the sheet open
  closes it rather than the viewer, down with the pane open closes the viewer, nothing while zoomed in), `Swipe` (one gesture from the first finger to the last: decided once, then the viewer's or the pager's to its end), `closes` (past `CLOSE_DISTANCE_DP`, 56 dp, or a flick of 1,000 dp/s), `dragScale`,
  `dragBackdrop`, `doubleTap` (full size, or twice the fit when full size is smaller),
  `zoomLimit` (four times full size, or twice the fit when that is more, from `fitScale`),
  `prevNextShown`, `idleHidesBars` (a still pointer does not hide the bars under the More
  menu or the fetch dialog) and `EdgeSwipe` (Android's bars back after being seen hidden is
  a swipe from the edge, and shows the viewer's; a new window's first insets after a turn are
  not). `ViewerScreen` is in `HoardTheme(dark = true)`, black behind the media,
  with light bar icons: a `HorizontalPager` (one page beyond each side) whose settled page
  calls `go`; the current page is the item's (`ZoomableAsyncImage`, Telephoto, up to
  `zoomLimit` of the file's size in the window, with the tile's thumbnail from Coil's memory as its placeholder and a ring after a
  second; Ctrl with the wheel zooms, and Telephoto takes no keys, since Left and Right
  page), the pages beside it their tile's thumbnail. Zoomed in, the pager and the swipe down
  are off, so a drag only pans. The swipe down is the viewer's own `pointerInput` in the
  initial pass over the pager; a second finger before the 8 dp is Telephoto's pinch. Once an
  up or down swipe is decided it takes every finger's moves until all are up, so neither the
  pager nor the picture moves under it, and one the media followed always ends in a close or
  a return, a gesture Android takes away being a return. The
  media grows from its tile and shrinks back into it by hand, from the tile's bounds in
  `LocalTileSpots` and the thumbnail's shape (no `SharedTransitionLayout`): the exit runs
  from `onRemove` once popped, after `GridHolder.reveal` has scrolled the tile into view; a
  fade when the tile or the shape is not known, or when zoomed in. A tap shows or hides the
  title bar and Android's bars (`WindowInsetsControllerCompat`, shown again when the viewer
  leaves). A moving mouse shows them and the previous and next buttons, hidden three
  seconds after it stops; Left, Right and Escape page and close. Open in another app
  (`OpenElsewhere.kt`, no Android types apart from its cache directory, `OpenElsewhereTest`;
  `OpenInAnotherApp` runs one fetch at a time and its dialog, which a cancelled fetch never
  closes for a newer one) streams the file through the core's `HttpClient` into
  `cache/open/<item>/<name>`, or for a converted item's original
  `cache/open/<item>/original/<name>` (a shown file named `original` is deleted to make that
  directory) (the name cut to 250 UTF-8 bytes keeping its extension; a `.part` file renamed
  only when it holds the file's size, deleted when short, cancelled or failed; the stale
  `.part` files in that file's own directory, a killed process's, deleted first; a whole one
  is reused) under a dialog with a progress bar and Cancel. While the core has no address in
  use the dialog waits for the file's request with the token (`toFetch`, over the view
  model's own flow of views, which outlives a `ViewerLogic`): No answer after 10 seconds,
  refused at once when the item is shown trashed or gone or its file is another one. It then
  offers it with `ACTION_VIEW` in
  Android's chooser through the `FileProvider` `${applicationId}.files` (`res/xml/file_paths.xml`);
  no app for it, or a failed fetch, is a snackbar.
  **The details** (`Details.kt`, no Android types, `DetailsTest`): `detailsSections` makes the
  sections to draw from the core's `Details` through a `DetailsFormat` (the catalog's words,
  the locale's dates, numbers and sizes behind one seam): the heading, Tags and Collections
  as `DetailsChip`s (id, name, kind, the whole path as "Reference › Anatomy"), Fields as rows
  (a built-in key named from the catalog, a custom one by its `name`, a rating as `Stars`, a
  web address as `Url`), and File, always; `detailsState` is `Shown`, `Waiting(ring)` (after
  more than a second, on numbers) or `Failed(canRetry)`. `DetailsOpenStore` (`PreferencesDetailsOpenStore`
  in the `view` file, key `details-open`, held by `HoardApplication` beside the tile size)
  remembers whether they are open from one visit to the next; `ViewerViewModel.detailsOpen`
  starts from it, is carried from item to item and across a turn in its `SavedStateHandle`,
  and writes the store. `DetailsPanel.kt` draws them: `DetailsContent` (one scrolling column; chips are
  `AssistChip`s in a `FlowRow`, each in a `TooltipBox` for the path; rows are `ListItem`s, a
  long press copies a value, a web address opens with the `UriHandler`); under 840 dp wide
  `DetailsSheet`, a sheet of our own over `AnchoredDraggable` (anchors `Closed`, `Half` and
  `Full`, `Half` only from 480 dp high, 640 dp wide at most), with a nested scroll connection
  so a drag up on the contents moves the sheet first and a pull down from their top moves it
  down; `DetailsSheetState.follow` brings it to the stop the details' state says from wherever
  an animation cut short left it, it is taken off the screen only once it lies shut, and a
  finger that brings it to the other stop changes the details' state; the media's box is laid out above the sheet's top (`DetailsSheetState.mediaBottom`,
  read in the layout phase), so the picture is fitted into what is left and the viewer's own
  size, origin and grow and shrink follow that box (at the stop the sheet opens at, so the grow
  starts from the right size). The media box is one `Row` child in both layouts, so crossing 840 dp does not make
  it again and keep its zoom; the details fade with the backdrop, so they go with the media as it shrinks. From 840 dp `DetailsPane` is the other child of that `Row`
  beside the media box, 360 dp wide, `surfaceContainer`, rounded at its start; the title bar
  and the previous and next buttons are inside the media box. With the sheet open the first
  back is a second `NavigationBackHandler` that closes it (the media does not shrink), and `I`
  toggles. A chip pushes `PlaceOver` (only while its viewer is on top), a page of the
  navigation like `Settings`, not an overlay (Navigation 3 draws only one overlay at a time, so
  one pushed over the viewer's was never seen): `PlaceOverScreen` (`ui/library/PlaceOver.kt`)
  is `PlacePage` (nested, no search, with the connection's banner) full-window over a
  grid of its own (`GridsViewModel.overHolder`), and a folder tile pushes another
  `PlaceOver`, an item tile a
  `Viewer` over it. The viewer under it leaves composition but stays on the stack:
  `ViewerExits.onStack` tells `leave` not to run its exit.
  **Playback** (Media3 1.11.1). One `ExoPlayer` lives in `PlaybackService`, a
  `MediaSessionService` declared for media playback (`foregroundServiceType="mediaPlayback"`,
  `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MEDIA_PLAYBACK` and `WAKE_LOCK`, the session
  service's intent filter; no notification permission is asked for, as a media session's
  notification is exempt), over the app's `reportingOkHttp` (`OkHttpDataSource` under a
  `ResolvingDataSource`). It plays on out of sight: it takes audio focus
  (`setAudioAttributes(…, true)`: a call pauses and its end resumes, another player pauses
  for good), pauses when headphones are unplugged (`setHandleAudioBecomingNoisy`), and holds a
  wake lock while playing (`WAKE_MODE_NETWORK`). Media3 posts its own media notification while
  the player has an item and is not idle, and stops the foreground service ten minutes after a
  pause. Media3 starts the service when something plays, and a started service outlives its
  controllers, so `onUpdateNotificationAsync` (Media3's own, then) stops it once the player
  has no item: after each notification update, since Media3 makes them from its notification
  controller's view, a little behind the player's, and one may start the service again; it
  then lives only while a viewer's controller is bound to it. The core's headers never enter
  a media item, which a session hands to its controllers: the viewer sets the item's files in `HoardApplication.playbackFiles`
  (`PlaybackFiles`, the file and each subtitle attachment by the path of its URL, with the
  address and headers) just before the item, and the data source sends each request to that
  address with those headers and refuses any path not set there, so nothing else makes the
  player fetch. The item keeps the URL it was set with: `ViewerViewModel` gives
  `PlaybackFiles` each new `PlayRequest` of the item set, as the core's state comes, since a
  sound plays on while nothing is composed. When the viewer that set the files no longer has
  that request (its item is trashed or gone, or it shows another), they are emptied there and
  then, until it has it again; a viewer covered by one that set other files never empties
  them. The request the item was made from stays with `PlaybackFiles`, and the viewer keeps
  the item's metadata up with that one, so a second viewer on the playing item does not load
  it again. What the data source sends for a URL, or that it refuses it, is `playedFile`
  (`PlaybackTest`). While the core has no address in use its request
  has no `authorization` header; a read then waits on its loader thread, 10 seconds at most
  and until the thread is interrupted, for the file to be set with one, so the token never
  goes to an address that has not passed again. The service is not exported: only the app
  binds to it, and `onGetSession` gives the session only to a controller that
  `controllerAccess` does not refuse (the app's package under its uid, or Media3's stand-in for
  a framework browser), so Media3's stand-in for a media button sent to the service gets none;
  the notification, the lock screen, Bluetooth, a car and buttons reach the session through
  Media3's platform session inside it, whose token Android hands to the system and to apps
  the user lets read notifications. That platform session publishes the current item's media
  id and metadata to any app with its token, so the item says only what may be published
  (`mediaItemOf`, its public part `publicItemOf`;
  [decision 0069](../decisions/0069-android-media-session-publishes-only-what-anyone-may-read.md)):
  the file's and the subtitles' URLs in its local configuration, which no other process sees;
  a `MediaMetadata` with the title, the library's name as the artist (none while it is not
  known) and the media type, and no extras; no request metadata and no artwork URI; the media
  id is the item's id and attempt. The session's player is `PublicErrorsPlayer`, a
  `ForwardingPlayer` around the `ExoPlayer` that reports each error as a new
  `PlaybackException` with only its code and Media3's own top-level message, from
  `getPlayerError`, `onPlayerError`, `onPlayerErrorChanged` and as `onEvents`' player (each
  listener is wrapped in `CutErrors`, every callback written out, since Kotlin's `by` does not
  forward Java default methods; `PublicErrorsTest`): Media3
  sends a player's error to every controller it admits with its cause's class and message
  (`PlaybackException.toBundle`), and a network error's cause names the library's address.
  The top-level message is "Source error" or the renderer's with the `Format(…)` it failed
  on, which `decoderMimeOf` reads, so the viewer loses nothing. The picture is fetched by the
  app (`artworkBytes`: Coil's loader with the attachment's or thumbnail's headers, scaled to the
  session's bitmap limit and at most 512 px, `artworkScale`, compressed as PNG or JPEG) once the
  item is set; the session's `BitmapLoader` is `BytesOnlyBitmapLoader`, which decodes bytes and
  refuses every URI (Media3 wraps it in its size limit and its cache). While the item is the
  player's, the viewer keeps its metadata up with `mediaItemOf` and the picture
  (`withArtwork`, as `artworkData`), replacing the item in place when they differ
  (`replaceMediaItem`; only the metadata differs, so the player does not prepare again): the
  picture once fetched, a library's name read after the item was set, a rename. The picture is a sound's cover attachment, else the item's
  512-pixel thumbnail (`nowPlayingOf`); the library's name is `libraryName` (the shell's once
  read, else the entry's), which `ViewerViewModel.library` follows. `onConnect` admits by
  `controllerAccess`: a Media3 controller from the app's package under its uid is the app's
  (the viewer's controller gets every command; the media notification's controller,
  `isMediaNotificationController`, gets `PLATFORM_COMMANDS` and the media button preferences
  ten seconds back in `SLOT_BACK` and forward in `SLOT_FORWARD`, `ICON_SKIP_BACK_10` and
  `ICON_SKIP_FORWARD_10`, so the controls have those and no previous or next); a controller
  through the platform session (controller version 0, any package; the version is the
  controller's own word, so a Media3 controller from an app holding the token that says 0 gets
  the same and no more) gets `PLATFORM_COMMANDS`
  (play and pause, seek back and forward, seek in the item, the current item and its metadata,
  stop) and no session commands, so it cannot set an item; any other is rejected. Neither has
  `COMMAND_GET_TIMELINE`, so the platform session publishes no queue. Media buttons take
  Media3's default handling (play, pause; a double press of the headset button is next, which
  a single item ignores); there is no `MEDIA_BUTTON` receiver and no `onPlaybackResumption`,
  so a button reaches only a live session and nothing from outside starts the app or sets an
  item; buttons come through the platform session. The session activity is an immutable `PendingIntent` to `MainActivity` (single-task),
  so a tap on the controls brings the task forward with the viewer on its back stack.
  `onTaskRemoved` stops the player, clears its item and stops the service, even while it
  plays, so removing the app from the recent apps stops the sound and the controls.
  `PlaybackConnection` (held by `HoardApplication`) follows `PlayerClaims` (no Android types,
  `PlayerClaimsTest`): it builds the `MediaController` when the first `ViewerViewModel`
  `acquire`s it (`PlayerUsers`) and releases it when the last is cleared, so the service stops
  with the last viewer on the back stack; a connection that failed or was lost
  (`onDisconnected`) is asked for again on the next acquire or claim, and one that arrives
  after it was let go of is released. The composed viewer `claim`s the player and draws it
  only while it holds the claim. Leaving the viewer unclaims it, which stops the player and
  clears its item; a viewer covered by a page (a place opened over it, `ViewerExits.onStack`
  still true as it leaves composition) `cover`s instead, which pauses what it plays and keeps
  the claim; a turn (`isChangingConfigurations`) does neither, so the item plays on at its
  place. A view model cleared releases as itself (`PlayerUsers.release(by)`), so a covered
  viewer popped without coming back stops what it held. When Android destroys the activity
  out of sight (to reclaim memory), its view models are cleared, so a covered viewer releases
  and its sound stops; the restored viewer sets its item anew and plays it once seen. Going
  out of sight (Home, the screen
  off) does nothing: there is no `ON_STOP` pause, and what plays plays on. Open in another app
  pauses before it fetches. An item is set only while the activity is at least started, so a
  controller that connects while it is stopped starts nothing until it is seen. Coming back to
  a covered viewer finds its item still set, paused at its place, and sets nothing; when any
  other viewer was opened over it meanwhile (one that showed only an image included, since
  its claim and its leaving stop the player), the viewer sets the item anew at its start,
  paused (`playAnew(…, play = false)`, from `ViewerViewModel.lastSet`, a `LastSet`: the same
  request set again). A newly shown item plays, and so does the item a viewer comes back to
  after it cleared the player itself (it moved to an item that does not play, `LastSet.clear`),
  with the speed and tracks chosen for it. `Playback.kt` (no Android types,
  `PlaybackTest`) holds the rules: `playRequest` (for a `Video`, `Sound` or `SoundOfVideo`
  page only: the file's URL, headers, MIME type and the subtitle attachments with their own
  headers and a type Media3 reads, from the file's name when the library's is not one
  (`subtitleType`); its id the item's id with the view's attempt, so Try again sets it anew,
  keeping the speed and tracks chosen for the item, `keepsChoices`), `failureOf` (read once
  the item set is ready or ended, since the controller reports the new item before its
  tracks; a decoder error, or a picture or sound track Media3 marks unsupported with no
  error, is `CannotPlay`
  with the format named from the track's MIME type by `formatName`; a video whose picture
  is unsupported but whose sound is not is `NoPicture`; a container Media3 cannot read is
  `CannotPlay` with no name; a decoder that fails on the file, `ERROR_CODE_DECODING_FAILED`,
  is `CannotDecode(format)`, the same page with "This device couldn’t decode its…" (decision
  0072); anything else is `Stream`, Couldn't load with Try again),
  `playErrorOf` (Media3's error code to a decoder error, a file not read or the stream's) and
  `decoderMimeOf` (the MIME type from a decoder error's message, since a `MediaController`
  passes the error's message and code but not its `rendererFormat`; a label may hold commas),
  `controlsShown`, `ringShown`, `timeText`, `doubleTapSeek`, `turnOffered`,
  `turnedOrientation` and the menu model `playbackMenu` (Subtitles with any text track,
  Speed, Audio track with more than one, Repeat; a track by its language's display name,
  else its label, else "Track n"; tracks the device cannot play are not offered, nor
  subtitles the viewer does not draw as text, `DRAWN_SUBTITLES`: PGS, VobSub and DVB are
  pictures; a track's type is read from `codecs` when Media3 has parsed it into its own cues).
  `ViewerLogic` gains the pages `Video`, `Sound(cover)`, `SoundOfVideo` and
  `CannotPlay(video, format, decodingFailed)` and `playFailed`; a stream failure is forgotten once another
  item shows (`keptPlayFailure`), so coming back tries it again. `Controls.kt` draws them: `PlayerState`, the
  player's own `Player.Listener`, refreshed on its events and every 250 ms while playing;
  `VideoPage`, Media3's `ContentFrame` on a texture view (so the picture follows the grow,
  shrink and swipe down's transforms), fitted, with the tile's thumbnail as its shutter,
  `keepScreenOn` while playing, the double tap's ten seconds and the text subtitles as
  plain text at the bottom; `SoundPage`, the cover from Coil or the tinted square;
  `PlaybackControls` and the menu's `PlaybackMenuItems` with their submenus inside the one
  `DropdownMenu`. While the slider is dragged the time follows the thumb, and the player seeks
  once, where it is let go; the viewer's swipe down, the pager and the auto-hide leave it alone
  while held. A video's controls hide by themselves three seconds after the last touch or
  pointer move (`controlsShown`); that hiding is the screen's, not the view model's
  `barsHidden`, so the next item starts with the bars as a tap last left them, and a pause
  (Space, a click) or the end shows them again. A still pointer does not hide a video's or a
  sound's (`idleHidesBars`). Space plays or pauses in the key events' second pass, after a
  focused control, and not again for a key held. Speed is set on the player for the item; Repeat
  is `RepeatStore` (`PreferencesRepeatStore` in the `view` file, key `repeat`). Turn sets
  `requestedOrientation` to `SENSOR_LANDSCAPE` or `SENSOR_PORTRAIT` while held
  (`ViewerViewModel.turned` and `turnedFor`, in its `SavedStateHandle` so the turn it makes
  keeps it) and back to `UNSPECIFIED` when pressed again, on another item or when the
  viewer leaves.
- **Settings and About** (`ui/settings/`, `ui/about/`). `SettingsLogic` (no Android
  types, `SettingsTest`) makes one `SettingsGroup` for each paired library, the shown one
  first and the others in the list's order, with the "You are …" role (the shell's for the
  shown library, else the entry's), and renames this device (`renameThisDevice`; `NameRefused` is
  `Refused`, `NoAnswer` and any other failure `NoAnswer`, the latter logged under the tag
  `Settings`); `canSave` is Save's rule. `SettingsViewModel` keeps the groups, the rename
  dialog (`RenameDialogState`: the text, saving, the error, so a turn keeps them) and a
  `Forgetter`. `AboutLogic` gives the shown library's name and the server's version
  (`aboutLibrary`) and `copyDetails` builds the text Copy details puts on the clipboard,
  untranslated; About reads `versionName` from the package, draws the launcher icon
  (the adaptive icon rendered to a bitmap, so the device's mask applies), opens the
  project's pages with the `UriHandler`, and says "Copied" itself only below Android 13.
  `SettingsColumn` (`WindowWidth.kt`) is the 600 dp column of both from 600 dp.
  `Licence` shows `LICENSE-MIT` and `LICENSE-APACHE` from `assets/licences/` with their hard line breaks joined (`reflowLicence`), which
  the `copyLicences<Variant>` Gradle task copies from the repository's root into a
  generated assets directory of each variant. `OpenSourceLicences` is AboutLibraries'
  `LibrariesContainer` over `R.raw.aboutlibraries`, which its Android Gradle plugin
  writes from the Gradle dependencies and the entries in `android/app/aboutlibraries/`
  (its `configPath`), which `cargo xtask licences` writes for the Rust crates
  ([tooling.md](tooling.md#the-check-command)); `res/raw/keep.xml` keeps the generated
  JSON through AGP 9's resource shrinking. The plugin comes from the Gradle Plugin
  Portal, which `pluginManagement` takes for the `com.mikepenz` group only.
- **Notices** (`ui/Notices.kt`). `NoticeViewModel`, scoped to the activity like
  `LinkViewModel`, holds one pending `Notice` (`ForgetNotTold`, `ForgetFailed`).
  `HoardNavigation` draws a `SnackbarHost` over every screen, says the notice and clears
  it once the snackbar has gone, so a turn mid-way says it again. Forgetting the last library posts its notice before the back stack
  becomes `FirstPairing`, so the first pairing screen says that the library "couldn’t be
  told" (issue #188); the frame's and Settings' own snackbars stay where the screen stays.
- **The pairing flow.** The first screen's Scan a code pushes `Scanner` (unless it is on top) and its link button pushes `PairWithLink`. A look at a code the scanner read is shown like one from Pair with a link, over the `Scanner` entry, with origin `Scanner`, so back from its page returns to the scanner. A page's "Scan another code" for a link from another app is `scanAnother(hasCamera)`: it leaves that link's entries as back does and pushes `Scanner`, or `PairWithLink` on a device with no camera. Pair with a link's
  Continue looks at the code (`core.look`), in its ViewModel, and pushes `ConfirmPairing`
  or `PairingProblem`; a code of kind `Other` is the "Update Hoard to pair" page. The
  confirmation's Pair pairs, and on success replaces the whole back stack with `Library`;
  `InvalidDeviceName` stays on the confirmation with the error under the field; any
  other failure replaces the confirmation with `PairingProblem`. A page's back arrow and
  Android's back leave pairing to where it was started: to the `PairWithLink` entry for
  `Link`; for the others, off the entries of that origin only, to what was under them (a
  link's page over a Link-origin confirmation returns to that confirmation). While a
  pairing is in flight back and the arrow do nothing, so the code is not lost. Try again repeats the
  look or the pairing in the page's ViewModel and goes on as the first attempt would
  have, replacing the page. The back-stack rules are plain functions over a list of keys (`ui/pairing/PairingStack.kt`, tested by `PairingStackTest`). The logic (the error-to-page mapping, "already paired", an
  address in words, the look and pair calls) is `ui/pairing/Pairing.kt`, with no Android
  types, so `PairingTest` runs it on the host's JVM over the real core with canned HTTP.
  `pairing_link(text)` from the core tells a pairing link from other text, gives its
  addresses before any request, and says when it is an older library's. The detail of a failure that has no page of its
  own ("Couldn't pair") is logged under the tag `Pairing` (issue #159).
- **The scanner** (`ui/pairing/ScannerScreen.kt`, `Scanner.kt`). CameraX 1.7.0
  (`ProcessCameraProvider.awaitInstance`, `bindToLifecycle` to the composition's
  lifecycle owner in a `LaunchedEffect`, unbound when it leaves composition) gives a
  `Preview` to `CameraXViewfinder` (tap to focus and pinch to zoom on, in `EMBEDDED`
  mode: a texture view, because the opaque black behind the scanner would cover the
  surface view of the default mode) and an `ImageAnalysis` with
  `STRATEGY_KEEP_ONLY_LATEST`, on one background executor, whose analyzer is zxing-cpp's
  `BarcodeReader` asked for `QR_CODE` only. `ScanState` (no Android types, `ScannerTest`)
  decides what a read text means: a pairing link once, then nothing until `resume()`,
  and the text last acted on not again until the frames have been without it for a second
  (`GONE_MILLIS`; kept across `resume()`, which starts that second over); other text the not-Hoard's note for three seconds from its first
  showing. `ScannerViewModel` holds it, so a rotation does not act again (a code read just as the
  screen goes, which nothing acted on, is forgotten: `actOn`), and the screen
  calls `resume()` whenever no look is in flight. The analyzer reads `ScanState.acting`
  first and decodes nothing while a code is acted on. `ImageAnalysis` asks for about
  1280x720 (`ResolutionSelector`, `FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER`); a
  `DisplayManager.DisplayListener`, removed when the camera is unbound, sets both use
  cases' `targetRotation` to the display's, because a 180 degree turn does not recreate
  the activity. `cameraPage(granted, prompting, failed)` decides between the picture,
  the refused page and the camera-failed page (`CameraPicture` reports a failure to
  bind, or an error in the camera's state; CameraX keeps that state across binds, so an
  error already there when the camera is bound counts only if it still stands 3 seconds
  later; Try again binds again); the frame shrinks in a short window. A pairing
  link (one among the codes of a frame wins) vibrates (`HapticFeedbackType.Confirm`, no permission) and `ScannerViewModel` looks
  at it with the local-network ask while the picture dims; back during the look cancels
  it and scanning resumes. The camera permission is asked on entering, once per entry,
  through `rememberLauncherForActivityResult`; the refused page and its Open settings
  follow the local-network page's rule (`showOpenSettings`, with its own
  `camera-rationale-seen` key in the same `SharedPreferences`), and `ON_RESUME` with the
  camera held starts the scanner; when it is not held and no prompt of this composition is up, the page shows, so a restored scanner is never blank. The bars' icons are light while the scanner shows. The scanner is always in the dark scheme
  (`HoardTheme(dark = true)`). The manifest declares `CAMERA` and `camera.any` as not
  required. `QrDecodeTest` (device) decodes a QR image, `androidTest/assets/pairing-link.png`,
  with zxing-cpp.
- **A link from another app.** `MainActivity` is `singleTask` and filters VIEW for
  `hoard://pair` (DEFAULT, BROWSABLE), so a link reaches the one running instance through
  `onNewIntent`, and a cold start through `onCreate` (only when the activity is not
  restored, since a restored one was handed its link already; a link still waiting for
  the core is kept in saved state, as above). The activity gives the
  link to `LinkViewModel`, scoped to the activity, which looks at the code (its `SavedStateHandle` holds the link from `open` until the outcome is consumed or the look cancelled, and a `LinkViewModel` made with a link and no outcome looks again, so a look cut short by the process dying is repeated); while it
  does, `HoardNavigation` draws a scrim with a ring and "Checking the code…" over the
  current screen, and then pushes `ConfirmPairing` or `PairingProblem` with origin
  `External`. A text that is not a pairing link is the not-Hoard's page. The newest link wins: it cancels a check in flight and replaces the entries an earlier link pushed (never two equal keys), and back during the check cancels it and leaves the screen as it was. A relaunch from Recents (`FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY`) ignores the link it carries.
- **Widths**: `windowWidthDp()` reads the window's width from `LocalWindowInfo`, and
  `PairingColumn` gives a pairing screen the whole width under 600 dp and a 480 dp
  column in the middle from 600 dp ([android-screens.md](android-screens.md#what-changes-with-width)).

## Scope

1. **Basic** (alongside the basic GNOME app): pair with a server, browse, search, view.
2. **Parity**: everything the GNOME app does, including organizing, bulk operations,
   slideshows and administration.

## Platform pieces

- **HTTP:** one OkHttp client, shared three ways (what the app sends itself goes through
  `reportingOkHttp`, the same client with an `AnswerReporter`, which tells the core of each
  answer, `HoardCore.answered`, through `CoreStartup.made`: with no core made there is
  nothing to tell. A request only the cache may answer is not told of, since OkHttp answers
  it itself. `reportingOkHttp` has a dispatcher of its own and never sends a request again
  by itself (`reportingClient`, `http/ReportingClient.kt`), so a
  [change of network](#network) can cancel its calls without reaching the core's): it
  implements the core's HTTP trait,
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
- **Token storage:** `KeystoreSecretStore` (`dev.beaw.hoard.secrets`) implements the
  core's `SecretStore`: one AES-256-GCM key generated in the Android Keystore
  (`KeystoreCipher`, alias `hoard-device-tokens`, made on first use, no user
  authentication), which never leaves it, encrypts each token, and the encrypted tokens
  are kept in one file, `device-tokens` in the app's no-backup directory (owner's
  choice, 2026-12-10, over Tink; EncryptedSharedPreferences is deprecated). A sealed
  token is the IV's length in one byte, the IV, then the ciphertext with its 128-bit
  tag. The file has one line per entry, the key and the sealed token each in Base64,
  read once when the store is made and held in memory; each change writes the whole
  file to `device-tokens.tmp`, renames it over the old one and syncs the directory (`Os.fsync` on it, so the rename survives a power loss; a failure to sync is logged, not thrown). A file that does not
  parse is moved aside to `device-tokens.damaged` and the store starts empty. A token
  that cannot be decrypted, as after the key is lost, reads as none and is logged once;
  its library stays listed, so the app opens on it, not on the first pairing screen,
  and the shell, finding no token, reports the device revoked (`Ended { DeviceRevoked }`,
  [core.md](core.md#bindings)). A key that is there but cannot encrypt (unrecoverable,
  permanently invalidated) is deleted and made again before the token is sealed: what
  it sealed could not be read anyway. A failure to decrypt leaves the key as it is. A
  write that fails is `SecretStoreException.Failed`. The cipher is an interface,
  `TokenCipher`, so the host's tests use a software one.
- **Navigation:** Navigation 3, with the back stack saved by `rememberNavBackStack`:
  each screen's key is a `@Serializable` `NavKey`, which brings the Kotlin
  serialization compiler plugin, the build's third (owner's choice, 2026-12-10, over a
  hand-written saver); AboutLibraries' plugin is the fourth.
- **Screen state:** a screen with state of its own (text typed, a request in flight)
  keeps it in an AndroidX `ViewModel` scoped to its Navigation 3 entry
  (`lifecycle-viewmodel-navigation3`; `NavDisplay` takes `rememberViewModelStoreNavEntryDecorator()`
  after the saveable-state decorator), so it survives rotation and resizing and is
  cleared when the entry leaves the back stack. The logic is in a plain class the
  `ViewModel` wraps, so host tests need no Android main thread (owner's choice,
  2026-12-10, over holders kept by the application).

### The HTTP trait in Kotlin

`OkHttpHttpClient` (`dev.beaw.hoard.http`, in the app module) implements the core's
`HttpClient` over OkHttp, and passes all of [the contract suite](core.md#the-contract-suite)
on the host's JVM and on the owner's phone ([below](#the-contract-suite-from-kotlin)).
How it meets [the contract](core.md#the-contract):

- **One OkHttp client** with redirects, TLS redirects and retries off
  (`followRedirects(false)`, `followSslRedirects(false)`, `retryOnConnectionFailure(false)`),
  a 10-second `connectTimeout`, no proxy (`Proxy.NO_PROXY`, for the reason the desktop's
  client has none: a proxy set for the network would not reach a server on the local
  network or the tailnet), and OkHttp's read, write and call timeouts off. It takes an
  `OkHttpClient` to derive from, so the image loader and the media player share its pool.
- **A read on a dead connection is sent again, once.** The server closes a connection
  idle for 30 seconds ([server.md](server.md#listening)) and every one when it stops, and
  OkHttp does not look whether a kept connection is still open before it sends a `GET` on
  it. With retries off that `GET` fails as `ConnectionLost` ("unexpected end of stream"),
  which a screen shows as "The library did not answer" (seen on the owner's phone as an
  item that would not load once, 2026-12-22; `ClosedConnectionTest`). So a `GET` or `HEAD`
  that lost a connection an earlier request had opened, before an answer's head came, is
  sent once more, within the same time limit, after the pool's other idle connections are
  dropped. A request that changes something, one that opened its own connection, and the
  second try are not sent again. The app's `OkHttpClient` also keeps an idle connection
  for 20 seconds rather than OkHttp's five minutes, so that most are gone before the
  server closes them; that alone is not enough, since the clock it counts by stands still
  while the phone sleeps.
- **A 503 is not resent.** OkHttp sends a request again when it is answered by a 503
  with `Retry-After: 0`, and no setting stops it (`RetryAndFollowUpInterceptor`, OkHttp
  5.5.1; its 408 retry does obey `retryOnConnectionFailure`). The suite's
  `error_status_is_not_retried` caught it. A network interceptor, below that step,
  renames `retry-after` on a 503; an application interceptor, above it, restores the
  name in place, so the core sees the response as it arrived. A 401 or 407 goes to
  OkHttp's authenticators, which are its defaults and answer nothing.
- **Time limits are coroutine timeouts.** `send`'s limit wraps the whole exchange and
  the read of its body, `open`'s wraps the wait for the head, and each `nextChunk` has
  the idle limit. A limit that passes cancels the OkHttp call, which closes its
  connection, and is `Timeout`. OkHttp's `readTimeout` is not used, since it would also
  bound the wait for the head. Only connecting is limited by OkHttp; its
  `SocketTimeoutException` is `Timeout`.
- **Blocking work runs on `Dispatchers.IO`** and is awaited through
  `suspendCancellableCoroutine`, whose `invokeOnCancellation` cancels the OkHttp call:
  a blocking read does not notice its coroutine was cancelled, and only cancelling the
  call ends it. This covers connecting, writing, the wait for the head and every body
  read, `send`'s included. `call.execute()` is used, not `enqueue`, so OkHttp's
  dispatcher and its five-requests-per-host limit are not involved. The blocking work
  runs on a budget of its own, `Dispatchers.IO.limitedParallelism(64)`, a view whose
  threads do not count against `Dispatchers.IO`'s 64, so a waiting read, which holds a
  thread for as long as it waits, cannot starve the image loader or the rest of the app,
  nor they the core (owner, 2026-12-11, issue #38).
- **Requests OkHttp refuses to form** are `Unexpected`: a header value outside visible
  ASCII and tab, which the desktop's client refuses too, and a body on a GET or HEAD,
  which reqwest would send.
- **Errors are classified in one function.** A failure after the body was released is
  `Cancelled`; a `SocketTimeoutException` is `Timeout`; anything that is not an
  `IOException` is `Unexpected`; an `IOException` is `ConnectionLost` if the call ever
  had a connection and `Connect` if not. An `EventListener` added to each call
  (`Call.addEventListener`, beside any listener of the base client) marks it connected
  at `connectionAcquired`, which follows connecting and TLS, so a TLS failure is
  `Connect`.
  A URL OkHttp cannot parse is `Unexpected`. A cancelled call's own `IOException` never
  reaches the core: the coroutine has already ended.
- **The body.** `nextChunk` reads what has arrived, up to 64 KiB, and returns `None` at
  OkHttp's end of the body, which for a sized or chunked body is its framing: a body cut
  short throws, and is `ConnectionLost`. `release` cancels the call and closes the
  response. A release that arrives during a read on another thread only cancels the
  call, and the reading thread closes the response once its read ends, since an Okio
  source is not safe to share between threads.
- **A response nobody waits for.** If the coroutine is cancelled or times out as the
  head arrives, the response is closed, wherever the cancellation lands: on the reading
  thread's `resume` (an `onCancellation` that closes it), in the timeout around it (the
  response is held until it is handed over), or as `open` returns (it closes the body
  if its coroutine is no longer active). A
  narrower window remains: UniFFI's generated code passes a result to Rust after the
  Rust future was dropped, and Rust then drops the body without `release`. OkHttp's
  pool closes such a connection once the call is garbage-collected, and logs it as
  leaked.
- **Compression:** OkHttp asks for gzip and decodes it by itself, which the contract
  allows; it does neither when the request names an `accept-encoding`. On 2026-12-08,
  with a network interceptor that stripped `content-encoding` added for one run,
  `compressed_response_arrives_decoded` failed with the raw gzip bytes: the case does
  exercise OkHttp's decoding.
- **Not observed:** a TLS handshake has no
  limit of its own: with `readTimeout` off, a stalled one is bounded by the call's
  limit, not the 10-second connect limit (issue #39).

### The contract suite from Kotlin

A third build type, `httpTesting`, is `debug` with the core built with
`--features http-testing` and its bindings generated from that build, so they include
`httpContractCases()` and `runHttpContractCase()`. `debug` and `release` are built
without the feature. The build type installs as `dev.beaw.Hoard.httptesting`, beside
the debug app. It has no manifest of its own: the suite's scripted server runs in the
app's process on `127.0.0.1`, reached with the `INTERNET` permission OkHttp's manifest
brings and the plain HTTP the app's own [network security config](#network) permits.

One JUnit 4 test class, `HttpContractTest` in `src/contractTest/kotlin`, runs each case
as its own test against one shared `OkHttpHttpClient`, and fails if the core reports no
cases. The client is made with `onRead`, which it calls on the reading thread as it
begins to block in a read of a body; the test passes it to the case's `ReadProbe`
([core.md](core.md#the-contract-suite)), and the app passes nothing. Both test source sets of the build type read it:

- **On the host's JVM**, as `./gradlew testHttpTestingUnitTest`, which
  `cargo xtask android` runs and so `cargo xtask check` and CI's `android` job do too
  (Gradle skips it when none of its inputs changed)
  ([tooling.md](tooling.md#the-check-command)). A task, `cargoHostHttpTesting`, builds
  `hoard-core` for the host with the feature (`cargo build`, the dev profile) and the
  test JVM finds it through `jna.library.path`. It honours `CARGO_TARGET_DIR`. JNA's plain jar supplies the Linux
  dispatcher the AAR lacks. All 37 cases pass in about 13.5 seconds; five runs in
  a row passed on 2026-12-08, so the suite's timing margins hold from Kotlin unchanged.

Tests of the view-models from Kotlin live in `src/test/kotlin`, run by the same
`testHttpTestingUnitTest` against the same host build of the core: `LibrariesTest` has
Kotlin implement `HttpClient` with canned answers and `SecretStore` in memory (both in
`dev.beaw.hoard.testing`), pairs through `HoardCore`, and checks that a listener that
throws is called once and dropped while another goes on receiving; it waits, with a
timeout, for the core's thread to tell the listener. `FlowsTest` checks that each
listener's Flow gives the current state first, and that the libraries' Flow gives the
new state after a pairing. `KeystoreSecretStoreTest` checks the token store's file
with a software AES-GCM cipher in place of the Keystore's; `KeystoreCipherTest`, in
`src/androidTest`, checks the real Keystore on a device.

- **On a device**, as `./gradlew connectedHttpTestingAndroidTest` (`testBuildType` is
  `httpTesting`), run by hand: CI has no device. Result in [the table
  below](#observed-on-the-owners-phone).

## Network

The app holds `INTERNET` from OkHttp's Android artifact, whose manifest declares it, and
declares `ACCESS_LOCAL_NETWORK` itself.

The server may be reached over plain HTTP at whatever addresses its pairing code carries,
so the app permits cleartext traffic for every host, through a network security config,
`res/xml/network_security_config.xml`, named by the application's
`android:networkSecurityConfig`. It covers the `httpTesting` build's scripted server on
`127.0.0.1` too, so that build type has no configuration of its own:

```xml
<network-security-config>
    <base-config cleartextTrafficPermitted="true" />
</network-security-config>
```

`android:usesCleartextTraffic` is not used: Android's documentation, read on 2026-12-06,
says it is deprecated and ignored for apps that target API 38 or later. The spike did
not test the attribute.

**Local-network permission.** Android 17 blocks an app that targets 37 from addresses on
the local network until the user grants `ACCESS_LOCAL_NETWORK`. The app declares the
permission and shows the system prompt only when a library can be reached at nothing
but a local address: a private or link-local address, or a name that resolves to one
([decision 0013](../decisions/0013-local-network-permission-when-needed.md)). A code
holds every address of its library, usually a Tailscale one and a local one, so the
prompt comes only when the addresses that need no permission did not answer (owner's
choice, 2026-12-22, over prompting for any code that holds a local address;
[decision 0080](../decisions/0080-a-pairing-code-carries-every-address.md)).

**The rule for a local address** (owner's choice, 2026-12-10, `android-local-network`):
an IPv4 address in 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16 or 169.254.0.0/16, or an
IPv6 address in fc00::/7 or fe80::/10; a name is local when any address it resolves to
is. Loopback, 100.64.0.0/10 and public addresses are not: a Tailscale `100.x` address
needed no permission on the owner's phone, and Android's pages read on 2026-12-09 list
no ranges, where the ones read on 2026-12-07 listed 100.64.0.0/10. A name that does not
resolve is not asked about; its request fails as no answer.

**How the app asks.** `net/LocalNetwork.kt` holds the rule (`isLocalAddress` by bytes;
`isLocal(baseUrl)`, which tests a literal address directly and resolves a name on the IO
dispatcher, a failure to resolve being not local) and `holdsLocalNetwork` (held below
API 37, where it is not enforced). The app gives the core an `AddressGate`
([core.md](core.md#addresses)), `LocalNetworkGate`, one for the app, asked on the IO
dispatcher, that holds back a local address while the permission is
not held, so the core asks only the others and its `NoAnswer` names what was held
back. `Pairing.look` and `Pairing.pair` take an `ask` function: on a `NoAnswer` with
addresses held back, `ask` runs and the call is made again, now with the local
addresses; a refusal, or a second `NoAnswer` with addresses still held back, is
`Problem.LocalNetwork`. It is asked once at most. A code whose every address is local is asked about before any
request, as nothing else can answer. The decisions are plain functions, tested on the
host. `ask` is `LocalNetworkAsker.ask`, held by the
application so a prompt in flight survives the activity being recreated; the activity's
`RequestPermission` launcher attaches to it and answers it, and the activity reports
`started`, `stopped` and, on destroy, `detach` with whether it is finishing. The asker prompts only while
an activity is started: an ask made while none is (a link opened with Hoard in the
background) waits until one starts, then prompts, and an activity that finishes, rather
than being recreated, while its prompt is up ends the wait as refused, so the page
offers Allow again (owner's choice, 2026-12-18, over refusing at once; issue #172). The page's Allow repeats the
request through the same path. Its button is Open settings only when the latest request
was refused, `shouldShowRequestPermissionRationale` is false after it, and it was true
at some earlier time on this install (one boolean in `SharedPreferences`):
`shouldShowRequestPermissionRationale` is also false before any refusal and after a
prompt dismissed with back, when Android still prompts. That is `showOpenSettings`, a
plain function tested on the host. `ON_RESUME` with the permission held repeats the
request.

Observed on the emulator (API 37, 2026-12-10): Android 17's prompt for
`ACCESS_LOCAL_NETWORK` reads "Allow Hoard to find, connect to, and determine the
relative position of nearby devices?", with Allow and Don’t allow (the Nearby devices
wording). After two refusals the next request is answered at once with no prompt.

**What a store asks for the permission** (read 2026-12-24): Google Play asks for a
declaration for `ACCESS_LOCAL_NETWORK`, its form due June 2027 and mandatory from
2027-08-25. No such request was found for F-Droid.

- A server reached at its Tailscale address needs no permission.
- A blocked connection is not refused. It fails when the client's own time limit
  runs out (5 seconds in the spike), which is why a local address is not asked at all
  without the permission: the core is told to hold it back, and says it did, so the
  app can say which of the two happened.
- **The network changing.** Once the core is made, `HoardApplication` registers a
  default-network callback with `ConnectivityManager` for the life of the process (the
  app declares `ACCESS_NETWORK_STATE`, which prompts for nothing), and `NetworkChanges`
  (`net/NetworkChanges.kt`, no Android types) calls `HoardCore.networkChanged()` when the
  default network changes, is lost, or its VPN comes or goes; the first report is no change,
  unless there was no network when the callback was registered, so the core
  [chooses an address again](auth.md#choosing-an-address): at home with Tailscale off
  the local one, away with it on the Tailscale one. A paired library that answers at no
  address, with a local one held back, shows the local network's page
  ([android-screens.md](android-screens.md#the-local-network)).
  Before the core is told, `onNetworkChange` cancels every call of `reportingOkHttp`,
  queued or running: each was made for the network before, and carries its address and the
  token. A picture cancelled so is one that did not come, and the player asks again for what
  it was reading, through `PlaybackFiles`.
- Pictures and playback are given the address in use by the core, and given it again
  when it changes; a player is not left holding an address and the token across a
  change of network. What they cache is kept under a key that does not name the
  address, so a library reached at another address finds what it already has.
  Coil's requests are all made by `pictureRequest` (`ui/Pictures.kt`), whose memory and
  disk keys are the library's id and the URL's path from `/api/items/`, which also keys
  `MissingThumbnails`. What is remembered of a request, a failure included, follows its
  URL and headers together (`Asked`), since the address can stay and the header change;
  a picture already shown is not loaded again for that (`HeldPicture`).
- **Without the token** (no `authorization` header: the core has no address in use) a
  picture's request never goes to the network: its Coil network policy is off, so only the
  caches answer and nothing another machine says is kept under the library's key. Its
  failure counts for nothing, a 404 included.
- **The same request again.** `GridHolder` and `ViewerLogic` count each time they see the
  core give a request without the token after one with it. A picture is made for a request
  and that count together (`Ask`), and a failure stands only for the count it was made at:
  a failed picture is asked for again though the same request comes back with nothing drawn
  in between, and a failure reported late is dropped. The count comes from the states these
  two read, so a choice over before either has read a state without the token is not counted.
- **A request executed again.** Coil executes the request a picture was built with again
  when its content is detached and attached with its composition kept. What is sent is
  decided then: `HeldPicture` keeps the newest request it was given, and the image loader's
  `SendsNewest` interceptor puts its URL, headers and network policy in the place of the
  built ones (`ImageRequest.asSent`); the cache keys do not change.
- Playback is described [with the viewer](#the-apps-structure).
- When the prompt appears, and what the app shows after a refusal, are in
  [android-screens.md](android-screens.md#the-local-network).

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
| A streamed HTTP response through the trait | Works in both shapes tried, each collected for 60 seconds from a server sending an event every 250 ms: pushed into a sink, 239 events; pulled by the core, 240. The longest gap between two events was 411 ms. The pulled shape is the design ([decision 0012](../decisions/0012-streamed-responses-are-pulled.md)) |
| Built by a plain Gradle task | Works, as [above](#building-the-core-in) |
| 16 KB | Alignment verified on the APK. Not run on a 16 KB system |
| Plain HTTP over Tailscale | Works with the network security config above, to the desktop's `100.x` address, with no permission declared |
| The local-network permission | Not involved for the Tailscale address. Required for the desktop's LAN address (`192.168.x`): the connection timed out without it, whether the permission was undeclared or declared and not yet granted, and worked once the owner tapped Allow. The same LAN address answered from the phone's `adb` shell while the app's request timed out |

2026-12-08, `android-skeleton`, the same phone: the debug APK from this build
(`arm64-v8a`, installed with `adb`) launched and showed `hoard-core 0.0.0`, the string
the Rust core returned, read from the screen's view hierarchy. On install, a classifier
on the phone logged the package as `HARMFUL` (`adb logcat`; no prompt was seen). It
did not stop the install or the launch. A sideloaded, unsigned debug build is the
likely trigger; not looked into.

2026-12-08, `android-http-client`, the same phone, over wireless debugging:
`./gradlew connectedHttpTestingAndroidTest` ran the HTTP contract suite against
`OkHttpHttpClient` on the phone, with the scripted server in the app's process on
`127.0.0.1`. All 37 cases passed in 16.2 seconds, cancelling during a body read
included (`cancelling_send_while_body_arrives_closes`, `release_ends_a_waiting_read`).
No margin had to change. Gradle uninstalled the test packages afterwards.

2026-12-10, `android-local-network`, the same phone, Tailscale connected: the debug APK
of this build, installed with `adb` over wireless debugging; each pairing link opened
with `adb shell am start` or typed into Pair with a link, the app's data cleared with
`pm clear` between runs (which also resets the permission), the permission read with
`dumpsys package`, the screen read from screenshots and the view hierarchy. The server
was plain HTTP on the owner's desktop.

| Case | Observed |
|---|---|
| The LAN address (`192.168.0.x`), on Wi-Fi | Android's prompt appeared over the link, with no page of Hoard's before it, in the Nearby devices wording seen on the emulator. Allow went on to the confirmation and Pair to the library. Don't allow gave the page with the address in words and Allow; its Allow prompted again, and allowing went on to the confirmation with the same code |
| The Tailscale address (`100.x`), on Wi-Fi | No prompt; looked up and paired with the permission not granted |
| The MagicDNS name, on Wi-Fi | No prompt; looked up and paired with the permission not granted. The phone resolves the name to the `100.x` address only: `ping6` found no IPv6 address, so Tailscale's `fd7a:115c:a1e0::/48`, inside fc00::/7, is not reached through the name |
| The MagicDNS name, on mobile data with Wi-Fi off | No prompt; Continue and Pair both went through, ending on the library, with the permission not granted (the owner drove the phone, wireless debugging being down) |
| A tailnet subnet router | Not tried: no device of the owner's tailnet advertises a route (`tailscale status --json`, 2026-12-10) |

2026-12-11, `android-scanner`, the same phone: this build's debug APK, installed with
`adb`, the app's data cleared first, QR codes shown on the desktop's screen and scanned
by the owner. Android's camera prompt came on Scan a code; refused twice, the page read
Open settings, which opened Hoard's page in settings, and returning with the camera
allowed started the scanner. A code that is not Hoard's showed its note for about three
seconds while scanning went on. The torch button showed and turned the torch on and off,
its icon following. A Hoard invite at the LAN address vibrated, dimmed under "Checking
the code…", brought Android's local-network prompt over the scanner, and Allow went on
to the confirmation. Back returned to the scanner and Close to the first screen. The
status bar's icons were light over the scanner.

2026-12-24, `android-release-build`, the same phone: the minified `profile` APK
(`arm64-v8a`, debug key), installed with `adb install -r` over an unminified copy. The
owner went through it and reported that all of it worked: the old pairing was kept; the
scanner read a code and paired with a scratch library, whose grid filled; a picture opened
and zoomed; an H.264 video played; a FLAC sound played on after Home with its controls in
the notification shade; Settings, About and the open-source licences opened. The app's log
held no missing class or method, no failed link and no saved-state error.

Not observed:

- a tailnet subnet router in front of a LAN address;
- Android 16 or earlier;
- an APK signed with the release key;
- a stream the server ends, a read that fails part-way, and a stream that goes quiet
  from a real server; the contract suite has them from its scripted server, on the
  phone too (2026-12-08, above).

## Open

- **How the phone gets updates.** A signed release is a file on its GitHub release
  ([tooling.md](tooling.md#the-releases-files)), which the owner downloads and installs by
  hand. An update channel is not decided
  ([decision 0102](../decisions/0102-ci-signs-the-android-release-on-a-tag.md)).
