#!/usr/bin/env bash
# Decides which optional CI jobs a change needs.
#
# Reads changed file paths on standard input, one per line, and prints `key=value` lines
# in the form GitHub Actions takes as job outputs. With `--all` it reads nothing and
# answers true for every area, which is what a push to main or of a tag uses. The
# `check` and `deny` jobs always run; this only gates the jobs that are expensive and
# often irrelevant.
#
#   android=true   the change can affect the Android build: the Android project, the
#                  strings catalog its string resources are generated from, the
#                  crates the app compiles (the core and what it depends on), the
#                  binding generator, the workspace manifests, the VERSION file, the
#                  toolchain pin, xtask
#                  (the job runs `cargo xtask android`), or CI itself. The Gradle build's own list
#                  of Rust inputs (android/app/build.gradle.kts) names the same crates.
#
#   gnome=true     the change can affect the GNOME app or its Flatpak: the app, the
#                  crates it bundles or compiles (the server, the supervisor's rules
#                  and what the core depends on), the Flatpak's files, the strings catalog, xtask (the
#                  jobs run its commands), the workspace manifests, the VERSION file, the
#                  toolchain pin, or CI itself.
#
#   windows=true   the change can affect the server, the core or the app's own Rust on
#                  Windows: the crates the Windows job tests (the server, the core, the
#                  local pipe, the API and query crates they build on, the supervisor's
#                  rules and the Windows app's crate), the strings catalog the app will share, the
#                  app's folder once it is there, the workspace manifests, the VERSION file,
#                  the toolchain pin, the lints' settings (clippy.toml), the line endings
#                  git writes (.gitattributes), or CI itself.
#
# Try it:  printf 'crates/hoard-server/src/main.rs\n' | .github/scripts/changed-areas.sh
set -euo pipefail

android=false
gnome=false
windows=false

if [ "${1:-}" = "--all" ]; then
  android=true
  gnome=true
  windows=true
else
  while IFS= read -r path; do
    case "$path" in
      android/* | strings/* | \
      crates/hoard-core/* | crates/hoard-api/* | crates/hoard-query/* | \
      crates/hoard-pipe/* | crates/hoard-uniffi-bindgen/* | xtask/* | \
      Cargo.toml | Cargo.lock | VERSION | rust-toolchain.toml | .cargo/* | \
      .github/*)
        android=true
        ;;
    esac
    case "$path" in
      crates/hoard-gnome/* | crates/hoard-server/* | crates/hoard-core/* | \
      crates/hoard-api/* | crates/hoard-query/* | crates/hoard-pipe/* | \
      crates/hoard-supervisor/* | flatpak/* | strings/* | xtask/* | \
      Cargo.toml | Cargo.lock | VERSION | rust-toolchain.toml | .cargo/* | .github/*)
        gnome=true
        ;;
    esac
    case "$path" in
      windows/* | crates/hoard-pipe/* | crates/hoard-server/* | crates/hoard-api/* | \
      crates/hoard-query/* | crates/hoard-core/* | crates/hoard-supervisor/* | \
      crates/hoard-windows/* | strings/* | \
      Cargo.toml | Cargo.lock | VERSION | rust-toolchain.toml | \
      clippy.toml | .cargo/* | .gitattributes | .github/*)
        windows=true
        ;;
    esac
  done
fi

echo "android=$android"
echo "gnome=$gnome"
echo "windows=$windows"
