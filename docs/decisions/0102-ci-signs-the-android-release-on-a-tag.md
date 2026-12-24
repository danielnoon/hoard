# 0102: CI signs the Android release when a tag is pushed, and it ships for arm64-v8a

- Date: 2026-12-24
- Status: Accepted

## Context

The Android app had only been built debuggable or signed with a computer's debug key.
A release needs a key that never changes: Android installs an update only when it is
signed as the installed copy was, and a self-held key that is lost cannot be replaced
for the copies already installed. The Flatpak's key was settled the same day
([decision 0099](0099-ci-publishes-the-flatpak-to-a-signed-remote.md)).

Read on 2026-12-24: a secret of a GitHub environment reaches only a job that names the
environment, on a ref its rules admit; a `workflow_run` workflow runs from the default
branch's copy of its file; F-Droid signs with a key of its own unless the build is
reproducible; Google Play accepts an existing app signing key; Pixel phones from the
Pixel 7 run only 64-bit apps, and some Chromebooks run no `arm64-v8a` app.

## Decision

Every choice below is the owner's, 2026-12-24.

- **CI signs the release APK**, over the owner signing by hand with `apksigner` and over
  Gradle signing on the owner's computer.
- **A pushed tag `v*` asks for it**, the same tag that republishes the Flatpak's
  `stable` branch, over a workflow started by hand and over every push to `main`.
- **Signing is a workflow of its own, always run from `main`'s copy**, as the Flatpak's
  publishing is. It takes the unsigned APK that CI's run of the tag built, signs it, and
  leaves the signed APK as a run artifact. It signs a tag's build only when the tagged
  commit is, or once was, the tip of `main`: a commit inside a merged branch is not enough,
  since pull requests merge by merge commit and such a commit can hold what no review saw. The job that holds the key runs no code from the build.
- **The key is a secret of a GitHub environment that admits only `main`.** The owner
  makes it and keeps a copy offline; no session makes it or is given its private half.
- **The release ships for `arm64-v8a` alone**, over adding `x86_64` and over adding
  32-bit ARM as well. The emulator's ABI stays a build option.

## Consequences

- The signing workflow cannot run before it is on `main`, so the pull request that adds
  it shows the minified build on the phone signed with the debug key, and the first
  signed APK is seen after the merge.
- A copy signed with the debug key and a release cannot replace each other: the app is
  removed first, and its pairings with it.
- The key is in GitHub's hands as well as the owner's, and behind `main`'s protection, no
  further: whoever can merge a changed signing workflow can read it.
- A run artifact needs a GitHub login and expires. An update channel for the phone is not
  decided.
- 32-bit phones and the Chromebooks that run no `arm64-v8a` app cannot install Hoard.
