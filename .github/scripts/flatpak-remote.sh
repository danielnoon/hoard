#!/usr/bin/env bash
# Works on the site that is Hoard's Flatpak remote: a folder with an OSTree repository in
# `repo/` and `hoard.flatpakrepo` beside it. Design: docs/design/tooling.md, "The Flatpak
# remote". It never calls GitHub: .github/workflows/publish-flatpak.yml does, and
# test-flatpak-remote.sh runs every subcommand against a local web server.
#
#   restore <site> <url> <record>
#       Makes <site> from what <url> serves, and proves it is what was last published.
#       <record> is that publication's `record` output; empty means nothing was ever
#       published, and then <url> must hold nothing.
#   source <site> <branch>
#       Prints the commit of `main` the branch's build was made from, or nothing when
#       the site has no such branch.
#   import <bundle> <build>
#       Makes <build>, a repository that holds the bundle's build and nothing else. It
#       needs no key, so that the bundle is read before the key is there.
#   add <site> <url> <branch> <build> <sha>
#       Commits the build in the repository <build>, made from commit <sha>, to the
#       branch, signs the remote and writes hoard.flatpakrepo.
#   record <site>
#       Prints what the site holds: `branch=commit` pairs joined by `&`.
#
# For `restore` and `add`, GNUPGHOME names a GnuPG home that holds the signing key and no
# other secret key. When they fail they remove <site>, so there is nothing to deploy;
# `import` removes <build>.
set -euo pipefail

app=app/dev.beaw.Hoard/x86_64
# How many commits a branch keeps behind its tip.
depth=5

die() {
  echo "flatpak-remote: $*" >&2
  exit 1
}

# Sets `key` to the signing key's fingerprint and exports its public half.
find_key() {
  : "${GNUPGHOME:?names the GnuPG home that holds the signing key}"
  key=$(gpg --batch --with-colons --list-secret-keys \
    | awk -F: '$1 == "sec" { primary = 1 } $1 == "fpr" && primary { print $10; primary = 0 }')
  [[ $key =~ ^[0-9A-F]{40}$ ]] || die "GNUPGHOME must hold exactly one secret key"
  gpg --batch --export "$key" >"$work/key.gpg"
}

has_branch() {
  local refs
  refs=$(ostree refs --repo="$1/repo") || die "cannot read the refs of $1"
  grep -qxF "$app/$2" <<<"$refs"
}

# True when each branch the record names is at the recorded commit or past it.
holds_record() {
  local site=$1 record=$2 pair history
  local -a pairs
  IFS='&' read -ra pairs <<<"$record"
  for pair in "${pairs[@]}"; do
    if ! has_branch "$site" "${pair%%=*}"; then
      echo "branch ${pair%%=*} is missing" >&2
      return 1
    fi
    history=$(ostree log --repo="$site/repo" "$app/${pair%%=*}") || return 1
    if ! grep -qxF "commit ${pair#*=}" <<<"$history"; then
      echo "branch ${pair%%=*} is not at the recorded commit or past it" >&2
      return 1
    fi
  done
}

# Called as a condition, where `set -e` is off: every command is chained.
pull() {
  local site=$1 url=$2 repo=$1/repo
  rm -rf "$repo" \
    && ostree init --repo="$repo" --mode=archive \
    && ostree remote add --repo="$repo" --set=gpg-verify=true \
      --set=gpg-verify-summary=true --gpg-import="$work/key.gpg" published "$url/repo/" \
    && ostree pull --repo="$repo" --mirror --depth="$depth" published \
    && ostree remote delete --repo="$repo" published
}

