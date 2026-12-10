# Slice: android-foundation

- Track: android-pairing, milestone M2
- Design areas: [android.md](../design/android.md),
  [android-screens.md](../design/android-screens.md) (The window, The first screen,
  Opening the app, Icons), [strings.md](../design/strings.md),
  [core.md](../design/core.md) (Platform seams, Listeners)
- Model: large (Opus). The hardest decisions left to the implementer are the Keystore
  token store's failure handling (a lost key, a damaged file, an atomic write) and the
  strings generator's title-case rule, which must leave GNOME's generated module
  byte-identical. Reviewer: extra large (Fable).

## Goal

The Android app makes the core with its OkHttp client, a Keystore-backed token store and
its own directory, wraps the core's listeners as Flows, and, themed, edge to edge, with
Navigation 3, the network configuration and the splash screen, opens on the first
pairing screen while no library is paired; and the strings catalog writes each text in
sentence case with GNOME's title case derived from it.

## Acceptance checks

- [ ] `cargo xtask check` passes (its `strings`, Rust and `android` steps included).
- [ ] `git diff main -- crates/hoard-gnome/src/strings.rs` is empty after the catalog's
  existing keys are rewritten in sentence case and marked: the rule reproduces every
  GNOME label of today.
- [ ] The strings generator's unit tests cover: the title-case rule ("try again" → "Try
  Again", "open in another app" → "Open in Another App", "find and replace" → "Find
  and Replace", "create a document" → "Create a Document", "self-test" → "Self-Test",
  a small word first or last capitalised ("in use" → "In Use", "log in" → "Log In"), a
  placeholder and a word with a capital left alone); `dialog` adding "…"; the
  `gnome` and `android` overrides; and the refusals (`dialog` without `label`; any of
  the four fields on a plural; an override whose placeholders differ from `text`'s; an
  override equal to the form it replaces).
- [ ] Host-JVM tests pass under `./gradlew testHttpTestingUnitTest`:
  `KeystoreSecretStoreTest` (with a software AES-GCM cipher: set, get and remove; kept
  across a new instance; a damaged file moved aside to `<name>.damaged` and read as
  empty; an entry that fails to decrypt read as `null`; no temporary file left after a
  write) and `FlowsTest` (each wrapped listener's Flow gives the current state first;
  the libraries Flow gives the new state after a pairing through canned HTTP, as
  `LibrariesTest` pairs).
- [ ] On the emulator, `./gradlew connectedHttpTestingAndroidTest` passes, including a
  new `KeystoreCipherTest` that encrypts and decrypts through the real Keystore and
  sees a second cipher instance read what the first wrote.
- [ ] On the emulator, a fresh install of the debug APK opens on the first pairing
  screen: "Hoard", the body, "Scan a code" with its icon and "Paste a link instead",
  bottom-aligned; in dark mode in dark dynamic colours; in a window 600 dp or wider as
  a 480 dp column in the middle. Screenshots of each are taken.
- [ ] The merged manifest of the debug APK names the network security config that
  permits cleartext everywhere, and the app's `android:name` is the application class
  (`apkanalyzer manifest print`, or `aapt2 dump xmltree`).

## Out of scope

- What the buttons open: Pair with a link (`android-pair-with-link`) and the scanner
  (`android-scanner`). Here they call callbacks the next slices wire.
- `hoard://pair` links from other apps (`android-pair-with-link`).
- The first screen's close button when opened from the account list
  (`android-library-frame`); the composable takes an optional `onClose` and shows no
  top bar without it.
- The library's frame: with a library paired the app shows a stand-in (the active
  library's name, centred) that `android-library-frame` replaces.
- What the app shows when the core cannot be made (its runtime fails to start, or its
  directory cannot be read): it fails as an uncaught exception. Issue to file.
- What Android's backup keeps: the libraries file is backed up by default and the
  tokens, in the no-backup directory, are not, so a restored device lists libraries it
  holds no token for. Issue to file.
- Two forms for a plural, and `label` on a plural (refused for now). Issue to file.
- The app's real icon (issue #46): a placeholder here.
- `ACCESS_LOCAL_NETWORK` (`android-local-network`).
- A `ViewModel` pattern for screens with state (`android-pair-with-link`, the first
  screen that has any).

## Plan

### A. The strings catalog: sentence case, title case derived

Follows the existing generator in `xtask/src/strings/` (`catalog.rs` parses and checks,
`android.rs` and `rust.rs` write) and its tests.

1. `catalog.rs`: a `text` key gains optional `label: bool`, `dialog: bool`,
   `gnome: String`, `android: String`, with the rules in
   [strings.md](../design/strings.md) ("Rules the check enforces", last two bullets).
   Each refusal names the key, as the existing ones do.
