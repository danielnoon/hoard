# 0103: The version Hoard shows comes from its release tag

- Date: 2026-12-25
- Status: Accepted; what it says of a mistyped tag and of a tag on an old tip is superseded by 0107

## Context

The first release, `v0.1.0`, showed 0.0.0 in both apps' About, and its APK has the
`versionCode` 1. Every build had the same numbers, written in the source. Android refuses to
install a lower `versionCode` over a higher one and cannot tell two builds of the same one
apart. The signing and publishing workflows handle a finished build as data
([decision 0102](0102-ci-signs-the-android-release-on-a-tag.md)), so the number has to be in
the build that CI makes of the tag.

## Decision

Each choice below is the owner's, 2026-12-25.

- **The tag is the version.** CI's build of a tag `vX.Y.Z` shows `X.Y.Z`: no commit raises a
  number in the source first.
- **Only `vX.Y.Z` is a release**: three plain numbers, minor and patch up to 999. Any other
  tag beginning with `v` fails CI, so nothing of it is signed or published. Over admitting
  pre-releases, which need room in the `versionCode` and would also go out on the Flatpak's
  `stable` branch.
- **Any other build says it is not a release**: `dev-` and the commit from CI, `dev` from a
  computer. Over a plain `dev` everywhere, which cannot tell two builds of `main` apart, and
  over the last release's number with the commit, which looks like a release.
- **Android's `versionCode` is made from the version**: major × 1,000,000 + minor × 1,000 +
  patch, and 1 for a build that is not a release. Over CI's run number, which says nothing
  about the version and starts again if the workflow is replaced.

## Consequences

- `v0.1.0` keeps showing 0.0.0. The next tag is the first with a right number, and its
  `versionCode` is above the 1 of the installed copy.
- `v0.0.0` and `v0.0.1` are refused, because their code would not be above 1.
- A tag on a tip of `main` from before this change runs that commit's workflow, which checks
  no version, so it would still ship 0.0.0. Releases are tagged on newer commits.
- A release cannot go back: a phone refuses a tag lower than the one it has.
- A mistyped tag is found by CI failing, after it was pushed. It is deleted and pushed again
  under a right name.
