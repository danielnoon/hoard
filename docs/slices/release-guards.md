# Slice: release-guards

- Track: `backlog-tooling`, milestone M3
- Design areas: [tooling.md](../design/tooling.md) ("The version a build shows", "The
  Flatpak remote", "Signing the Android release", "Dependabot", "The repository"),
  [gnome.md](../design/gnome.md) (packaging)
- Issues taken: #361. #366 is named by the roadmap line and was closed on 2026-12-26, when
  Dependabot had run; only its documentation is left (step 6)
- Model: large. The hardest decision is where each refusal stands relative to the signing
  keys: a check that is placed after a key, passes when it cannot read its input, or runs
  code of the build looks right and guards nothing.

## Goal

A tag whose build does not carry the tag's version is refused by the signing and the
publishing workflow before either reads its key.

## Acceptance checks

Before the merge:

- [ ] `release-guard.sh apk 0.1.0 <APK of run 51752133767>` fails and names 0.0.0 and 1;
      `release-guard.sh apk 0.2.0 <APK of run 52249426089>` passes. These are the real
      unsigned APKs of `v0.1.0` and `v0.2.0`.
- [ ] `release-guard.sh flatpak 0.1.0 <import of run 51752133767's bundle>` fails.
- [ ] CI on the pull request's head runs the same script on the APK and the bundle it just
      built: each passes with the run's version and is refused with another.
- [ ] CI tests that `release-guard.sh tip` accepts a past tip and refuses a merged branch's
      commit, a commit `main` does not hold, and an empty commit.
- [ ] In `sign-android.yml` the tag, tip and APK checks all stand before the step `Sign`;
      in `publish-flatpak.yml` the tag, tip and bundle checks all stand before `Import the
      signing key`. No step of either is `continue-on-error`. (Reading the files.)
- [ ] Neither workflow gains a trigger, a permission, a secret, an action or an environment
      (`git diff origin/main -- .github/workflows`).
- [ ] `tooling.md` no longer says that nothing enforces the version on an old tag.

After the merge, since both workflows run only from `main`'s copy. #361 stays open until
these are seen; the pull request lists them under "Not verified":

- [ ] Rerunning `v0.1.0`'s CI run makes `sign-android` and `publish-flatpak` fail at the
      version check, with the key's step skipped.
- [ ] `v0.0.2`, pushed by the owner on c10817b8, a tag on a commit that was never a tip of `main` is refused with the
      key's step skipped.

## Out of scope

- Refusing a tag lower than the last release's: a phone refuses such an APK itself, and
  `stable` takes only a newer commit.
- A version check on what `main` publishes to the branch `main`: it is no release.
- A check of the bundle in the `attach` job. It runs only after the APK passed, and both
  come from one CI run, whose workflow checks both versions if it checks one.
- Checks in a job of their own without the key. Today's pattern is kept: data is read in the
  signing job, before the step given the key.
- Moving the scheduled merge's limits out of its prompt.
- Changing repository settings from a session: the owner does it (step 7).

## Plan

Facts the plan rests on, read on 2026-12-28:

- `v0.1.0` (4a3ddd1f) is a past tip of `main` without `version.sh`. Its APK says 0.0.0 with
  `versionCode` 1; `v0.2.0`'s says 0.2.0 with 2000 (`aapt2 dump badging` on both).
- Three past tips have the tag trigger and no version check: 5abb06df, c4ec87f4 and
  4a3ddd1f.
- The runs' artifacts expire on 2027-03-25 (`v0.1.0`). GitHub reruns a run for 30 days, so
  `v0.1.0`'s until 2027-01-24.

1. **The Flatpak carries its version as data** (the owner's choice).
   `flatpak/dev.beaw.Hoard.yml`: add `install -Dm644 VERSION /app/share/hoard/VERSION`, the
   file the crates compile in. The publishing job can then read it without running the
   build.
2. **`.github/scripts/release-guard.sh`**, new, in the style of `version.sh`
   (`set -euo pipefail`, `::error::` on standard error, usage in its head):
   - `tip <sha> <main>`: fails unless `<sha>` is among
     `git rev-list --first-parent <main>`. Moves the step both workflows hold today.
   - `apk <version> <apk>`: fails unless `aapt2 dump badging` gives exactly `<version>` and
     `version.sh code <version>`. Moves the parsing out of `ci.yml`'s "Check the release
     APK's version"; the newest released build-tools, as `sign-apk.sh` picks them.
   - `flatpak <version> <build>`: fails unless `ostree cat` of
     `app/dev.beaw.Hoard/x86_64/master` gives `<version>` in `/files/share/hoard/VERSION`.
     `<build>` is what `flatpak-remote.sh import` makes.
   - An input that is missing, empty or unreadable is a refusal, never a pass.
3. **`.github/scripts/test-release-guard.sh`**, new, written first:
   - `tip`: a repository made in a temporary folder with a merged branch.
   - `apk <version> <apk>` and `flatpak <version> <bundle>`: passes with the version,
     refuses `999.999.999`, and refuses a file that is not an APK, or a build without the
     version file.
4. **`.github/workflows/ci.yml`**: the `changes` job runs the `tip` test beside
   `test-version.sh`; the `android` job runs the `apk` test in place of its inline version
   check; the `flatpak-remote` job runs the `flatpak` test, with the version from
   `version.sh name`. The `flatpak` job's check of `hoard-server --version` stays: it ties
   the file to the program.
5. **The two workflows**, using `main`'s copy of the scripts, which both check out:
   - The tag's version, in each, before anything is downloaded:
     `version=$(GITHUB_REF_TYPE=tag GITHUB_REF_NAME="$TAG" .github/scripts/version.sh name)`,
     put in `GITHUB_OUTPUT`. The two variables are set on the command: a workflow's `env:`
     cannot override GitHub's own. The tag still reaches the shell through `env:` alone.
   - `sign-android.yml`: this replaces the job `sign`'s name pattern; `tip` replaces the
     inline check; `apk` runs after "Fetch the unsigned APK" and before "Sign". The job
     `attach` keeps its own pattern, since it checks nothing out.
   - `publish-flatpak.yml`: `tip` replaces the inline check; "Decide which branch this
     publishes" takes the version for anything but `main`, in place of its name pattern, and
     keeps the check that the tag is still at the commit; `flatpak` runs after "Import the
     bundle", for `stable` only, before "Import the signing key".
6. **Documentation**, `docs/design/tooling.md`:
   - The version: the Flatpak's file, the script, what each workflow refuses. Remove the
     warning that an older tag would ship 0.0.0. A rerun of `v0.2.0` is refused for `stable`
     too, because its bundle has no version file; it is already published.
   - "The release's files": seen with `v0.2.0` on 2026-12-28 (run 52251446193 attached all
     three files).
   - "Dependabot": it ran on 2026-12-26 and opened #368 to #373; #373 brought the Gradle
     wrapper's new checksum. Remove "Not yet seen working" there.
   - "The repository" is already written, with the owner's steps. Leave it.
   - `docs/design/gnome.md`, packaging: the version file, if it lists the build's contents.
7. **Not the implementer's**: the owner's settings (`tooling.md`, "The owner's steps for the
   repository's rules") and decision 0107 are written. The owner sets them after the merge,
   the tag rule last, after `v0.0.2` has been deleted; the orchestrator confirms each by a
   read-only `gh api` call.

Parallel tracks: `gnome-publishing` also changes the Flatpak manifest; whichever merges
second merges `main` in.

## Decisions made here

The owner's, 2026-12-28:

- The Flatpak carries a version file, read as data; an old build without it is refused.
  Written into `tooling.md` by step 6.
- `main`'s protection binds administrators; neither environment lets an administrator bypass
  its rules; signing waits for no approval; `v*` tags can be neither moved nor deleted.
  Written into `tooling.md`, "The repository", and decision 0107.
- After the merge the owner pushes the throwaway tag `v0.0.2` on c10817b8, and deletes it
  before the tag rule goes in. No GitHub release is made for it.

Found while planning, 2026-12-28, beyond what the issues say:

- `main`'s protection has `enforce_admins: false`, so the owner's login can push to
  `main` with no pull request and no CI. No sign it was used.
- The `gh` login on the owner's machine has `repo` and `workflow` scopes, so a session
  there has that reach, and could lift a rule first.
- The scheduled Dependabot merge is held back by its prompt alone, as far as the
  documents say; what its cloud access allows was not seen.
- In order: both environments admit only `main`; no repository-level Actions secrets,
  deploy keys or self-hosted runners; one collaborator.
- `v0.2.0` got all three release files on 2026-12-28, so `tooling.md`'s "Not yet seen
  working" for the `attach` job is out of date.
- `gnome-publishing` may also change the Flatpak manifest.

## State

Implemented on 2026-12-28, steps 1 to 6; not yet run in CI. Shown on the implementer's
machine: the `tip` test, and the `apk` check on the real APKs of `v0.1.0` (refused, 0.0.0
and 1) and `v0.2.0` (passed). There is no `ostree` there, so the `flatpak` check ran only
against a stand-in for it, on the two real bundles (both refused, no version file) and on
made-up builds: the `flatpak-remote` job is the first to run it with the real `ostree`.

Closing (`finish-slice`), 2026-12-28:

- Step 1: the orchestrator repeated the `apk` check on both real APKs, the `tip` test, and
  `tip` on c10817b8 (refused) and 4a3ddd1f (accepted); read the order of the steps and the
  workflows' diff (no new trigger, permission, secret, action or environment; no
  `continue-on-error`). Open: the three CI steps.
- Step 2: 9e83963f is pushed; its run is not read yet.
- Steps 3 and 4: every changed file is in the plan; the design files match.
- Step 5: the review ran on 9e83963f (Fable): no way past the guards found. Its findings:
  - 1 to 5: fixed in one round, below. The fixes are not reviewed again.
  - Dropped: a quote inside `versionName` that `aapt2` might not escape (only a commit merged
    to `main` could hold one); the job `sign` not checking that the tag still names the run's
    commit (the tag rule prevents the move, and `attach` checks it).
  - To file at close-out: a refused publishing job may make the next publication wait eleven
    minutes (`unsure`); `sign-android.yml` reads and signs with the runner image's build-tools,
    not CI's pinned ones.
- For "Not verified": the `flatpak` check on `v0.1.0`'s real bundle ran only with a stand-in
  for `ostree`; both workflows run only from `main`.

## Next step

The implementer fixes the review's findings, in one commit:

1. `docs/design/tooling.md`, "The repository": the paragraph "A tag `v*` stays where it was
   pushed" states as present what holds only once the owner has done steps 2 and 3. Say so in
   the paragraph, as the sentence on `main`'s protection does for step 1.
2. `docs/design/tooling.md`, "The Flatpak remote", the owner's steps: "A rule set that keeps
   `v*` tags from being moved or deleted is theirs to add." is decided now. Point to step 3
   of "The owner's steps for the repository's rules".
3. Decision 0103 says a tag on an older tip "would still ship 0.0.0". Add to decision 0107's
   consequences that the signing and publishing workflows now refuse such a tag, with a link
   to `tooling.md`, "What a release must pass"; and widen 0103's status line, and its line in
   the index, to name both superseded consequences.
4. `docs/design/tooling.md`, "What a release must pass": the refusal holds for a signing or
   publishing run that a CI run starts. Rerunning an old run of either workflow itself uses
   that run's own copy of the workflow, without the checks, for the 30 days GitHub allows; it
   can only handle the same build again (GitHub's documented behaviour, not tried).
5. `.github/scripts/test-release-guard.sh`: no case fails when the `versionCode` comparison
   is broken. Add, with a stand-in `aapt2` in a made-up `ANDROID_HOME`, that needs no APK and
   so can run with `tip` in the `changes` job or inside the `apk` test: right name and code
   passes; right name with a wrong code, right code with a wrong name, and empty output are
   refused. Show that the test fails with the comparison of the code taken out.

Then the orchestrator pushes and reads CI's run.
