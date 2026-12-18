# Slice: android-pairing-hardening

- Track: backlog-android, milestone M2
- Design areas: [android.md](../design/android.md) ("The app's structure", "Backup",
  "Destinations", "The pairing flow", "Platform pieces" (token storage), "Network")
- Issues taken: #153, #155, #156, #166, #167, #172. #38, which the roadmap line also
  names, was closed by pull request #210: `OkHttpHttpClient` already runs its blocking
  reads on `Dispatchers.IO.limitedParallelism(BLOCKING_THREADS)`. Nothing is built for it.
- Model: medium. The hardest decisions left to the implementer are the asker's waiting
  rules and holding the first frame until the core is made; the plan spells both out.

## Goal

The Android app's pairing and startup no longer lose or expose what they hold: the core
is made off the main thread, backup leaves out the core's files, the token store survives
a power loss consistently, a pairing link survives process death without showing its code
in `toString()`, and an ask for the local-network permission always ends.

## Acceptance checks

- [ ] `KeystoreSecretStoreTest` has, and passes, tests for: a failed write (the directory
  made unwritable) leaves `get` and the file on disk agreeing on the old entries; an
  empty key round-trips; a truncated last line that still decodes as Base64 reads as
  `null` or the store moves the file aside, never a wrong token; the directory is synced
  after the rename (a recording `syncDirectory` double sees one call per write, after the
  move). (#155)
- [ ] `res/xml/backup_rules.xml` and `res/xml/data_extraction_rules.xml` exist, each
  excluding the `core/` directory of the `file` domain (and, for data extraction, from
  both `cloud-backup` and `device-transfer`), and the manifest's `<application>` names
  them through `android:fullBackupContent` and `android:dataExtractionRules`. (#153)
- [ ] `HoardApplication` starts making the core on a background dispatcher in
  `onCreate`, and no code path constructs `HoardCore` on the main thread: `MainActivity`
  keeps Android's splash screen up (an `OnPreDrawListener` on `android.R.id.content`
  returning `false`) until the core is made, and calls `setContent` only after it. A
  core that cannot be made still fails as an uncaught exception, as before (the page for
  it is `android-screens`'). A host test of the holder (`CoreStartup` below) shows the
  maker runs on the dispatcher it is given, once, and that `await` returns its core or
  rethrows its failure. (#156)
- [ ] `ConfirmPairing(...).toString()` and `PairingProblem(...).toString()` contain no
  part of the code of the link they hold (host test with a real pairing link), and two
  keys that differ only in their link have different content keys (host test of the
  content-key function). (#167)
- [ ] `LinkViewModel` keeps the link it is checking in its `SavedStateHandle` and, made
  again with that handle while no outcome was reached, starts the same look again; once
  the outcome has been consumed or the look cancelled, the handle holds no link. Host
  test with a `SavedStateHandle` built from a map. (#166)
- [ ] `LocalNetworkTest` has, and passes, host tests of `LocalNetworkAsker` with a fake
  launcher for: an ask while no activity is started does not launch, and launches when
  one starts, and its result answers the wait; an activity that finishes while the
  prompt is up ends the wait as `false`; a recreated activity (detach then attach of a
  new launcher, not finishing) keeps the wait open and its result answers it; an ask
  made after a wait was ended starts a new prompt rather than joining the stale one. (#172)
- [ ] `android.md` describes what this slice built: the core made off the main thread
  and the splash screen held, the directory sync, the backup rules, the keys' redaction
  and content key, `LinkViewModel`'s saved link, and the asker's rules.
- [ ] Locally: `./gradlew :app:testHttpTestingUnitTest --tests 'dev.beaw.hoard.secrets.*'
  --tests 'dev.beaw.hoard.net.*' --tests 'dev.beaw.hoard.ui.pairing.*' --tests
  'dev.beaw.hoard.CoreStartupTest'` passes. CI's `android` job passes on the pushed head.

## Out of scope

- A page for a core that cannot be made: `android-screens` (#152).
- A Keystore key invalidated by the system itself (not a planted one), tried on a
  device: the owner's observation, filed as an issue when #155 closes.
- Caching the loaded `KeyStore` in `KeystoreCipher`: not asked for; the core's calls
  into the store run off the main thread once the core is made off it.
- Measuring startup on the owner's phone: the core is moved off the main thread
  regardless; the owner's eyes confirm the splash screen holds and lets go.

## Plan

1. **Token store (#155)** — `android/app/src/main/kotlin/dev/beaw/hoard/secrets/KeystoreSecretStore.kt`.
   Add a constructor parameter `syncDirectory: (File) -> Unit = ::fsyncDirectory`, called
   with `file.parentFile` after the `ATOMIC_MOVE` in `write`. `fsyncDirectory` opens the
   directory with `android.system.Os.open(path, OsConstants.O_RDONLY, 0)`, `Os.fsync`,
   `Os.close`; an `ErrnoException` from it is logged and not thrown (the rename has
   happened; the store and the file agree). Host tests pass a recording lambda, since
   `android.system.Os` is not on the host's JVM. Add the tests of the acceptance check to
   `KeystoreSecretStoreTest`, beside its existing ones, with its `SoftwareCipher`. For
   "unwritable directory", `dir.setWritable(false)` after a first successful write; skip
   (JUnit `Assume`) when running as a user the permission does not bind (root). The
   truncated-line test truncates the file inside the sealed token's Base64 at a length
   that still decodes; it reads as `null` (the cipher's tag fails), which is the
   expected outcome; assert that.
2. **Backup (#153)** — two XML files in `android/app/src/main/res/xml/`:
   `backup_rules.xml` (`<full-backup-content><exclude domain="file" path="core/"/></full-backup-content>`)
   and `data_extraction_rules.xml` (`<data-extraction-rules>` with `<cloud-backup>` and
   `<device-transfer>`, each `<exclude domain="file" path="core/"/>`). Name them on
   `<application>` in `AndroidManifest.xml`. A short comment in each says why (the
   tokens never leave the device; docs/design/android.md, "Backup").
3. **Core off the main thread (#156)** — new `android/app/src/main/kotlin/dev/beaw/hoard/CoreStartup.kt`:
   ```kotlin
   /** Makes the core once, on [dispatcher], from [scope]; [await] waits for it. */
   class CoreStartup(scope: CoroutineScope, dispatcher: CoroutineDispatcher, make: () -> HoardCore) {
       val ready: Boolean            // the core is made, or making it failed
       suspend fun await(): HoardCore   // the core, or the failure rethrown
   }
   ```
   Keep it to what `MainActivity` needs: a `Deferred<HoardCore>` made with
   `scope.async(dispatcher, start = CoroutineStart.DEFAULT) { make() }`; `ready` is
   `deferred.isCompleted`. Make it generic (`CoreStartup<T>`) if that is what lets the
   host test run without the native core; the test passes a plain object and a
   `StandardTestDispatcher`, and checks the maker's thread or dispatcher, that it ran
   once, and `await`'s result and rethrown failure.
   In `HoardApplication`: replace `val core by lazy` with
   `val coreStartup = CoreStartup(applicationScope, Dispatchers.IO) { HoardCore(...) }` (an application-lifetime `CoroutineScope(SupervisorJob())`)
   started in `onCreate` (override it), the same arguments as today. Keep no other
   `HoardCore` constructor call anywhere.
   In `MainActivity.onCreate`: after `super.onCreate`, attach an `OnPreDrawListener` to
   `findViewById<View>(android.R.id.content)` that returns `coreStartup.ready` and removes
   itself once true; then `lifecycleScope.launch { val core = coreStartup.await(); ... }`
   does what `onCreate` does with the core today: `setContent`, and `open(intent)` for a
   fresh start. The `link` and `forgetting` ViewModels' factories read the core: create
   them inside that block, after `await` (their `by viewModels` delegates are lazy, so
   first touching them there is enough; nothing may touch them before). A failure from
   `await` is rethrown on the main thread, so it crashes as today. `onNewIntent` before
   the core is ready keeps the newest intent (`setIntent` already does) and the block's
   `open(intent)` handles it; take care a restored activity (non-null saved state) still
   does not re-open its intent.
4. **Keys redacted (#167)** — `android/app/src/main/kotlin/dev/beaw/hoard/ui/Destinations.kt`.
   Override `toString()` on `ConfirmPairing` and `PairingProblem` to print the link with
   its code replaced by `…`. Find how the core's `Debug` and its Kotlin binding hide the
   code (search `hoard-core` for the pairing link's `Debug`) and redact the same part;
   if the binding offers a redacting function, use it, else redact everything after the
   link's address (`pairingLinkAddress(link)`), and a text that is not a link prints as
   `…` whole. In `HoardNavigation.kt`, give the `ConfirmPairing` and `PairingProblem`
   entries an explicit content key: a function `pairingContentKey(key: NavKey): String`,
   in `ui/pairing/PairingStack.kt` or beside the keys, returning the key's class name and
   a SHA-256 hex digest of its serialized form (kotlinx.serialization's `Json` over the
   key's serializer, already a dependency). Check how `entry<T>` takes a content key in
   the Navigation 3 version the app uses, and that `overlayContentKey` /
   `exits.onStack` in `HoardNavigation` agree with it. Tests in `PairingStackTest` or a
   new `DestinationsTest`.
5. **Link kept in saved state (#166)** — `ui/pairing/PairingViewModels.kt`. `LinkViewModel`
   takes a `SavedStateHandle` (its factory in `MainActivity` uses
   `initializer { LinkViewModel(createSavedStateHandle(), pairingOver(...)) }`). `open`
   writes the link to the handle under one key before the look; on completion with an
   outcome it stays until `consume()`, which clears it; `cancel()` clears it. In `init`,
   a link in the handle with no outcome starts `open(link, ask)` again: the ask is the
   application's `localNetworkAsker::ask`, so pass the asker (or an `ask` function) to the
   constructor rather than to `open`, and keep `open(link)`'s callers in step. The
   `Attempt` base class keeps its shape; override `consume` and `cancel` or add a hook.
   Host test in `PairingTest`'s style (`dev.beaw.hoard.ui.pairing`), with
   `SavedStateHandle(mapOf(...))` and a fake `Pairing` or the canned-HTTP one the
   existing tests use; check how `PairingTest` makes a `Pairing` and drives ViewModels
   (`Dispatchers.setMain` with a test dispatcher).
6. **The asker's rules (#172)** — `net/LocalNetwork.kt`, `LocalNetworkAsker`, and
   `MainActivity`. The activity reports its lifecycle to the asker:
   `attach(launch)` in `onCreate` as now; new `started(launch)` in `onStart` and
   `stopped(launch)` in `onStop`; `detach(launch, finishing = isFinishing)` in
   `onDestroy`. Rules, each ignoring a launcher that is not the attached one:
   - `ask()` with a wait pending joins it (as now).
   - `ask()` with no wait pending creates one. If the attached launcher is started, it
     launches now; otherwise the wait is marked "to launch", and `started` launches it.
     With no launcher attached at all, the wait is also "to launch" (an activity being
     made will attach and start).
   - `onResult(granted)` completes the pending wait and clears it (as now).
   - `detach(launch, finishing = true)` while a wait is pending completes it with `false`
     and clears it; `finishing = false` (recreation) leaves it for the new activity,
     whose result answers it. A wait that was launched by the old activity and is not
     answered by the new one's launcher result cannot be told apart and is out of scope.
   - The waiters count and "nobody left waiting clears the wait" stay as now.
   Keep it free of Android types so `LocalNetworkTest` drives it with plain lambdas. All
   calls happen on the main thread; say so in its KDoc rather than adding locks.
7. **Docs** — bring `docs/design/android.md` to the code: "The app's structure" (the core
   made in `onCreate` off the main thread, the splash screen held until it is), token
   storage (the directory synced after the rename), and check that the three paragraphs
   written with this plan (Backup, the keys' saved state, the asker) match what was built.

Run locally only the test classes named in the acceptance check, with `--no-daemon` or
followed by `./gradlew --stop`, under `timeout 1200`. CI runs the rest.

## Decisions made here

- Backup leaves out `files/core`; preferences stay backed up (owner, 2026-12-18; written
  into android.md, "Backup").
- The pairing keys keep the whole link in saved state, redacted in `toString()`, with a
  digest as content key; `LinkViewModel` saves and resumes the link it checks (owner,
  2026-12-18; android.md, "Destinations").
- The asker prompts only while an activity is started; a finishing activity ends the
  wait as refused (owner, 2026-12-18; android.md, "How the app asks").
- The implementer is medium (owner, 2026-12-18).

## State

Approved by the owner, 2026-12-18. Built (2aed07f0). finish-slice: scope matches the
plan; design file checked (one line fixed: the core's failure page is issue #152);
review done (large model), findings below are being fixed; CI on the pushed head pending.

## Next step

Review fixes, all in this slice's files (then the orchestrator pushes and reruns CI):

1. **Defect: a link arriving before the core is made is lost after a restore.**
   `MainActivity`: hold the link to open in a `pendingLink: String?` saved in
   `onSaveInstanceState` (the link is already allowed in saved state, as the keys hold
   it). In `onCreate`: `pendingLink = savedInstanceState?.getString(KEY) ?:` (the link of
   `intent` when `savedInstanceState == null`, else `null`). `onNewIntent`: `setIntent`,
   then if the core is made `link.open(it)`, else `pendingLink = it` (the newest wins).
   In the block after `await`: open `pendingLink` if set, then clear it. One private
   `linkOf(intent): String?` keeps today's rules (not `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY`,
   `ACTION_VIEW`, `dataString`). Covers a restored process getting a link by
   `onNewIntent` and a rotation during the splash on a cold start from a link. Update
   android.md's sentence on `onNewIntent` to say this.
2. **No blank frame:** the `OnPreDrawListener` releases on a flag set right after
   `setContent`, not on `CoreStartup.ready`.
3. **No look started inside composition:** touch `link` (and `forgetting`) in the block
   before `setContent`, so `LinkViewModel.init` runs outside the first composition.
4. **`KeystoreSecretStoreTest` truncated-line test:** also assert that no
   `device-tokens.damaged` exists, so it proves the cipher's tag fails.
5. **`LinkViewModelTest`:** bound `http.reached.await()` with `withTimeout`, as the
   test's other wait is.
