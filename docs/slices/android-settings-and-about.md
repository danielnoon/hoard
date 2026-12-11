# Slice: android-settings-and-about

- Track: android-frame, milestone M2
- Design areas: [android-screens.md](../design/android-screens.md) ("The account list",
  "Settings", "About Hoard", "The window"), [android.md](../design/android.md) ("The
  app's structure"), [dependencies.md](../design/dependencies.md),
  [tooling.md](../design/tooling.md) ("The check command")
- Issues taken: #188 (say a forgotten last library couldn't be told), offered with the
  plan
- Model: medium. The hardest decision left is how the xtask reads the crates the core
  ships on Android from `cargo metadata` and their licence files; the plan names the
  inputs, the output and the check.

## Goal

The account list leads to Settings, where each paired library shows where and who you
are, renames this device and is forgotten, and to About Hoard, with the versions, the
project's pages, Copy details, the licence's texts and the open-source licences of the
app's Gradle dependencies and the core's Rust crates.

## Acceptance checks

Aimed commands only (decision 0054); tests wait for what they check, never a fixed time
(decision 0056).

- [ ] `./gradlew :app:testHttpTestingUnitTest -Pabis=x86_64` passes, with new host tests
  for: Settings' groups (the shown library first, then the others in the list's order;
  the "You are …" line for each role and an unknown one); the rename logic over the real
  core with canned HTTP (Save unavailable while the field is empty or unchanged; a
  rename saved; `NameRefused` and `NoAnswer` each kept as the dialog's error with the
  dialog open); forgetting from Settings (a library not shown, the shown one, the last
  one) through the same logic the frame uses; Copy details' text.
- [ ] `cargo test -p xtask` (or the narrowest filter that covers the new command) passes,
  with tests of the licence entries written from a small `cargo metadata` fixture.
- [ ] `cargo xtask licences` (the name may differ; see the plan) leaves the tree
  unchanged after its output is committed, and the check's step that compares it fails
  when an entry is changed by hand (shown by changing one, running only that step, and
  restoring it).
- [ ] `cargo xtask strings` leaves the tree unchanged after the catalog edits.
- [ ] `./gradlew :app:assembleDebug -Pabis=x86_64` succeeds, and the APK holds
  `res/raw/aboutlibraries.json` and both licence texts (`unzip -l`).
