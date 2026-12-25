# Slice: release-version

- Track: release-version, milestone M2
- Design areas: [tooling.md](../design/tooling.md#ci), [android.md](../design/android.md),
  [server.md](../design/server.md), [gnome.md](../design/gnome.md)
- Issues taken: the "Version numbers" part of #353, which stays open for its other two parts
- Model: medium. The mechanism is settled below; the hardest thing left is wiring it into
  three builds.

## Goal

A build of a tag `vX.Y.Z` shows `X.Y.Z` in both apps' About and as the server's version, with
an Android `versionCode` that rises with it, and any other build says it is not a release.

## Acceptance checks

- [ ] `.github/scripts/test-version.sh` passes, and CI's `changes` job runs it: it covers a
  tag, a refused tag, a pull request or branch build, and the `versionCode` of each.
- [ ] A refused tag fails its CI run before anything is built: the `changes` job runs
  `version.sh name` for the run's own ref, and every building job needs `changes`.
- [ ] In the pull request's CI run, the `flatpak` job shows `hoard-server --version` in the
  finished build printing `hoard-server dev-<8 characters of the head commit>`, and fails if
  it prints anything else.
- [ ] In the same run, the `android` job reads `versionName` and `versionCode` back from the
  release APK with `aapt2`, and fails unless they are `dev-<commit>` and 1.
- [ ] Locally, with `VERSION` holding `0.2.0` (not committed), the app's merged release
  manifest has `versionName` 0.2.0 and `versionCode` 2000.
- [ ] No crate's code reads `CARGO_PKG_VERSION`
  (`grep -rn CARGO_PKG_VERSION crates` finds nothing), and `cargo test -p hoard-server
  --test api server_info` and the GNOME test
  `details_hold_both_versions_and_the_servers_last_lines` pass.
- [ ] No workflow puts a tag's name into a script by an expression, and no job gains a cache.

## Out of scope

- Developer verification and Play's local-network declaration: they stay in #353.
- Pre-release tags: the owner chose to refuse them.
- Refusing a tag lower than the last release: a phone refuses such an APK by itself.
- `sign-android.yml` and `publish-flatpak.yml`: unchanged. Their own looser check of the
  tag's name stays, as the guard of the job that holds the key.
- The crates' own `version = "0.0.0"`: it stays and nothing shows it.
- What an app does when it meets a server of another version: an open question in
  `docs/design/README.md`.

## Plan

One file, `VERSION` at the repository's root, holds the version a build shows. It is
committed holding `dev`, so a local build needs nothing. CI writes over it in its checkout
before it builds. All three builds read it, the Flatpak's included, whose sandbox gets the
source tree but no environment.

1. **`.github/scripts/version.sh`**, in the style of the scripts beside it (header comment,
   `set -euo pipefail`), with `LC_ALL=C`:
   - `version.sh name` reads the environment: `GITHUB_REF_TYPE`, `GITHUB_REF_NAME`, and
     `COMMIT` (a full commit hash). For the ref type `tag` it prints the name without its
     `v`, only when the name matches `^v(N)\.(N)\.(N)$` with N `0|[1-9][0-9]{0,2}`, and when
     its code is above 1 (so `v0.0.0` and `v0.0.1` are refused). For any other ref type it
     prints `dev-` and the first 8 characters of `COMMIT`, which must be 40 lowercase hex
     characters. Anything else: a line starting `::error::` on standard error, exit 1,
     nothing on standard output.
   - `version.sh code <version>` prints Android's `versionCode`: `X.Y.Z` gives
     `X * 1000000 + Y * 1000 + Z`; `dev` or `dev-<8 hex>` gives 1; anything else fails as
     above. The largest, 999.999.999, is below Android's limit of 2,100,000,000.
2. **`.github/scripts/test-version.sh`**, written first, in the style of
   `test-sign-apk.sh`. Names: `v0.1.1`, `v0.2.0`, `v1.0.0`, `v999.999.999` accepted; `v0.2`,
   `v1.2.3.4`, `v01.2.3`, `v0.2.0-beta.1`, `v0.1000.0`, `v0.0.1`, `v`, `0.2.0`,
   `v1.2.3;id`, `v1.2.3/x`, `v 1.2.3` refused with empty standard output; a branch named
   `v1.2.3` gives `dev-<commit>`; an empty or short `COMMIT` fails. Codes: 0.1.0 is 1000,
   0.1.1 is 1001, 0.2.0 is 2000, 1.0.0 is 1000000, 999.999.999 is 999999999, `dev` and
   `dev-4a3ddd1f` are 1, an empty string fails; and codes rise along
   0.1.0, 0.1.1, 0.1.999, 0.2.0, 0.999.999, 1.0.0.
3. **Rust.** In `crates/hoard-api/src/lib.rs`, beside `API_VERSION`:
   `pub const VERSION: &str = include_str!("../../../VERSION").trim_ascii();`, documented as
   the version this build shows. It replaces each `env!("CARGO_PKG_VERSION")`:
   `hoard-gnome/src/application.rs` (two), `hoard-gnome/src/dialogs.rs`,
   `hoard-server/src/api/server_info.rs`, `hoard-server/src/main.rs`,
   `hoard-server/tests/api.rs`. The server's clap command becomes
   `version = hoard_api::VERSION`, which `--version` and so GNOME's Copy Details print. A
   comment on the version in the root `Cargo.toml` says it is not the version shown.
4. **Android**, `android/app/build.gradle.kts`: `versionName` is the trimmed text of
   `VERSION` (`providers.fileContents`), and `versionCode` is what
   `.github/scripts/version.sh code <name>` prints (`providers.exec`), so the rule is
   written once and a bad name fails the build. Add `VERSION` to `coreSources`, since the
   core compiles `hoard-api`.
5. **`.github/scripts/changed-areas.sh`**: `VERSION` belongs to both areas.
6. **`.github/workflows/ci.yml`**:
   - A workflow-level `env`:
     `COMMIT: ${{ github.event.pull_request.head.sha || github.sha }}`.
   - `changes`, after its checkout: run `test-version.sh`, then `version.sh name`.
   - `android` and `flatpak`, after their checkout: write the version with
     `version=$(.github/scripts/version.sh name)` and then `echo "$version" | tee VERSION`,
     so that a failure ends the step. The tag's name reaches the script only through
     GitHub's own `GITHUB_REF_NAME`.
   - `android`, after `cargo xtask android`: compare what `aapt2 dump badging` (of the
     newest build-tools under `$ANDROID_HOME`, found as `sign-apk.sh` finds `apksigner`)
     says of the release APK with `VERSION` and `version.sh code`.
   - `flatpak`, in the step that checks the build: compare `hoard-server --version` with
     `VERSION`.
   - `check` is not given a version: nothing it makes is shipped.
7. **Documents.** `tooling.md`: a section "The version a build shows" under CI, the job
   table's rows, the layout table, the path filters, and in "Signing the Android release"
   the tag's shape and the two commands' `v<X.Y.Z>`. `android.md`: where `versionName` and
   `versionCode` come from, in "Building the core in" or beside it. `server.md`: what
   `server_version` is. `gnome.md`: one line where it speaks of installing and updating.

Local runs: one build at a time, each under `timeout`; no workspace-wide command.

## Decisions made here

By the owner, 2026-12-25, recorded in
[decision 0103](../decisions/0103-the-version-shown-comes-from-the-release-tag.md):

- An untagged CI build shows `dev-<commit>`; a local build shows `dev`.
- `versionCode` is made from the version: major × 1,000,000 + minor × 1,000 + patch.
- Only `vX.Y.Z` is a release; any other tag beginning with `v` fails CI.
- The work is a track of its own in M2.

## State

Approved by the owner, 2026-12-25. Plan steps 1 to 7 built; the merged release manifest read 0.2.0 and 2000 locally. CI not yet run.

## Next step

Push and read CI: the `changes`, `android` and `flatpak` jobs show the remaining checks.
