#!/usr/bin/env bash
# Tests release-guard.sh: each check passes what it should, and refuses the rest.
#
#   test-release-guard.sh tip                         on a repository made here
#   test-release-guard.sh apk <version> <apk>         on an APK that carries the version
#   test-release-guard.sh flatpak <version> <bundle>  on a bundle that carries the version
#
# `tip` needs git, `apk` what release-guard.sh needs, and `flatpak` needs flatpak and
# ostree. It installs nothing.
set -euo pipefail

scripts=$(dirname "$(realpath "$0")")
guard=$scripts/release-guard.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The highest release, which no build under test is.
other=999.999.999

fail() {
  echo "FAILED: $1"
  exit 1
}

# passes <what> <argument>...
passes() {
  local what=$1
  shift
  "$guard" "$@" || fail "$what: refused"
  echo "ok: passed $what"
}

# refuses <what> <argument>...: the script fails, and says why on standard error.
refuses() {
  local what=$1
  shift
  if "$guard" "$@" 2>"$work/errors"; then
    fail "$what: passed"
  fi
  grep '^::error::' "$work/errors" | sed 's/^::error::/  /' || fail "$what: no ::error:: line"
  echo "ok: refused $what"
}

# Makes an empty commit on the branch checked out, and prints its hash.
commit() {
  git commit --quiet --allow-empty -m "$1"
  git rev-parse HEAD
}

# main is first - second - merge - last. `merged` left it at second and came back by the
# merge; `apart` left it at last and never did.
test_tip() {
  local first second merged merge last apart
  export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
  export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@localhost
  export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@localhost
  git init --quiet --initial-branch=main "$work/repo"
  cd "$work/repo"
  first=$(commit first)
  second=$(commit second)
  git switch --quiet -c merged
  merged=$(commit merged)
  git switch --quiet main
  git merge --quiet --no-ff -m merge merged
  merge=$(git rev-parse HEAD)
  last=$(commit last)
  git switch --quiet -c apart
  apart=$(commit apart)

  passes "main's tip" tip "$last" "$last"
  passes "a past tip, a merge" tip "$merge" "$last"
  passes "a past tip" tip "$second" "$last"
  passes "main's first commit" tip "$first" "$last"
  refuses "a merged branch's commit" tip "$merged" "$last"
  refuses "a commit main does not hold" tip "$apart" "$last"
  refuses "a tip main had not reached" tip "$last" "$merge"
  refuses "a commit nobody holds" tip "$(printf '%040x' 1)" "$last"
  refuses "an empty commit" tip '' "$last"
  refuses "a short commit" tip "${second:0:8}" "$last"
  refuses "a name in the commit's place" tip main "$last"
  refuses "an empty main" tip "$last" ''
  refuses "a main that is not there" tip "$last" "$(printf '%040x' 1)"
  refuses "no main" tip "$last"
}

# says <versionCode> <versionName>: makes a file that the stand-in aapt2 of test_apk prints.
says() {
  echo "package: name='dev.beaw.Hoard' versionCode='$1' versionName='$2' compileSdkVersion='37'" \
    >"$work/badging"
}

test_apk() {
  local version=$1 apk=$2
  passes "the APK of $version" apk "$version" "$apk"
  refuses "the APK as $other" apk "$other" "$apk"
  refuses "an empty version" apk '' "$apk"
  echo "not an APK" >"$work/text.apk"
  refuses "a file that is not an APK" apk "$version" "$work/text.apk"
  refuses "an APK that is not there" apk "$version" "$work/none.apk"

  # Each of the two numbers wrong alone, which no real APK is: a stand-in for aapt2 prints
  # the file it is given as the APK.
  export ANDROID_HOME=$work/sdk
  mkdir -p "$ANDROID_HOME/build-tools/1.0.0"
  printf '#!/bin/sh\ncat "$3"\n' >"$ANDROID_HOME/build-tools/1.0.0/aapt2"
  chmod +x "$ANDROID_HOME/build-tools/1.0.0/aapt2"
  says 1002003 1.2.3
  passes "the right name and code" apk 1.2.3 "$work/badging"
  says 1 1.2.3
  refuses "the right name with a wrong code" apk 1.2.3 "$work/badging"
  says 1002003 0.0.0
  refuses "the right code with a wrong name" apk 1.2.3 "$work/badging"
  : >"$work/badging"
  refuses "an APK of which aapt2 says nothing" apk 1.2.3 "$work/badging"
}

# Makes a build of Hoard, as `flatpak-remote.sh import` leaves one, from the files put
# into $work/<name>/files.
export_build() {
  local dir=$work/$1
  mkdir -p "$dir/files/bin" "$dir/export"
  printf '[Application]\nname=dev.beaw.Hoard\nruntime=org.gnome.Platform/x86_64/51\nsdk=org.gnome.Sdk/x86_64/51\n' \
    >"$dir/metadata"
  flatpak build-export "$dir/repo" "$dir" master
}

test_flatpak() {
  local version=$1 bundle=$2 name
  "$scripts/flatpak-remote.sh" import "$bundle" "$work/build"
  passes "the Flatpak of $version" flatpak "$version" "$work/build"
  refuses "the Flatpak as $other" flatpak "$other" "$work/build"
  refuses "an empty version" flatpak '' "$work/build"

  # The same made-up build three times, so that only its version file can be the reason.
  mkdir -p "$work"/{with,empty}/files/share/hoard
  echo "$version" >"$work/with/files/share/hoard/VERSION"
  : >"$work/empty/files/share/hoard/VERSION"
  for name in with empty without; do export_build "$name"; done
  passes "a made-up build with the version file" flatpak "$version" "$work/with/repo"
  refuses "a build whose version file is empty" flatpak "$version" "$work/empty/repo"
  refuses "a build without the version file" flatpak "$version" "$work/without/repo"
  refuses "a build that is not there" flatpak "$version" "$work/none"
}

case "${1:-} $#" in
  "tip 1") test_tip ;;
  "apk 3") test_apk "$2" "$(realpath "$3")" ;;
  "flatpak 3") test_flatpak "$2" "$(realpath "$3")" ;;
  *) fail "usage: test-release-guard.sh tip | apk <version> <apk> | flatpak <version> <bundle>" ;;
esac
