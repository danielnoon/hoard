# Slice: android-release-signing

- Track: android-release, milestone M2
- Design areas: [android.md](../design/android.md) (Building the core in, Open),
  [tooling.md](../design/tooling.md) (CI)
- Issues taken: none
- Model: large. The hardest decision is that nothing but the merged workflow can reach the
  signing key, which is a security check.

## Goal

A tag `v*` pushed on a commit that is or was `main`'s tip leaves, as a run artifact, the release APK that
CI's run of that tag built, signed with the owner's release key.

## Acceptance checks

- [ ] `ci.yml` also runs on a push of a tag `v*`, every job of it, and a tag's run and the
  run of the commit it names do not cancel each other.
- [ ] CI's `android` job uploads the unsigned release APK and its `mapping.txt` as one run
  artifact, seen on the pull request's run.
- [ ] CI's `android` job signs the APK it built with a throwaway key by the same script the
  signing workflow runs, and the signed APK still passes the 16 KB check. The script fails,
  leaving no signed APK, when the certificate is not the expected one.
- [ ] `sign-android.yml` starts only from a finished run of `ci.yml` in this repository that
  passed, was of a push, and was of a ref whose name starts with `v`; it checks that the
  commit is or was `main`'s tip before any step is given the key.
- [ ] The key's secrets are given to one step, in a job that names the environment
  `android-release` and checks out `main`'s copy alone; that job's token can read the
  repository and its runs, and write nothing.
- [ ] The key's file is removed before the APK is uploaded, whether signing passed or not.
- [ ] The workflow holds the SHA-256 fingerprint of the certificate of the owner's key.
- [ ] tooling.md gives the owner's steps, and the owner has made the key and the
  environment by them: the environment's rule admits only `main`, and it holds both
  secrets, seen by name with `gh`.

After the merge, so listed as not verified in the pull request, with an issue that stays
open until each is seen: a tag's run signs; a tag on a commit that never was `main`'s tip signs
nothing; the signed APK runs on the owner's phone.

## Out of scope

- A GitHub Release, a download page, or an update channel for the phone.
- `versionCode` and `versionName` (issue #353).
- What a tag does for the Flatpak: `flatpak-stable`, in the track `flatpak-channel`, which
  finds the tag trigger here. Its workflow answers to `main` alone and ignores a tag's run.

## Plan

The pattern is `.github/workflows/publish-flatpak.yml` on `origin/track/flatpak-channel`,
and "The Flatpak remote" in that branch's tooling.md, as far as this slice needs it. Read
them with `git show`; do not merge that branch.

1. **`.github/workflows/ci.yml`**: `push` gains `tags: ['v*']`. The concurrency group of a
   push becomes the ref and the commit; a pull request's stays its number. Correct the
   comments at the head. The `android` job, after `cargo xtask android`: test the signing
   (step 3), then upload `app-release-unsigned.apk` and the release `mapping.txt` as the
   artifact `hoard-android-unsigned`, with the `actions/upload-artifact` already pinned
   there.
2. **`.github/scripts/sign-apk.sh <unsigned> <signed>`**, with the environment `KEYSTORE`
   (a PKCS #12 file), `KEYSTORE_PASSWORD` and `CERTIFICATE_SHA256`. It signs with the
   newest `apksigner` under `$ANDROID_HOME/build-tools`, the password given as
   `--ks-pass env:KEYSTORE_PASSWORD` so that no command line holds it, then verifies the
   result and compares its one signer's certificate with `CERTIFICATE_SHA256`. Any failure
   removes `<signed>`. It never prints the password and never calls GitHub.
3. **`.github/scripts/test-sign-apk.sh <unsigned>`**: makes a throwaway key with `keytool` in
   a temporary folder it removes, signs, runs `cargo xtask android --apk` on the result, and
   checks that a wrong fingerprint and a wrong password each fail and leave no APK.
4. **`.github/workflows/sign-android.yml`**: `workflow_run` of `ci`, completed;
   `permissions: {}` at the top. One job, with the conditions above, on `ubuntu-latest`,
   `environment: android-release`, `permissions` `actions: read` and `contents: read`.
   Steps: check out `main` at `github.sha`, with its history and without credentials; go on
   only when the run's commit is among the first parents of `github.sha`, so was itself a tip
   of `main`;
   fetch the artifact with `gh run download`; write the key's file, mode 600, under
   `$RUNNER_TEMP` and run the script, the only step given the secrets `ANDROID_KEYSTORE`
   (the PKCS #12 file in Base64) and `ANDROID_KEYSTORE_PASSWORD`; remove the key's file,
   always; upload the signed APK as `hoard-<tag>-arm64-v8a.apk` with `mapping.txt` beside
   it. The tag's name reaches a shell only through the environment, and everything in the
   event that others can choose is treated as data.
5. **The fingerprint**: the implementer leaves `CERTIFICATE_SHA256` in the workflow as 64
   zeros, with which nothing can be signed. The orchestrator puts the owner's in.
6. **Documents**: tooling.md, a section "Signing the Android release" (what starts it, who
   can reach the key, what the artifact is, what is not seen yet, and the owner's steps
   below), its opening sentence on CI, the `android` row and Path filters; android.md
   ("Building the core in", and the Open point removed); dependencies.md, the tools the
   signing uses.

The owner's steps, for tooling.md, each a command they run in their own terminal, where no
session reads along:

- make the environment `android-release` and its rule that admits the branch `main` alone,
  with two `gh api` calls;
- make the key, outside any repository: `keytool -genkeypair` with `-storetype PKCS12`,
  `-keyalg RSA -keysize 4096 -validity 10950`, the alias `hoard` and `-dname "CN=Hoard"`;
  it asks for the password;
- read its fingerprint with `keytool -list -v`, which is public, and give that to the
  session;
- add the two secrets with `gh secret set --env android-release`, the file through
  `base64 -w0` on standard input and the password at the command's own prompt;
- keep a copy of the file and its password offline, and delete the file from the disk.

Never create, ask for or handle the owner's key, and run none of the owner's steps. The
throwaway key exists only inside the test's temporary folder.

## Decisions made here

- CI signs, on a tag `v*`, from an environment that admits only `main`; `arm64-v8a` alone
  (owner, 2026-12-24): decision 0102.
- The first signed APK is seen after the merge, with an issue kept open for it (owner,
  2026-12-24, with the split of the slice).

## State

Approved by the owner, 2026-12-24, from a summary of this plan put to them in the question;
this file was committed after the answer, because the first write of it failed.

Steps 1 to 6 are built, 2026-12-24. The signing test passes locally, and the signing
workflow's shell steps were run by hand with a throwaway key. No CI run has been seen.
`CERTIFICATE_SHA256` in `sign-android.yml` is 64 zeros.

**Review, one pass on the extra-large model, 2026-12-24**, and the orchestrator's reading of
the diff: a defect and three things to harden or correct, all done the same day and not
reviewed again. CI's `android` job passed on 7cd88115: the script's test ran there, and the
artifact is on the run.

- The signing job admits only a commit that was itself a tip of `main` (first parents), not
  every ancestor.
- No job of CI uses a cache on a tag. The review asked it of `android`; the other jobs of the
  run can reach its artifact, so they have it too.
- tooling.md says both, what keeps the secrets from the job's actions, and that a rerun signs
  again.

The fixes read by the orchestrator, and the first-parent rule run on five real commits:
right. Decision 0102 says which commits are signed.

## Next step

Orchestrator: wait for the owner's fingerprint (their steps are in tooling.md), see the
environment's rule and the two secrets by name with `gh`, put the fingerprint into
`sign-android.yml`, read CI, close.
