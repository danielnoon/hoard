# 0009: The GNOME Flatpak is built in CI

- Date: 2026-12-06
- Status: Accepted; the bundle is joined by a published remote, 0099

## Context

Planning `spike-flatpak-background`, the question was where the Flatpak gets built. The
owner's host is Bazzite, already set up with `org.flatpak.Builder` and several GNOME
runtimes. A build that only works there would hide whatever that setup supplies by
accident. The owner asked for the build to run in GitHub Actions so it is not tied to
their machine.

## Decision

The GNOME app's Flatpak is built in CI from its manifest, in the Flatpak project's GNOME
build container (`ghcr.io/flathub-infra/flatpak-github-actions:gnome-<version>`) with the
`flatpak/flatpak-github-actions` action. The bundle is uploaded as a run artifact. A
local build, on the host with `org.flatpak.Builder`, is for debugging and must use the
same manifest with nothing added.

The spike itself was built locally: it is thrown away, so the permanent CI job is added
by the slice that first packages the real app.

## Consequences

- A manifest that only builds on the owner's machine fails CI.
- Testing a change on the desktop can use the CI bundle (`flatpak install --user` of the
  downloaded artifact), which needs only the runtime, not the SDK.
- The GNOME runtime version is named in the manifest and the container tag; both move
  together when GNOME is bumped.
- The action installs the SDK and its extensions, the Rust one included, from Flathub,
  so the open question of keeping the SDK's Rust compatible with the pinned toolchain
  is unchanged by this decision.
- The container is named by a tag, which can move; the job that adds it decides whether
  to pin it by digest.
