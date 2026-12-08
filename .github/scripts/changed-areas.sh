#!/usr/bin/env bash
# Decides which optional CI jobs a change needs.
#
# Reads changed file paths on standard input, one per line, and prints `key=value` lines
# in the form GitHub Actions takes as job outputs. With `--all` it reads nothing and
# answers true for every area, which is what a push to main uses. The `check` and
# `licences` jobs always run; this only gates the jobs that are expensive and often
# irrelevant.
#
#   android=true   the change can affect the Android build: the Android project, the
#                  strings catalog its string resources are generated from, the
#                  crates the app compiles (the core and what it depends on), the
#                  binding generator, the workspace manifests, the toolchain pin, xtask
#                  (the job runs `cargo xtask android`), or CI itself. The Gradle build's own list
#                  of Rust inputs (android/app/build.gradle.kts) names the same crates.
#
# Try it:  printf 'crates/hoard-server/src/main.rs\n' | .github/scripts/changed-areas.sh
set -euo pipefail

android=false

if [ "${1:-}" = "--all" ]; then
  android=true
else
  while IFS= read -r path; do
    case "$path" in
      android/* | strings/* | \
      crates/hoard-core/* | crates/hoard-api/* | crates/hoard-query/* | \
      crates/hoard-uniffi-bindgen/* | xtask/* | \
      Cargo.toml | Cargo.lock | rust-toolchain.toml | .cargo/* | \
      .github/*)
        android=true
        ;;
    esac
  done
fi

echo "android=$android"