- [ ] On the emulator, observed and screenshotted by the orchestrator: the account list
  ends with a divider, Settings and About Hoard; Settings with two paired libraries, the
  shown one first, each with its address and "You are Daniel, an admin" (or "an
  editor"), "This device’s name" and Forget this library in the error colour; the
  rename dialog with Save unavailable until the name changes, a rename saved (the new
  name under "This device’s name" and in the account list's "Admin, on …"), and the
  error under the field with the server stopped; forgetting the library not shown, then
  the shown one (the other shown), and the last one (the first pairing screen), with
  "couldn’t be told" shown when the server is stopped, on the first pairing screen too
  (#188); About Hoard with the icon, "Hoard", "Version …", the library's row with
  "Hoard server …", Website and Report a problem opening the browser, Copy details
  (the clipboard holds the text; no snackbar on Android 17), Licence opening both texts,
  Open-source licences listing Gradle libraries and Rust crates, each opening its
  licence; Settings and About as a 600 dp column in a window 600 dp or wider; back from
  each returning to the frame with the list closed.

## Out of scope

- Showing sensitive items, per library (M4).
- The Trash, Manage tags and Library settings in the account list (M4).
- A snackbar after a turn mid-forget beyond what the frame's `ForgetReport` pattern
  already gives.
- The app's real icon (issue #46): About shows the placeholder launcher icon.
- Release builds and R8 rules for AboutLibraries (`android-release-build`).

## Plan

Kotlin is under `android/app/src/main/kotlin/dev/beaw/hoard/`, tests under
`android/app/src/test/kotlin/dev/beaw/hoard/`. Follow the frame slice's pattern: logic in
plain classes (host-tested, the real core over `CannedHttp` where the core is involved),
a `ViewModel` per Navigation 3 entry, composables that only draw.

1. **Dependency.** AboutLibraries 15.3.0: the plugin `com.mikepenz.aboutlibraries.plugin.android`
   (or the id its 15.3.0 documentation gives for an Android app) in the plugins block,
   `com.mikepenz:aboutlibraries-core` and `com.mikepenz:aboutlibraries-compose-m3`. Its
   `configPath` is `android/app/aboutlibraries/`, holding the generated Rust entries
   (step 2). A keep file in `res/raw/` (`tools:keep="@raw/aboutlibraries"`) so AGP 9's
   resource shrinking keeps the JSON. If 15.3.0 does not build with this project's AGP
   and Gradle, stop and return the question with what failed. The row is in
   dependencies.md already; add the plugin's exact id to it.

2. **The Rust crates' entries** (`xtask/src/licences.rs`, `cargo xtask licences`):
   - Runs `cargo metadata --format-version 1 --filter-platform aarch64-linux-android`
     (the target the app ships for the phone; x86_64's graph is the same for these
     crates, which a test of the fixture need not show) and walks the resolved graph
     from `hoard-core` through normal dependencies only (no dev or build dependencies),
     leaving out the workspace's own crates.
   - For each crate writes one AboutLibraries library JSON under
     `android/app/aboutlibraries/libraries/` (`uniqueId` `rust:<name>`, `name`,
     `artifactVersion`, `website` from `repository` or `homepage`, `licenses` by SPDX id
     from the `license` expression, its `OR`/`AND`/`WITH` split into ids) and one licence
     JSON per SPDX id under `android/app/aboutlibraries/licenses/` whose content is the
     standard text, unless AboutLibraries already knows that id, in which case the
     entry refers to it. Where the crate's own directory (beside its
     `manifest_path`) holds `LICENSE*`, `LICENCE*` or `COPYING*` files, their text goes
     into the crate's entry, so a copyright line the licence requires is shown. Keep the
     format AboutLibraries 15.3.0 documents for custom entries; read its README for the
     exact fields.
   - The output is sorted and stable, so running it twice changes nothing. Files no
     longer produced are removed.
   - A `licences` step in `cargo xtask check` runs it into a temporary directory and fails
     when the committed files differ, saying to run `cargo xtask licences`, as the
     `strings` step does (`xtask/src/check.rs`). It runs where the `strings` step does,
     with no Android toolchain needed.
   - Tests in `xtask` from a small `cargo metadata` JSON fixture: the graph walk (dev and
     build dependencies left out, workspace crates left out), the SPDX split, a crate's
     licence file picked up.
   - tooling.md: the command and the step in "The check command".

3. **The licence texts** (`android/app/build.gradle.kts`): a task copies `LICENSE-MIT`
   and `LICENSE-APACHE` from the repository's root into a generated assets directory
   registered on the variant (`licences/MIT.txt`, `licences/Apache-2.0.txt`), so the app
   reads them with `assets.open`.

4. **Icons**: `settings`, `link`, `bug_report`, `content_copy`, `description`, as in the
   frame slice (`symbols/android/<name>/materialsymbolsoutlined/<name>_24px.xml`).

5. **Strings** (catalog, sentence case, `label = true` on titles, headings and
   buttons, notes saying where): `settings` "Settings"; `about_hoard` "About Hoard";
   `you_are_admin` "You are {name}, an admin", `you_are_editor` "You are {name}, an editor",
   `you_are_viewer` "You are {name}, a viewer", `you_are` "You are {name}"; `this_devices_name`
   "This device’s name"; `name_field` "Name"; `name_supporting` "What {library} calls
   this device"; `save` "Save"; `rename_no_answer` "{library} did not answer";
   `rename_refused` "{library} can’t use that name. Try another."; `version` "Version
   {version}"; `hoard_server_version` "Hoard server {version}"; `website` "Website";
   `report_a_problem` "Report a problem"; `copy_details` "Copy details"; `copied`
   "Copied"; `licence` "Licence"; `licence_value` "MIT or Apache-2.0";
   `open_source_licences` "Open-source licences". Reuse `cancel`, `forget_*`, `close`,
   `app_name`. The texts of the copied details are not translated (they are for a bug
   report): build them in code.

6. **Destinations and navigation** (`ui/Destinations.kt`, `ui/HoardNavigation.kt`): data
   objects `Settings`, `About`, `Licence`, `OpenSourceLicences`. The account list gains,
   after "Pair with another library", a divider, Settings (`settings`) and About Hoard
   (`info`); each closes the list and pushes its key over `Library`. Back pops. Settings
   and About fill the width under 600 dp and are a 600 dp column in the middle from
   600 dp (a `SettingsColumn` beside `PairingColumn` in `WindowWidth.kt`).

7. **Forgetting, shared** (`ui/library/`): move the forget logic out of
   `LibraryFrameLogic` into a plain class both the frame and Settings use (the same
   rules: switch to `shownAfterForget` first when the shown library goes, switch back if
   it fails, one forget at a time, the outcome kept for the composition to act on once).
   Its tests move with it.

8. **#188, the message after the last library goes**: an activity-scoped holder (a
   `ViewModel` scoped to the activity, as `LinkViewModel` is) of one pending notice;
   `HoardNavigation` puts a `SnackbarHost` over every screen and shows the notice once,
   then clears it. Forgetting the last library, from the frame or Settings, sets
   `forget_not_told` or `forget_failed` there before the back stack becomes
   `FirstPairing`, so the first pairing screen shows it. The frame's and Settings' own
   snackbars stay where the screen stays.

9. **Settings** (`ui/settings/SettingsScreen.kt`, `Settings.kt`, `SettingsViewModel.kt`):
   a `Scaffold` with a top bar (back, `settings`); one group per paired library from
   `core.libraries()`, the shown one first, then the others in the list's order; each
   group: a heading with the library's name; a `ListItem` with `dns`, not clickable, the
   address (`addressShown`) and under it the "You are …" line from the entry's
   `userName` and `role` (the shell's role for the shown library when read); a
   `ListItem` with `devices`, "This device’s name" and the entry's `deviceName`, opening
   the rename dialog; a `ListItem` with `close`, "Forget this library", in the error
   colour, opening `ForgetDialog`, then forgetting through step 7's class with a
   `Snackbar` for not told or failed.
   - **The rename dialog**: an `AlertDialog` titled `this_devices_name`, an
     `OutlinedTextField` labelled `name_field` holding the name, with the supporting text
     `name_supporting`; Cancel and Save; Save unavailable while the field is empty (after
     trimming) or unchanged; Save calls `core.renameThisDevice(id, name)`, shows a
     progress ring in place of Save's label, closes the dialog on success, and keeps it
     open with the error under the field (`rename_no_answer` for `NoAnswer`,
     `rename_refused` for `NameRefused`, `rename_no_answer` for `Failed` too, logged
     under the tag `Settings`). The rename's state is in the `ViewModel`, so a turn keeps
     the dialog, the text and the error.

10. **About** (`ui/about/AboutScreen.kt`, `About.kt`, `AboutViewModel.kt`): a `Scaffold`
    with a top bar (back, `about_hoard`):
    - the head: the launcher icon drawn at 88 dp as the system draws it (the adaptive
      icon's drawable rendered to a bitmap), `app_name` in the headline style, `version`
      with the package's `versionName`;
    - the library's row: `dns`, the shown library's name, under it `hoard_server_version`
      with the shell's `serverVersion`; absent while it is null;
    - Website (`link`): opens `https://github.com/danielnoon/hoard` in the browser;
      Report a problem (`bug_report`): `https://github.com/danielnoon/hoard/issues/new`;
    - Copy details (`content_copy`): puts on the clipboard, as plain text with the label
      "Hoard details", the lines `Hoard <versionName>`, `Hoard server <version>` (or
      `Hoard server: not known`), `<Build.MANUFACTURER> <Build.MODEL>`, `Android
      <Build.VERSION.RELEASE> (API <SDK_INT>)`; on API 31 and 32 only, a `Snackbar`
      `copied` (Android 13 and later say so themselves). The text is built by a plain
      function, tested;
    - Licence (`description`, `licence_value` under `licence`): pushes `Licence`, a screen
      with a top bar (back, `licence`) showing both texts from the assets, each under its
      name, in a scrolling column in the monospace body style;
    - Open-source licences (`description`): pushes `OpenSourceLicences`, a screen with a
      top bar (back, `open_source_licences`) holding AboutLibraries' Material 3
      `LibrariesContainer` over the generated data; a tap shows the library's licence as
      AboutLibraries does.

11. **Documents**: android.md ("The app's structure": Settings, About, the shared forget,
    the notice holder, the licence assets and AboutLibraries), tooling.md (the xtask
    command and the check step), dependencies.md (the plugin's id).

12. **Verify** with the aimed commands in the acceptance checks and
    `./gradlew :app:assembleDebug -Pabis=x86_64`. The orchestrator runs the emulator
    checks.

## Decisions made here

- AboutLibraries 15.3.0 makes the open-source licences list (owner, 2026-12-10): written
  into dependencies.md and android-screens.md.
- The Rust crates come from `cargo metadata` through an xtask command, checked in and
  kept current by the check (owner, 2026-12-10): android-screens.md; tooling.md gets the
  command with the code.
- The Licence row opens an in-app screen with both texts copied from the repository at
  build time (owner, 2026-12-10): android-screens.md.

## State

Approved by the owner, 2026-12-10. All steps built (6230d5a, 039ac11); main merged in
(7be177b).

finish-slice, 2026-12-11:

- Step 1, emulator (hoard-api37, the debug APK of 039ac11): the account list ends with
  Settings and About Hoard; About with the icon, version, the library's server version,
  Copy details (the clipboard's preview shows the text), Licence (both texts), the
  open-source list with Gradle libraries and Rust crates, a crate's own licence with its
  copyright lines; Settings with two libraries, the shown one first, roles for an admin
  and an editor; the rename dialog with Save unavailable while empty, a rename saved,
  "bazzite did not answer" under the field with the server stopped; forgetting the
  library not shown, then the last one with its server stopped, which showed the first
  pairing screen with "couldn’t be told" (#188). Not yet seen: the 600 dp column, the
  browser opening, back from Settings.
- Step 3, scope: within the plan (the Plugin Portal repository and the rename answer in
  `CannedHttp` are needed by it).
- Step 5, review (Opus), once. All findings go to the implementer below; finding 6 (two
  forgets at once from the frame and Settings) is covered by item 2's one forget runner.

## Next step

The implementer fixes these, each with a test where it can have one (decision 0056: no
fixed waits), aimed runs only, then reports.

1. **About crashes on Android 12 and 12L** (`ui/about/AboutScreen.kt` around 129):
   `PackageManager.PackageInfoFlags` and that `getPackageInfo` overload need API 33;
   `minSdk` is 31. Use `getPackageInfo(packageName, 0)` (with the deprecation
   suppressed) or gate on `SDK_INT`. Look for any other API above 31 used in this
   slice's code and the frame's.
2. **Back from Settings during a forget cancels it halfway** (`ui/library/Forgetting.kt`):
   the `Forgetter` runs in the Settings entry's `viewModelScope`; leaving the entry
   clears it, the core's task is aborted, and the switch back is skipped. Make one
   forget runner for the whole app, scoped to the activity (as `NoticeViewModel` is),
   used by the frame and Settings: one forget at a time across both, the work finishing
   whatever screen is left, its outcome reported once to whichever screen is showing
   (the snackbar there, or the notice on the first pairing screen when no library is
   left). A switch back after a failure runs even if cancelled (`NonCancellable`).
3. **The #188 notice can be lost on a turn** (`ui/HoardNavigation.kt`, the
   `LaunchedEffect(notice)` block, and the same pattern in `ForgetEffect`): the notice is
   consumed before `showSnackbar` returns, in a scope a turn cancels. Consume it after
   the snackbar has been shown (or dismissed), so a turn shows it again.
4. **Licence ids** (`xtask/src/licences.rs`): `spdx_ids` turns a `WITH` exception
   (`LLVM-exception`) into a licence reference; keep the licence before `WITH` and drop
   the exception id (the crate's own files, when it has them, carry the exception's
   text). Fix the fixture's assertion.
5. **The list is longer than what ships** (`xtask/src/licences.rs`): `cargo metadata`
   unifies features across the workspace, so desktop and binding-generator crates are
   listed. Take the crates from `cargo tree -p hoard-core --target aarch64-linux-android
   -e normal --prefix none` (or `cargo metadata` with only `hoard-core`'s features
   resolved, if that is cleaner), so the list is what the app is built with; keep proc
   macros out only if they are build-time only (they are: a proc macro does not ship in
   the library, so leave them out). Update tooling.md's "longer, never shorter" line,
   then rerun `cargo xtask licences` and commit the new output.
6. **The account list's sheet opens half-expanded** (seen on the emulator): About Hoard
   sits behind the gesture bar until the sheet is dragged up. Open it fully expanded
   (`skipPartiallyExpanded = true`).
7. **The Licence screen's text** (seen on the emulator): the files' hard line breaks at
   about 72 characters wrap raggedly at a phone's width. Join the lines inside each
   paragraph (a blank line ends a paragraph; keep the Apache licence's indented and
   numbered lines starting their own line) and show it in the body style.
8. **Hardening and tests in the slice's own code:**
   - the rename dialog's state in `SettingsViewModel` (with `Dispatchers.setMain` or the
     logic moved to a plain class): the error and the text kept with the dialog open,
     edits ignored while saving, Saved closing it;
   - the choice between the screen's snackbar and the notice as a plain function, tested;
     `ForgetLogicTest` gains the last library forgotten with the library down
     (`NotTold`, `librariesLeft = false`, the not-told notice);
   - the forget runner of item 2: a second forget while one runs, the outcome consumed
     once, the work surviving the screen that started it;
   - the xtask fixture: normal dependencies of a build-only crate left out, `LICENCE*`,
     `COPYING*` and lower-case names, a crate with licence files and no `license`
     field, and `run` removing stale files and not rewriting unchanged ones;
   - `ForgetLogicTest`'s assertion that the first library never became active waits for
     the listener's state rather than passing when it has not been called;
   - one licence entry per distinct licence text, so the 146 near-identical MIT and
     Apache texts do not each make an entry, if AboutLibraries can share a licence
     between libraries (it can: libraries refer to licences by hash).
