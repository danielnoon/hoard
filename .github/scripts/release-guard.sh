#!/usr/bin/env bash
# The checks a tag's build passes before a workflow reads a signing key. Each reads its
# input as data and runs none of it. What is missing, empty or unreadable is refused.
# Design: docs/design/tooling.md, "What a release must pass".
#
#   release-guard.sh tip <sha> <main>
#       <sha>, a full commit hash, is or was the tip of main. <main> is main's tip now,
#       and the repository in the current folder holds its whole history.
#   release-guard.sh apk <version> <apk>
#       The APK's versionName is <version>, and its versionCode that version's. Needs
#       ANDROID_HOME, the Android SDK, whose newest released build-tools read it.
#   release-guard.sh flatpak <version> <build>
#       The version file in the Flatpak says <version>. <build> is the repository that
#       `flatpak-remote.sh import` makes. Needs ostree.
#
# <version> is what version.sh gives. test-release-guard.sh tests it.
set -euo pipefail
export LC_ALL=C

version_script=$(dirname "$0")/version.sh

refuse() {
  echo "::error::$1" >&2
  exit 1
}

# Pull requests merge by merge commit, so main's own past tips are its first parents. A
# commit of a merged branch is behind main too, but main never was it, and it may hold
# what the branch took back before it merged.
tip() {
  local sha=$1 main=$2 tips
  [[ $sha =~ ^[0-9a-f]{40}$ ]] || refuse "${sha@Q} is not a full commit hash"
  tips=$(git rev-list --first-parent "$main" --) || refuse "cannot read main's history"
  grep -qxF "$sha" <<<"$tips" || refuse "$sha was never a tip of main"
  echo "$sha is or was a tip of main"
}

apk() {
  local version=$1 apk=$2 code tools badging found
  code=$("$version_script" code "$version")
  # Only versions of digits and dots: a preview (38.0.0-rc1) would sort as the newest.
  tools=$(find "${ANDROID_HOME:?}/build-tools" -mindepth 1 -maxdepth 1 -printf '%f\n' \
    | grep -xE '[0-9.]+' | sort -V | tail -n 1) || refuse "no Android build-tools found"
  badging=$("$ANDROID_HOME/build-tools/$tools/aapt2" dump badging "$apk") \
    || refuse "cannot read the APK"
  found=$(sed -n "s/^package: name='[^']*' versionCode='\([^']*\)' versionName='\([^']*\)'.*/\2 \1/p" \
    <<<"$badging")
  [ "$found" = "$version $code" ] \
    || refuse "the APK's versionName and versionCode are ${found@Q}, not '$version $code'"
  echo "the APK carries $version, versionCode $code"
}

flatpak() {
  local version=$1 build=$2 found
  # Refuses what is not a version, an empty one above all.
  "$version_script" code "$version" >/dev/null
  found=$(ostree cat --repo="$build" app/dev.beaw.Hoard/x86_64/master \
    /files/share/hoard/VERSION) || refuse "the Flatpak has no version file that can be read"
  [ "$found" = "$version" ] || refuse "the Flatpak's version is ${found@Q}, not '$version'"
  echo "the Flatpak carries $version"
}

case "${1:-} $#" in
  "tip 3" | "apk 3" | "flatpak 3") "$@" ;;
  *) refuse "usage: release-guard.sh tip <sha> <main> | apk <version> <apk> | flatpak <version> <build>" ;;
esac
