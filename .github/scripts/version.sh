#!/usr/bin/env bash
# The version a build shows, and Android's versionCode for it.
# Design: docs/design/tooling.md, "The version a build shows".
#
#   version.sh name             the version of this CI run's ref
#   version.sh code <version>   the versionCode of a version
#
# `name` reads GITHUB_REF_TYPE, GITHUB_REF_NAME and COMMIT, a full commit hash. A tag
# vX.Y.Z gives X.Y.Z and any other tag is refused; any other ref gives dev-<commit>.
# `code` gives X.Y.Z the number X * 1000000 + Y * 1000 + Z, and dev or dev-<commit> 1.
#
# test-version.sh tests it.
set -euo pipefail
export LC_ALL=C

number='(0|[1-9][0-9]{0,2})'
release="^$number\.$number\.$number\$"

refuse() {
  echo "::error::$1" >&2
  exit 1
}

code() {
  if [[ $1 =~ $release ]]; then
    echo $((BASH_REMATCH[1] * 1000000 + BASH_REMATCH[2] * 1000 + BASH_REMATCH[3]))
  elif [[ $1 =~ ^dev(-[0-9a-f]{8})?$ ]]; then
    echo 1
  else
    refuse "'$1' is not a version"
  fi
}

name() {
  if [ "${GITHUB_REF_TYPE:-}" = tag ]; then
    local tag=${GITHUB_REF_NAME:-}
    # Above 1, the code of every build that is not a release.
    if [[ $tag != v* ]] || ! [[ ${tag#v} =~ $release ]] || [ "$(code "${tag#v}")" -le 1 ]; then
      refuse "the tag '$tag' is not a release: vX.Y.Z, each number 0 to 999, from v0.0.2"
    fi
    echo "${tag#v}"
  else
    [[ ${COMMIT:-} =~ ^[0-9a-f]{40}$ ]] || refuse "COMMIT is not a full commit hash"
    echo "dev-${COMMIT:0:8}"
  fi
}

case "${1:-}" in
  name) name ;;
  code) code "${2:-}" ;;
  *) refuse "usage: version.sh name | code <version>" ;;
esac
