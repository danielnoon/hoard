#!/usr/bin/env bash
# Tests flatpak-remote.sh as the publishing workflow uses it: a web server on this machine
# stands in for GitHub Pages, and a throwaway key, made here and removed at the end, for
# the signing key. Flatpak clients with homes of their own install from the result.
#
#   .github/scripts/test-flatpak-remote.sh <bundle>
#
# <bundle> is the bundle CI's `flatpak` job built. Needs flatpak, ostree, gpg, curl and
# python3. Run it in CI or in a container: docs/design/tooling.md, "The Flatpak remote".
set -euo pipefail

bundle=$(realpath "$1")
script=$(dirname "$(realpath "$0")")/flatpak-remote.sh
app=app/dev.beaw.Hoard/x86_64
tmp=$(mktemp -d)
log=$tmp/output
export GNUPGHOME=$tmp/key
# This server has no cache in front of it.
export RESTORE_ATTEMPTS=1

cleanup() {
  local home
  for home in "$tmp"/key*; do
    [ ! -d "$home" ] || gpgconf --homedir "$home" --kill all || true
  done
  [ -z "${server:-}" ] || kill "$server" 2>/dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT

fail() {
  echo "FAILED: $*" >&2
  exit 1
}

passed() { echo "ok: $*"; }

# Runs the script, keeping all it prints for the search for key material at the end.
run() { "$script" "$@" 2>&1 | tee -a "$log"; }

make_key() {
  mkdir -m 700 "$1"
  gpg --homedir "$1" --batch --quiet --passphrase '' \
    --quick-generate-key 'Hoard test key' rsa4096 sign never
}

# A small build whose content is its number.
fixture() {
  local dir=$tmp/fixture-$1
  mkdir -p "$dir/files/bin"
  echo "$1" >"$dir/files/bin/hoard-gnome"
  printf '[Application]\nname=%s\nruntime=org.gnome.Platform/x86_64/51\nsdk=org.gnome.Sdk/x86_64/51\ncommand=hoard-gnome\n' \
    "${2:-dev.beaw.Hoard}" >"$dir/metadata"
  mkdir "$dir/export"
  flatpak build-export "$dir/repo" "$dir" master
  flatpak build-bundle "$dir/repo" "$tmp/fixture-$1.flatpak" "${2:-dev.beaw.Hoard}" master
}

# A made-up commit of `main` for the build with this number.
commit_of() { printf '%040x' "$1"; }

# Replaces what the address serves by a site, packed as actions/upload-pages-artifact
# packs it: without hidden files.
serve() {
  rm -rf "$www/hoard"
  mkdir "$www/hoard"
  tar --directory "$1" --dereference --hard-dereference --exclude='.[^/]*' -cf - . \
    | tar --directory "$www/hoard" -xf -
}

# publish <branch> <bundle> <number>: one run of the publishing workflow.
publish() {
  rm -rf "$tmp/site" "$tmp/build"
  # Without the key, as in the workflow.
  (unset GNUPGHOME && run import "$2" "$tmp/build")
  run restore "$tmp/site" "$url" "$record"
  run add "$tmp/site" "$url" "$1" "$tmp/build" "$(commit_of "$3")"
  record=$(env -u GNUPGHOME "$script" record "$tmp/site")
  serve "$tmp/site"
}

# refuses <what is wrong> <text the output must have> <record>
refuses() {
  local output
  if output=$("$script" restore "$tmp/refused" "$url" "$3" 2>&1); then
    fail "restored although $1"
  fi
  echo "$output" >>"$log"
  grep -qF -- "$2" <<<"$output" || fail "$1: refused for another reason: $output"
  [ ! -e "$tmp/refused" ] || fail "$1: left a site"
  passed "refused: $1"
}

# Pulls the remote as a stranger who has the public key, verifying summary and commits.
# Leaves the repository in $tmp/stranger.
verify() {
  rm -rf "$tmp/stranger"
  ostree init --repo="$tmp/stranger" --mode=archive
  ostree remote add --repo="$tmp/stranger" --set=gpg-verify=true \
    --set=gpg-verify-summary=true --gpg-import="$tmp/public.gpg" hoard "$url/repo/"
  ostree pull --repo="$tmp/stranger" --mirror --depth=-1 hoard
}

tip() { ostree rev-parse --repo="$tmp/stranger" "$app/$1"; }
commits() { ostree log --repo="$tmp/stranger" "$app/$1" | sed -n 's/^commit //p'; }

# The folder of the client that `client` runs as.
home=$tmp/client
client() {
  env HOME="$home" XDG_DATA_HOME="$home/data" XDG_CONFIG_HOME="$home/config" \
    XDG_CACHE_HOME="$home/cache" XDG_STATE_HOME="$home/state" \
    FLATPAK_USER_DIR="$home/flatpak" FLATPAK_SYSTEM_DIR="$home/system" \
    FLATPAK_CONFIG_DIR="$home/etc" flatpak "$@"
}
installed() { client info --user --show-commit dev.beaw.Hoard//main; }

make_key "$tmp/key"
gpg --batch --export >"$tmp/public.gpg"
mkdir -p "$tmp/client" "$tmp/www"
www=$tmp/www
# The server prints its port once it listens.
exec 3< <(exec python3 -u -m http.server --bind 127.0.0.1 --directory "$www" 0 2>/dev/null)
server=$!
read -r -t 60 line <&3 || fail "the web server did not start"
[[ $line =~ port\ ([0-9]+) ]] || fail "the web server's port is not in: $line"
url=http://127.0.0.1:${BASH_REMATCH[1]}/hoard
record=

# The first publication, of the real bundle.
publish main "$bundle" 1
[ -f "$www/hoard/hoard.flatpakrepo" ] || fail "no hoard.flatpakrepo"
verify
first=$(tip main)
[ "$record" = "main=$first" ] || fail "the record is $record"
[ "$(env -u GNUPGHOME "$script" source "$tmp/site" main)" = "$(commit_of 1)" ] || fail "wrong source"
[ -z "$("$script" source "$tmp/site" stable)" ] || fail "a source for no branch"
passed "a first publication verifies against the key"

client remote-add --user hoard "$url/hoard.flatpakrepo"
refs=$(client remote-ls --user --columns=ref hoard)
grep -qxF "$app/main" <<<"$refs" || fail "the remote lists: $refs"
client install --user --noninteractive --no-deps hoard dev.beaw.Hoard//main
[ "$(installed)" = "$first" ] || fail "the client did not install the first commit"
passed "a client installs from the .flatpakrepo"

# Another branch, of the real bundle.
publish stable "$bundle" 100
verify
stable=$(tip stable)
[ "$("$script" source "$tmp/site" stable)" = "$(commit_of 100)" ] || fail "wrong source of stable"
passed "stable names its source"

# The move onto `stable` that the README gives, for an install from a bundle, whose branch
# is `master` as a local build's is. The app's data is in the client's home.
home=$tmp/mover
mkdir "$home"
client install --user --noninteractive --no-deps --bundle "$bundle"
[ "$(client list --user --app --columns=branch)" = master ] || fail "the bundle is not master"
data=$home/.var/app/dev.beaw.Hoard/data/library
mkdir -p "${data%/*}"
echo "a library to keep" >"$data"
# move <branch>: the documented commands, chained as documented.
move() {
  cp -a "$home/.var/app/dev.beaw.Hoard" "$home/hoard-backup-$(date +%F-%H%M%S)" &&
    client remote-add --user --if-not-exists hoard "$url/hoard.flatpakrepo" &&
    client install --user --noninteractive --no-deps hoard "dev.beaw.Hoard//$1" &&
    client uninstall --user --noninteractive dev.beaw.Hoard//master
}
if output=$(move no-such-branch 2>&1); then fail "moved onto a branch the remote does not have"; fi
grep -qF "Nothing matches dev.beaw.Hoard in remote hoard" <<<"$output" \
  || fail "the move failed for another reason: $output"
[ "$(client list --user --app --columns=branch)" = master ] \
  || fail "a failed install did not leave master alone"
passed "a move whose install fails leaves master installed"
move stable
[ "$(client list --user --app --columns=branch)" = stable ] || fail "not stable alone"
[ "$(client info --user --show-origin dev.beaw.Hoard//stable)" = hoard ] \
  || fail "stable is not from the remote"
[ "$(client info --user --show-commit dev.beaw.Hoard//stable)" = "$stable" ] \
  || fail "not the published stable"
[ "$(cat "$data")" = "a library to keep" ] || fail "the data did not survive the move"
passed "an install from a bundle moves onto stable and keeps its data"
home=$tmp/client

# A second publication of main.
fixture 2
cp -r "$www/hoard" "$tmp/older"
publish main "$tmp/fixture-2.flatpak" 2
verify
second=$(tip main)
[ "$(commits main)" = "$second"$'\n'"$first" ] || fail "the first commit is not the parent"
[ "$(tip stable)" = "$stable" ] || fail "stable moved"
[ "$record" = "main=$second&stable=$stable" ] || fail "the record is $record"
passed "a second publication keeps the first and leaves the other branch"

client update --user --noninteractive --no-deps
[ "$(installed)" = "$second" ] || fail "the client did not update"
passed "a client updates to the second publication"

# The same build from another commit: $tmp/build still holds the second publication's.
run restore "$tmp/again" "$url" "$record"
run add "$tmp/again" "$url" main "$tmp/build" "$(commit_of 22)"
[ "$("$script" record "$tmp/again")" != "$record" ] || fail "the same build made no commit"
[ "$("$script" source "$tmp/again" main)" = "$(commit_of 22)" ] || fail "wrong source"
passed "a build that did not change still names its source"

# What restore refuses.
mv "$www/hoard" "$tmp/newest"
refuses "nothing is at the address" "does not serve what was last published" "$record"
cp -r "$tmp/older" "$www/hoard"
refuses "the address is behind the record" "main is not at the recorded commit" "$record"

# An address that catches up: the first answer is old, and the next one is not.
while IFS= read -r line; do
  echo "$line"
  if [[ $line == *"trying again"* && -d $tmp/newest ]]; then
    rm -rf "$www/hoard"
    mv "$tmp/newest" "$www/hoard"
  fi
done < <(RESTORE_ATTEMPTS=60 RESTORE_WAIT=1 run restore "$tmp/caught-up" "$url" "$record")
[ "$("$script" record "$tmp/caught-up")" = "$record" ] || fail "did not catch up"
passed "restore waits for an address that is behind"

refuses "something is at an address with no record" "answers 200 and not 404" ""
refuses "the record cannot be read" "cannot read the record" "main=1"

main_only=$tmp/main-only
"$script" restore "$main_only" "$url" "$record" >>"$log" 2>&1
ostree refs --repo="$main_only/repo" --delete "$app/stable"
flatpak build-update-repo --gpg-sign="$(gpg --batch --with-colons --list-keys | awk -F: '/^fpr/ { print $10; exit }')" \
  --gpg-homedir="$GNUPGHOME" "$main_only/repo"
mv "$www/hoard" "$tmp/newest"
serve "$main_only"
refuses "a recorded branch is missing" "branch stable is missing" "$record"
rm -rf "$www/hoard"
mv "$tmp/newest" "$www/hoard"

make_key "$tmp/key-other"
GNUPGHOME=$tmp/key-other refuses "another key signed everything" "public key not found" "$record"
# The commits stay the signing key's; only the summary is signed again.
cp -r "$www/hoard" "$tmp/newest"
rm "$www/hoard/repo/summary.sig"
ostree summary --update --repo="$www/hoard/repo" --gpg-homedir="$tmp/key-other" \
  --gpg-sign="$(gpg --homedir "$tmp/key-other" --batch --with-colons --list-keys | awk -F: '/^fpr/ { print $10; exit }')"
refuses "another key signed the summary" "public key not found" "$record"
rm -rf "$www/hoard"
mv "$tmp/newest" "$www/hoard"
mkdir -m 700 "$tmp/key-none"
GNUPGHOME=$tmp/key-none refuses "the key home is empty" "exactly one secret key" "$record"
cp -r "$tmp/key-other" "$tmp/key-two"
rm -f "$tmp"/key-two/S.*
gpg --batch --export-secret-keys | gpg --homedir "$tmp/key-two" --batch --quiet --import
GNUPGHOME=$tmp/key-two refuses "the key home holds two" "exactly one secret key" "$record"

fixture 200 dev.beaw.Other
if output=$(run import "$tmp/fixture-200.flatpak" "$tmp/other"); then
  fail "imported a bundle of another app"
fi
grep -qF "the bundle holds app/dev.beaw.Other/x86_64/master, not $app/master" <<<"$output" \
  || fail "a bundle of another app: refused for another reason: $output"
[ ! -e "$tmp/other" ] || fail "a refused bundle left a repository"
passed "refused: a bundle of another app"

# Eight publications in all.
for number in 3 4 5 6 7 8; do
  fixture "$number"
  publish main "$tmp/fixture-$number.flatpak" "$number"
done
verify
[ "$(commits main | wc -l)" = 6 ] || fail "main holds $(commits main | wc -l) commits"
[ "$(commits main | tail -n1)" = "$second" ] && fail "the second commit was kept"
[ "$(tip stable)" = "$stable" ] || fail "stable moved"
passed "eight publications leave the last six commits"

# What is published, and what was printed.
if find "$www/hoard" -name '*.gpg' -o -name '*.key' -o -name '*.kbx' | grep .; then
  fail "a keyring is published"
fi
if grep -F '[remote' "$www/hoard/repo/config"; then fail "a remote is published"; fi
gpg --batch --export-secret-keys >"$tmp/secret"
python3 - "$tmp/secret" "$tmp/public.gpg" "$www/hoard" "$log" <<'PYTHON'
import base64, pathlib, sys

secret, public, site, log = map(pathlib.Path, sys.argv[1:])
# An RSA 4096 secret key packet holds the public numbers (some 530 bytes), then the
# private ones: these 48 bytes are inside the private exponent.
private = secret.read_bytes()[700:748]
assert len(private) == 48 and private not in public.read_bytes()
forms = [private, private.hex().encode(), private.hex().upper().encode()]
# Base64 falls into step with the bytes at one of three offsets.
forms += [base64.b64encode(private[i : i + 45]) for i in range(3)]
forms.append(b"PRIVATE KEY")
for path in [log, *(p for p in site.rglob("*") if p.is_file())]:
    data = path.read_bytes().replace(b"\n", b"") if path == log else path.read_bytes()
    if any(form in data for form in forms):
        sys.exit(f"FAILED: key material in {path}")
PYTHON
passed "no key material is published or printed"
echo "flatpak-remote.sh: all passed"
