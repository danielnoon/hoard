#!/usr/bin/env bash
# Checks an APK for 16 KB page-size compliance:
#   1. zipalign: uncompressed .so files sit on 16 KB boundaries inside the zip;
#   2. every LOAD segment of every 64-bit .so is aligned to at least 0x4000.
# Usage: check-16kb.sh app.apk   (needs ANDROID_HOME; uses build-tools and the NDK)
set -euo pipefail

apk=$1
sdk=${ANDROID_HOME:?set ANDROID_HOME}
zipalign=$(ls "$sdk"/build-tools/*/zipalign | sort -V | tail -1)
readelf=$(ls "$sdk"/ndk/*/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf | sort -V | tail -1)

echo "== zipalign -c -P 16 -v 4"
"$zipalign" -c -P 16 -v 4 "$apk" | grep -E '\.so|Verification'

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
unzip -q "$apk" 'lib/*' -d "$work"

echo "== LOAD segment alignment"
status=0
while IFS= read -r so; do
    case "$so" in
        */arm64-v8a/* | */x86_64/*) ;;
        *) echo "skipped (32-bit, exempt): ${so#"$work"/}"; continue ;;
    esac
    aligns=$("$readelf" -lW "$so" | awk '$1 == "LOAD" { print $NF }' | sort -u | tr '\n' ' ')
    verdict=ok
    for align in $aligns; do
        if (( align < 0x4000 )); then verdict=FAIL; status=1; fi
    done
    echo "$verdict: ${so#"$work"/} LOAD align: $aligns"
done < <(find "$work" -name '*.so' | sort)
exit $status
