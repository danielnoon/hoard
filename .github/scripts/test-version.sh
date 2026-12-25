#!/usr/bin/env bash
# Tests version.sh: the version each ref gives, the tags it refuses, and the versionCode of
# each version.
#
#   .github/scripts/test-version.sh
set -euo pipefail

version=$(dirname "$0")/version.sh
commit=4a3ddd1f0123456789abcdef0123456789abcdef
errors=$(mktemp)
trap 'rm -f "$errors"' EXIT

fail() {
  echo "FAILED: $1"
  exit 1
}

# name <ref type> <ref name> [commit]
name() {
  GITHUB_REF_TYPE=$1 GITHUB_REF_NAME=$2 COMMIT=${3-$commit} "$version" name
}

# gives <expected> <what> <command>...: the command prints exactly <expected>.
gives() {
  local expected=$1 what=$2 out
  shift 2
  out=$("$@") || fail "$what: failed"
  [ "$out" = "$expected" ] || fail "$what: '$out', not '$expected'"
  echo "ok: $what gives $expected"
}

# refuses <what> <command>...: the command fails, says why on standard error, and prints
# nothing on standard output.
refuses() {
  local what=$1 out
  shift
  if out=$("$@" 2>"$errors"); then
    fail "$what: accepted, as '$out'"
  fi
  [ -z "$out" ] || fail "$what: refused, but printed '$out'"
  grep -q '^::error::' "$errors" || fail "$what: no ::error:: line"
  echo "ok: refused $what"
}

# What a build on a computer shows. CI's builds write over it, so nothing else would tell.
gives dev "the committed VERSION" git show HEAD:VERSION

for tag in v0.1.1 v0.2.0 v1.0.0 v999.999.999; do
  gives "${tag#v}" "the tag $tag" name tag "$tag"
done
for tag in v0.2 v1.2.3.4 v01.2.3 v0.2.0-beta.1 v0.1000.0 v0.0.0 v0.0.1 v 0.2.0 \
  'v1.2.3;id' v1.2.3/x 'v 1.2.3'; do
  refuses "the tag '$tag'" name tag "$tag"
done

gives dev-4a3ddd1f "a branch named v1.2.3" name branch v1.2.3
gives dev-4a3ddd1f "a pull request" name branch 12/merge
refuses "an empty commit" name branch main ''
refuses "a short commit" name branch main 4a3ddd1f

# code <version> <expected>
code() {
  gives "$2" "the code of $1" "$version" code "$1"
}
code 0.1.0 1000
code 0.1.1 1001
code 0.2.0 2000
code 1.0.0 1000000
code 999.999.999 999999999
code dev 1
code dev-4a3ddd1f 1
for bad in '' v1.0.0 1.0 01.0.0 dev-4a3ddd1 dev-4A3DDD1F developer; do
  refuses "the code of '$bad'" "$version" code "$bad"
done

last=0
for release in 0.1.0 0.1.1 0.1.999 0.2.0 0.999.999 1.0.0; do
  next=$("$version" code "$release")
  [ "$next" -gt "$last" ] || fail "the code of $release, $next, is not above $last"
  last=$next
done
echo "ok: codes rise with the version"