restore() {
  local site=$1 url=$2 record=$3 status attempt
  local attempts=${RESTORE_ATTEMPTS:-16} wait=${RESTORE_WAIT:-60}
  [ ! -e "$site" ] || die "$site exists already"
  discard=$site
  mkdir -p "$site"
  if [ -z "$record" ]; then
    status=$(curl --silent --output /dev/null --write-out '%{http_code}' \
      "$url/repo/summary") || die "no answer from $url"
    [ "$status" = 404 ] \
      || die "no publication is recorded, but $url answers $status and not 404"
    ostree init --repo="$site/repo" --mode=archive
    echo "first publication: nothing to restore"
    return
  fi
  [[ $record =~ ^(main|stable)=[0-9a-f]{64}(&(main|stable)=[0-9a-f]{64})*$ ]] \
    || die "cannot read the record: $record"
  # Pages is served from a cache, which can hold an older publication for ten minutes.
  for ((attempt = 1; ; attempt++)); do
    if pull "$site" "$url" && holds_record "$site" "$record"; then
      echo "restored $record"
      return
    fi
    [ "$attempt" -lt "$attempts" ] \
      || die "$url does not serve what was last published ($record)"
    echo "attempt $attempt of $attempts did not restore the remote; trying again in ${wait}s"
    sleep "$wait"
  done
}

source_commit() {
  local site=$1 branch=$2 shown subject
  has_branch "$site" "$branch" || return 0
  shown=$(ostree show --repo="$site/repo" "$app/$branch")
  # The message is indented by four spaces, and its first line is the subject.
  subject=$(awk '/^    / { print substr($0, 5); exit }' <<<"$shown")
  [[ $subject =~ ^[0-9a-f]{40}$ ]] || die "branch $branch does not name its source"
  echo "$subject"
}

import() {
  local bundle=$1 build=$2 refs
  [ ! -e "$build" ] || die "$build exists already"
  discard=$build
  ostree init --repo="$build" --mode=archive
  flatpak build-import-bundle --no-update-summary "$build" "$bundle"
  refs=$(ostree refs --repo="$build")
  [ "$refs" = "$app/master" ] || die "the bundle holds $refs, not $app/master"
}

add() {
  local site=$1 url=$2 branch=$3 build=$4 sha=$5 public
  [ -d "$site/repo" ] || die "$site holds no repository"
  discard=$site
  [[ $branch =~ ^(main|stable)$ ]] || die "no such branch: $branch"
  [[ $sha =~ ^[0-9a-f]{40}$ ]] || die "not a commit: $sha"

  # --force: a build whose content did not change still gets a commit, which names its
  # source.
  flatpak build-commit-from --src-repo="$build" --src-ref="$app/master" --untrusted --force \
    --no-update-summary --subject="$sha" --timestamp=NOW \
    --gpg-sign="$key" --gpg-homedir="$GNUPGHOME" "$site/repo" "$app/$branch"
  flatpak build-update-repo --title=Hoard --prune --prune-depth="$depth" \
    --gpg-sign="$key" --gpg-homedir="$GNUPGHOME" "$site/repo"

  public=$(base64 -w0 "$work/key.gpg")
  cat >"$site/hoard.flatpakrepo" <<REPO
[Flatpak Repo]
Version=1
Title=Hoard
Url=$url/repo/
Homepage=https://github.com/danielnoon/hoard
Comment=Development builds of Hoard
Description=A developer's own builds, published as they are made and with no promise that they work.
GPGKey=$public
REPO
}

record() {
  local site=$1 branch commit held=
  for branch in main stable; do
    if has_branch "$site" "$branch"; then
      commit=$(ostree rev-parse --repo="$site/repo" "$app/$branch")
      held+="${held:+&}$branch=$commit"
    fi
  done
  [ -n "$held" ] || die "$site holds no branch"
  echo "$held"
}

# The folder to remove unless the command succeeds.
discard=
work=$(mktemp -d)
cleanup() {
  local status=$?
  rm -rf "$work"
  if [ "$status" -ne 0 ] && [ -n "$discard" ]; then rm -rf "$discard"; fi
}
trap cleanup EXIT

case "${1:-} $#" in
  "restore 4" | "source 3" | "import 3" | "add 6" | "record 2") ;;
  *) die "usage: restore <site> <url> <record> | source <site> <branch> | import <bundle> <build> | add <site> <url> <branch> <build> <sha> | record <site>" ;;
esac

command=$1
shift
case "$command" in
  source) source_commit "$@" ;;
  import | record) "$command" "$@" ;;
  restore | add)
    find_key
    "$command" "$@"
    ;;
esac
