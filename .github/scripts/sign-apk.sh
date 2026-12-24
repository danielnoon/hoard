#!/usr/bin/env bash
# Signs an APK, and leaves the signed one only when it carries the expected certificate.
# Design: docs/design/tooling.md, "Signing the Android release".
#
#   sign-apk.sh <unsigned> <signed>
#
#   KEYSTORE            the key, a PKCS #12 file that holds one key
#   KEYSTORE_PASSWORD   its password
#   CERTIFICATE_SHA256  the certificate's SHA-256 fingerprint, with colons or without
#   ANDROID_HOME        the Android SDK, whose newest released build-tools sign
#
# test-sign-apk.sh tests it.
set -euo pipefail

unsigned=$1
signed=$2
: "${KEYSTORE:?}" "${KEYSTORE_PASSWORD:?}" "${CERTIFICATE_SHA256:?}" "${ANDROID_HOME:?}"

# Whatever goes wrong from here on, no signed APK is left.
trap 'rm -f "$signed"' EXIT
rm -f "$signed"

# Only versions of digits and dots: a preview (38.0.0-rc1) would sort as the newest.
version=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 -printf '%f\n' \
  | grep -xE '[0-9.]+' | sort -V | tail -n 1)
apksigner=$ANDROID_HOME/build-tools/$version/apksigner
echo "signing with build-tools $version"

# Without a console to ask on, a wrong password is an error. No v4 signature: it is a
# second file, for `adb install --incremental` alone.
"$apksigner" sign --ks "$KEYSTORE" --ks-type PKCS12 --ks-pass env:KEYSTORE_PASSWORD \
  --v4-signing-enabled false --out "$signed" "$unsigned" </dev/null

report=$("$apksigner" verify --verbose --print-certs "$signed")
echo "$report"
found=$(sed -n 's/.*certificate SHA-256 digest: //p' <<<"$report")
expected=$(tr -d ':' <<<"$CERTIFICATE_SHA256" | tr '[:upper:]' '[:lower:]')
# More than one certificate is more than one line, which equals no fingerprint.
if [ "$found" != "$expected" ]; then
  echo "the certificate is not the expected one, $expected"
  exit 1
fi
trap - EXIT
