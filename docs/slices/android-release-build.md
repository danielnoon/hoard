# Slice: android-release-build

- Track: android-release, milestone M2
- Design areas: [android.md](../design/android.md) (Building the core in, 16 KB page
  size, Observed on the owner's phone, Open), [tooling.md](../design/tooling.md) (the
  check command, CI's jobs, the emulator)
- Issues taken: #12; #13 if the 16 KB image boots; #14
- Model: medium. The hardest decision is which keep rules the app needs, and a run of the
  minified app settles it.

## Goal

A minified release build of the app works as the debug build does, on an emulator and on
the owner's phone, and CI builds and checks its APK.

## Acceptance checks

- [ ] `./gradlew assembleRelease` writes a minified, resource-shrunk, unsigned APK for
  `arm64-v8a` alone, and `./gradlew assembleProfile` the same build signed with the debug
  key.
- [ ] CI's `android` job builds the release APK and checks its native libraries for 16 KB
  page size, beside the debug APK's.
- [ ] The minified app on an emulator (the `profile` build with `-Pabis=x86_64`), paired
  with a scratch library: it pairs with a link, shows the grid's thumbnails, opens a
  picture, plays a video and a sound, plays on with Hoard out of sight, searches, shows
  details, Settings, the licence and the open-source licences; an item added to the
  library appears without a reload (a listener's callback). `adb logcat` holds no
  `ClassNotFoundException`, `NoSuchMethodError`, `UnsatisfiedLinkError` or serialization
  error from the app.
- [ ] After `adb shell am kill` with Hoard out of sight on Settings, and again on the
  open-source licences, starting it returns to the same screen.
- [ ] The names of the classes that are saved by name are kept: `mapping.txt` maps every
  implementation of `NavKey` to itself.
- [ ] The merged release manifest still has `PlaybackService` and the `FileProvider` not
  exported, and the release build is not debuggable. `PlaybackTest`'s `controllerAccess`
  tests pass unchanged.
- [ ] A run on Android 17.2's 16 KB image, `adb shell getconf PAGE_SIZE` reading 16384,
  pairs and shows the grid; or android.md records what stopped the image.
- [ ] The owner runs the minified app on their phone, installed over the copy there, and
  says what they saw: still paired, grid, a picture, a video, a sound out of sight, and
  the scanner reading a pairing code, which the emulator cannot show. (Orchestrator.)

## Out of scope

- Signing with the release key, and CI's run on a tag: `android-release-signing`.
- `versionCode` and `versionName`, which stay 1 and 0.0.0: an issue, for the
  orchestrator to file.
- Registering the app with Android's developer verification, and Play's declaration for
  `ACCESS_LOCAL_NETWORK`: an issue, for the orchestrator to file. android.md records what
  was read.
- Any change to the app's Kotlin code. A crash that no keep rule can fix is a question to
  return with.
- An `applicationId` of its own for test builds.

## Plan

1. **Build types**, in `android/app/build.gradle.kts`: `release` sets
   `isMinifyEnabled = true`, `isShrinkResources = true` and `proguardFiles(
   getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")`, with
   no signing config. `profile` keeps `initWith(release)` and the debug key, and drops
   `isMinifyEnabled = false`: it becomes the release build with a signature that installs
   over a debug build. Correct its comment and the one over `targetAbis`, whose default
   does not change.
2. **Keep rules**, in `android/app/proguard-rules.pro`, each with a comment that says who
   reaches the class and how. The JNA AAR ships none (read in 5.19.1). Start from:
   - JNA's own (its FAQ): `-dontwarn java.awt.*`, `-keep class com.sun.jna.** { *; }`
     (native code looks its classes and members up by name), and the members of
     `* extends com.sun.jna.*`;
   - the generated bindings in `dev.beaw.hoard.core`: the `Structure`s, `Library`
     interfaces and `Callback`s JNA reflects on. Keep what JNA reaches, not the whole
     package, if a run shows the narrower rule is enough;
   - `-keepnames class * implements androidx.navigation3.runtime.NavKey`. Navigation 3
     saves a key's class name and restores it with `Class.forName`, so a name R8 chose
     would differ after an update. kotlinx.serialization ships rules for serializers, and
     zxing-cpp for its own classes; do not repeat them.
   Add another rule only for a failure seen in a run, and name the failure in its comment.
3. **xtask**, `xtask/src/android.rs`: `build_and_check` also runs `assembleRelease` and
   checks `app/build/outputs/apk/release/app-release-unsigned.apk`, after the debug APK
   and before the contract suite. Update the module's comments, the command's help in
   `main.rs` and the check's description in `check.rs`. Follow the code there; the
   existing tests of `assess` cover the check itself.
4. **Run it** on the `hoard-api37` emulator, as tooling.md describes, with a scratch
   library holding a few pictures, a video and a sound. **The owner's phone may be
   attached to adb: export `ANDROID_SERIAL=emulator-5554` before the first adb or Gradle
   install command, and never install on, or send a command to, any other device.**
5. **16 KB**: install `system-images;android-37.2;google_apis_ps16k;x86_64` and make an
   AVD `hoard-ps16k`. Give the boot five minutes. If it boots, repeat pairing and the
   grid there. If it does not, record what the log says and stop: no other image. Either
   way delete the AVD and that image afterwards, and stop the emulator and the server.
6. **Documents**: android.md (the build types, the keep rules and why each is there, the
   16 KB result, "Not observed", Open; under Network, that Play asks for a declaration
   for `ACCESS_LOCAL_NETWORK`, its form due June 2027 and mandatory from 2027-08-25, and
   that no such request was found for F-Droid, both read 2026-12-24), tooling.md (the
   `android` step in both tables), `android/README.md`, the README's open question.

No test can be written first for the keep rules: they are shown by the run in step 4, and
CI then guards that the release builds. One Gradle build at a time, `timeout` on every
long command, and `./gradlew --stop` at the end.

## Decisions made here

- `arm64-v8a` alone ships (owner, 2026-12-24): decision 0101, android.md.
- CI signs on a tag, in the track's second slice (owner, 2026-12-24): decision 0101,
  android.md, the roadmap.
- One more 16 KB image is tried, Android 17.2, and deleted afterwards (owner,
  2026-12-24).
- The phone runs the minified build signed with the debug key before the merge, over the
  installed copy (owner, 2026-12-24).

## State

Steps 1 to 6 done, 2026-12-24. Every acceptance check but the owner's phone run passes:
the minified build ran on the `hoard-api37` emulator with a scratch library and on the
Android 17.2 16 KB image (`PAGE_SIZE` 16384, paired, grid), no keep rule had to be added
after the first run, and the 16 KB image and its AVD are deleted. What was seen is in
android.md. Profile APK for `arm64-v8a`: 47,584,012 bytes unminified, 12,208,487 minified.

**Orchestrator's check, 2026-12-24.** Seen on the build output: the release APK is unsigned,
`arm64-v8a` alone and not debuggable; the 15 `NavKey`s map to themselves; `PlaybackService`
and the `FileProvider` are not exported. Seen on the API 37 emulator with the minified
`x86_64` build, unpaired: it starts, and Pair with a link comes back in a new process
after `am kill`. The paired runs and the 16 KB run are the implementer's observations.
Scope and documents compared with the diff: they match. Open: CI on `c6f4f0b5`, the
independent review, the owner's phone.

**Review, one pass on the large model, 2026-12-24.** Three findings to fix, below; a fourth
(two diagnostics that print a class's minified name) goes to an issue. The fixes are not
reviewed again.

## Next step

Implementer, in one round:

1. **An update can crash on restore.** Saved state names more than the `NavKey`s by class:
   `rememberSaveable { mutableStateOf(..) }` saves Compose's `ParcelableSnapshotMutableState`,
   whose class name Android writes into the parcel, and `mapping.txt` renames it (`uz3`), so
   a build with other names cannot read it.
   - Reproduce it first on `hoard-api37`, unpaired, with the APKs already built: install the
     debug `x86_64` APK, open Pair with a link and type a few letters, go Home, `adb install
     -r` the minified one, and start Hoard again from its task. Record what happens.
   - Add `-keepnames class * implements android.os.Parcelable`. Look in the savers of the
     Compose and Material 3 states the app uses for an enum or another
     `java.io.Serializable` saved as itself, whose class name is written too; if there is
     one, keep those names as well, by the narrowest rule that covers them.
   - Repeat the update with the new build, and once more from the minified build without the
     rule to the one with it: the first must restore the typed text. State what the second
     does; no released build has those names, so it need not work.
2. **The `Library` rule matches nothing**: the bindings are plain objects that use
   `Native.register`. Remove it, and correct the rules' comment and android.md's table.
   Confirm in `mapping.txt` that nothing the bindings need changed.
3. **ci.yml's comment on the `android` job** still says it builds the debug APK alone.

Bring android.md to the result, build the `arm64-v8a` profile APK again for the phone, and
report as before.

Then the orchestrator: push, CI, the owner's phone run.