2. A function `title_case(text: &str) -> String` (its own module, `capitals.rs`, with
   its tests), implementing [strings.md's rule](../design/strings.md#capitals) exactly:
   split on spaces; a hyphenated word's parts each capitalised; the listed small words
   kept lower unless first or last; a word whose first character is not a lowercase
   letter, a `{placeholder}` included, left alone.
3. Each platform's form: Android = `android` or `text`. GNOME = `gnome`, else
   `title_case(text)` for a `label` (plus "…" for a `dialog`), else `text`. The
   override-equals-derived refusal compares with these.
4. Rewrite `strings/catalog.toml`'s keys in sentence case and mark each GNOME label
   (`label = true`, `dialog = true` where it ends in "…"; an override only where the
   rule cannot reproduce today's text). Then `cargo xtask strings`: `strings.rs` must
   not change; `strings.xml` changes only in the texts Android had in GNOME's capitals.
5. New keys for the first screen, in sentence case, marked `label` where they are
   buttons: the body; the no-camera body; "Scan a code"; "Paste a link instead";
   "Pair with a link". Copy from
   [The first screen](../design/android-screens.md#the-first-screen). `app_name` is
   the name. `core_version` stays (the GNOME app uses it).

### B. Build

6. `android/build.gradle.kts`: `id("org.jetbrains.kotlin.plugin.serialization")
   version "2.4.21" apply false`; the app applies it. Dependencies:
   `androidx.navigation3:navigation3-runtime:1.2.2`,
   `androidx.navigation3:navigation3-ui:1.2.2`,
   `org.jetbrains.kotlinx:kotlinx-serialization-core:1.13.0`. If 1.13.0 does not
   compile with Kotlin 2.4.21, use the newest that does and say so in the report. No
   other new dependency: anything more is a question back.

### C. The app

Package `dev.beaw.hoard` (the generated bindings are `dev.beaw.hoard.core`, the HTTP
client `dev.beaw.hoard.http`).

7. **Token store**, `dev.beaw.hoard.secrets`:
   - `interface TokenCipher { fun encrypt(plain: ByteArray): ByteArray; fun decrypt(sealed: ByteArray): ByteArray }`
     (the sealed form carries its IV).
   - `class KeystoreCipher(alias: String = "hoard-device-tokens") : TokenCipher`: an
     AES-256 key in `AndroidKeyStore` (`KeyGenParameterSpec`, purposes encrypt and
     decrypt, `BLOCK_MODE_GCM`, `ENCRYPTION_PADDING_NONE`, randomized encryption, no
     user authentication), made on first use; `AES/GCM/NoPadding`, 128-bit tag, IV
     from the cipher, sealed = IV length byte + IV + ciphertext.
   - `class KeystoreSecretStore(file: File, cipher: TokenCipher) : SecretStore`: holds
     the entries in memory, loaded at construction; one line per entry, key and sealed
     token each in `java.util.Base64` (no `org.json`: it is not on the host JVM). Each
     change writes the whole file to `<name>.tmp` and renames it over the file. A file
     that does not parse is renamed to `<name>.damaged` and the store starts empty. A
     token that fails to decrypt is `null` from `get` (logged once, not thrown); an
     I/O failure while writing is `SecretStoreException.Failed`. Synchronized.
   - Lives in `noBackupFilesDir/device-tokens`.
8. **The application**, `HoardApplication : Application` (manifest `android:name`):
   `val core: HoardCore by lazy { HoardCore(OkHttpHttpClient(), KeystoreSecretStore(…), File(filesDir, "core").apply { mkdirs() }.path, null) }`.
   One `OkHttpClient` for the app, passed to `OkHttpHttpClient`, kept on the
   application so the image loader and player can share it later.
9. **Flows**, `dev.beaw.hoard.flows` (one file): `HoardCore.libraries():
   Flow<LibrariesState>`, `ShellModel.states(): Flow<ShellState>`,
   `UploadQueue.states(): Flow<UploadListState>`, each a `callbackFlow` that
   `watch`es, `trySend`s, `awaitClose { unwatch(id) }`, then `.conflate()`, as
   [core.md](../design/core.md#listeners) shows. `SharingModel` is the desktop's and
   is not wrapped.
10. **Theme**, `dev.beaw.hoard.ui.theme.HoardTheme(content)`: `MaterialTheme` with
    `dynamicLightColorScheme`/`dynamicDarkColorScheme` by `isSystemInDarkTheme()`; no
    theme setting. XML theme `Theme.Hoard` (`res/values/themes.xml`, parent
    `android:Theme.Material.Light.NoActionBar`; `res/values-night/themes.xml`, parent
    `android:Theme.Material.NoActionBar`), so the splash's background follows the
    system. The splash screen is Android's own (minSdk 31): the icon on the theme's
    background, nothing added, no splash library.
11. **Icon placeholder**: an adaptive launcher icon (`mipmap-anydpi/ic_launcher.xml`
    with background, foreground and monochrome layers) made from a Material Symbol
    glyph on a plain colour; issue #46 replaces it. Say in the manifest comment that it
    is a placeholder.
12. **Network**: `res/xml/network_security_config.xml` as in
    [android.md](../design/android.md#network), named by the application's
    `android:networkSecurityConfig`. The `httpTesting` build type's own config
    (`src/httpTesting/res/xml/http_testing_network.xml`) and its manifest reference are
    removed if the main config covers its cleartext to `127.0.0.1`, which it does; its
    manifest keeps what else it declares.
13. **Window and navigation**, `dev.beaw.hoard.ui`:
    - `MainActivity` calls `enableEdgeToEdge()` and sets `HoardTheme { HoardNavigation(core) }`.
    - Keys in `Destinations.kt`: `@Serializable data object FirstPairing : NavKey`,
      `@Serializable data object Library : NavKey`.
    - `HoardNavigation`: `rememberNavBackStack(start)`, where `start` is `FirstPairing`
      when `core.state().libraries` is empty, else `Library`; `NavDisplay` with the
      saveable-state entry decorator; back pops, and the last back leaves the app.
    - `Library` shows the stand-in from Out of scope.
    - A helper for the layout widths, `windowWidthDp()` from `LocalWindowInfo`'s
      container size, used to give pairing screens a 480 dp column in the middle from
      600 dp ([What changes with width](../design/android-screens.md#what-changes-with-width)).
14. **The first screen**, `dev.beaw.hoard.ui.pairing.FirstPairingScreen(hasCamera,
    onScan, onPairWithLink, onClose: (() -> Unit)? = null)`: a `Scaffold`; content
    bottom-aligned; display-size `app_name`; the body; a filled full-width 56 dp
    `Button` with the `qr_code_scanner` icon ("Scan a code"); a `TextButton` ("Paste a
    link instead"). With no camera (`PackageManager.FEATURE_CAMERA_ANY` absent) the
    no-camera body and a filled "Pair with a link" only. Icons per
    [dependencies.md](../design/dependencies.md#android) (Icons row): copy
    `qr_code_scanner` and whatever glyph the placeholder icon uses.
15. Remove the skeleton's version screen. `coreVersion()` is no longer called by the
    app.

### D. Tests

16. `src/test/kotlin/dev/beaw/hoard/secrets/KeystoreSecretStoreTest.kt`, with a
    software `TokenCipher` (javax.crypto AES-GCM), and
    `src/test/kotlin/dev/beaw/hoard/flows/FlowsTest.kt`, following `LibrariesTest`
    (canned HTTP, memory secrets, a temporary directory); both run under
    `testHttpTestingUnitTest`. Move `LibrariesTest`'s canned HTTP and memory secrets
    into a shared test helper if both tests need them.
17. `src/androidTest/kotlin/dev/beaw/hoard/secrets/KeystoreCipherTest.kt` (JUnit 4,
    the existing AndroidX Test runner): round trip through the real Keystore; a second
    `KeystoreCipher` with the same alias decrypts the first's output.

### E. Documents, in the same commits as the behaviour

18. `android.md`: the first paragraph (the app is no longer one screen); "Building the
    core in" (three plugins now); Network (the configuration is in, the
    `httpTesting` config's fate); a short section on the app's structure (the
    application, the core, the Flows, the destinations and how the start is chosen).
19. `core.md` Platform seams: Android's store is in (no longer "comes with").
20. `strings.md` is already written for A; correct it if the implementation shows a
    rule cannot be built as written, and say so in the report.

## Decisions made here

- **Token store** (owner, 2026-12-10): own code over the Android Keystore, no new
  dependency, over Tink 1.24.0. Written into android.md (Platform pieces) and
  dependencies.md (Token encryption).
- **One text, two capitals** (owner, 2026-12-10): the catalog's text is sentence case,
  the form most platforms' guidance uses; GNOME's title case is derived by rule for keys
  marked `label`, with `gnome`/`android` overrides. Written into strings.md (Capitals)
  and decision 0052; the design README's open question and android-screens.md's row
  updated.
- **Back stack** (owner, 2026-12-10): `rememberNavBackStack` with `@Serializable` keys,
  adding the Kotlin serialization plugin 2.4.21 and kotlinx-serialization-core 1.13.0.
  Written into android.md (Platform pieces) and dependencies.md (Serialization).
- **Screenshots and on-screen checks** (owner, 2026-12-10): an emulator in the
  container, the Android 17 Google APIs x86_64 image. The orchestrator sets it up and
  writes how into tooling.md.
- Material Symbols are copied from google/material-design-icons (dependencies.md,
  Icons), as android-screens.md already says they are used.

## State

Approved by the owner, 2026-12-10.

The orchestrator is setting up the emulator in parallel. If `adb devices` lists no
emulator when the rest passes, leave the two emulator checks to the orchestrator and
say so in the report.

- A.1–A.4 done: `label`, `dialog`, `gnome`, `android` in `catalog.rs`, `title_case` in
  `capitals.rs`, the catalog rewritten in sentence case with its GNOME labels marked;
  `strings.rs` unchanged against `main` (commit bed8a05). strings.md's example override
  corrected (`gnome = "Set Up"` is what the rule derives, so it would be refused).
- A.5–E done: the first screen's keys, the build, the app (token store, application,
  Flows, theme, placeholder icon, network config, navigation, the first screen), the
  host and device tests, android.md and core.md. On the emulator (`emulator-5554`):
  `connectedHttpTestingAndroidTest` passed (37 contract cases, 2 `KeystoreCipherTest`);
  a fresh debug install opens on the first screen, light, dark and in a 762 dp window;
  back leaves the app; the merged manifest names the application class and the config.

`cargo xtask check` passed on c783cf7 (2026-12-10).

Finish-slice (orchestrator, 2026-12-10):
- 1. Acceptance checks: shown. `strings.rs` unchanged in bed8a05 (0 diff lines),
  only additions since; `cargo test -p xtask` 85 passed; screenshots
  (`light`, `dark`, `wide`, `launcher`) match the mockup `pairing.png` (1, 10).
  Host and emulator tests from the implementer's run, rerun by the check's
  `android` step for the host ones. Not verified: the splash at a cold start, the
  no-camera variant, `Library` as the start screen, a lost Keystore key on a device.
- 2. `cargo xtask check` passed on 7181696, every step.
- 3. Scope: every changed file is named by the plan.
- 4. Documents compared: android.md, core.md, strings.md, dependencies.md and
  decision 0052 match (0052's override example corrected, 7181696).
- 5. Review on Fable done. Sorted: defects R1–R7 below are fixed now; suggestions
  become issues at close (token-store hardening, generator edge cases, the core made
  on the main thread); "strings.rs against main is not empty" is dropped (it has only
  the five new keys' additions, which the check's intent allows).

## Next step

The implementer fixes the review's defects, test-first where there is logic, reruns
`cargo xtask check`, and rechecks the first screen on `emulator-5554` (light, and a
short landscape window, e.g. `adb shell wm size 2400x1080` and font scale 1.3 with
`adb shell settings put system font_scale 1.3`, putting both back after):

- **R1. Buttons lost in a short window** (`ui/pairing/FirstPairingScreen.kt`): the
  bottom-aligned `Column` has no scroll, so in a short window (220 dp split screen, a
  phone on its side at a large font) the buttons are measured last and shrink or
  vanish. Make the content scroll vertically while still bottom-aligned when it fits
  (for example a `verticalScroll` column with `heightIn(min = …)` of the available
  height, or `BoxWithConstraints`). Screenshot it in the short window.
- **R2. A Keystore key that exists but cannot be used** (`secrets/KeystoreCipher.kt`):
  only a missing alias makes a new key. When `getKey` or `Cipher.init` for encryption
  throws (`UnrecoverableKeyException`, `KeyPermanentlyInvalidatedException`,
  `InvalidKeyException`), delete the alias and make a new key, then encrypt with it:
  tokens sealed with the old key are unreadable anyway and already read as `null`.
  Decryption failing still reads as `null` and does not replace the key. Say in
  android.md's Token storage.
- **R3. A line break in a `label`** (`xtask/src/strings/catalog.rs`): `title_case`
  splits on spaces only. Refuse a `label` whose text holds a line break, with a test;
  add the rule to strings.md.
- **R4. A small word with punctuation attached** (`xtask/src/strings/capitals.rs`):
  `"turn it on, then off"` gives "On," capitalised; `"(and"` is not matched. Look a
  word up in the small-word list with leading and trailing punctuation removed; tests
  for both. strings.md: say punctuation around a word is ignored for the list.
- **R5. Stale note** (`strings/catalog.toml`, `core_version`, and `app_name` if it
  says the same): the notes still describe the Android start screen. Correct them,
  then `cargo xtask strings`.
- **R6. android.md, Token storage**: a token that cannot be decrypted leaves its
  library listed; the core then gets 401 and the shell reports the device revoked
  (core.md, the shell's `Ended`), so the app opens on `Library`, not the first screen.
  Say that, not "no longer paired" as if it were forgotten.
- **R7. android.md, "The contract suite from Kotlin"**: it says the `httpTesting`
  manifest grants `INTERNET`, which the app already holds from OkHttp. Remove the
  redundant declaration from `src/httpTesting/AndroidManifest.xml` if the contract
  suite still passes on the host without it (the device run needs it only through the
  merged manifest, which keeps OkHttp's), and correct the sentence.
