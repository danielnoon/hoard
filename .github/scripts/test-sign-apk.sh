#!/usr/bin/env bash
# Tests sign-apk.sh on a real unsigned APK, with a throwaway key made here: it signs, the
# signed APK still passes the 16 KB check, and a wrong certificate or password leaves none.
#
#   test-sign-apk.sh <unsigned>
#
# Needs `keytool`, `cargo` and what sign-apk.sh needs.
set -euo pipefail

unsigned=$1
sign=$(dirname "$0")/sign-apk.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
signed=$work/signed.apk

export KEYSTORE=$work/key.p12 KEYSTORE_PASSWORD=throwaway
keytool -genkeypair -keystore "$KEYSTORE" -storetype PKCS12 -storepass:env KEYSTORE_PASSWORD \
  -alias hoard -keyalg RSA -keysize 4096 -validity 10950 -dname "CN=Hoard test"
CERTIFICATE_SHA256=$(keytool -list -v -keystore "$KEYSTORE" -storepass:env KEYSTORE_PASSWORD \
  | sed -n 's/^[[:space:]]*SHA256: //p')
export CERTIFICATE_SHA256

# refuses <what is wrong> <variable=value>: the script fails and leaves no signed APK,
# not even the one that was there.
refuses() {
  touch "$signed"
  if env "$2" "$sign" "$unsigned" "$signed"; then
    echo "FAILED: signed with $1"
    exit 1
  fi
  if [ -e "$signed" ]; then
    echo "FAILED: $1 left a signed APK"
    exit 1
  fi
  echo "ok: refused $1"
}

"$sign" "$unsigned" "$signed"
cargo xtask android --apk "$signed"
echo "ok: signed, and still aligned"

refuses "a wrong certificate" "CERTIFICATE_SHA256=$(printf '0%.0s' {1..64})"
refuses "a wrong password" KEYSTORE_PASSWORD=not-the-password
