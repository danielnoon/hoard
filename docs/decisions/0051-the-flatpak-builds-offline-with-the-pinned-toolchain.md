# 0051: The Flatpak builds offline, with the pinned Rust and generated crate sources

- Date: 2026-12-09
- Status: Accepted

## Context

Planning `gnome-flatpak`, three questions about the GNOME app's Flatpak build were open
([tooling.md](../design/tooling.md#flatpak)). The GNOME 51 SDK's Rust extension
(`org.freedesktop.Sdk.Extension.rust-stable//26.08`) shipped Rust 1.98.0 on 2026-12-09,
while `rust-toolchain.toml` pins 1.100.1 and Dependabot moves the pin to each new stable
release. flatpak-builder builds without network unless a module asks for it, and
Flathub forbids asking. GitHub's newest runner, Ubuntu 26.04, carries GTK 4.22 and
libadwaita 1.9, older than the GNOME 51 runtime's GTK 4.24 and libadwaita 1.10.

The orchestrator recommended giving the build network access, so cargo would fetch crates
itself and check them against `Cargo.lock`. The owner chose an offline build instead.

## Decision

- The Flatpak build installs the Rust that `rust-toolchain.toml` pins: its `rustc`,
  `cargo` and `rust-std` tarballs from static.rust-lang.org, checked by sha256, in a
  build-only module removed from the finished app. The check fails when that module's
  version differs from the pin; `cargo xtask flatpak-toolchain` rewrites it.
- The build has no network. Its crates come from a sources file that `cargo xtask
  flatpak-sources` writes from `Cargo.lock` just before the build, in CI and locally.
  The file is not committed.
- CI's check job runs in an `ubuntu:26.10` container, the dev container's distribution,
  whose GTK and libadwaita match GNOME 51's.
- Both CI container images are pinned by digest.

## Consequences

- One compiler everywhere; the SDK's Rust extension is not used.
- A toolchain bump, Dependabot's included, fails the check until
  `cargo xtask flatpak-toolchain` is run on its branch.
- A `Cargo.lock` change needs nothing extra: the sources file follows it at build time,
  and its trust is `Cargo.lock`'s checksums, which are reviewed in git.
- Publishing on Flathub later needs no change to how crates arrive.
- The build downloads about 127 MB of toolchain on a cold cache.
- Dependabot cannot update a container reference in a workflow (dependabot-core issue
  5819, open on 2026-12-09), so the hygiene pass refreshes both digests.
- Ubuntu 26.10's support ends in July 2027; the check job's image moves to the next
  release before then.
