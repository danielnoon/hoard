# Slice: ci-off-docker-hub

- Track: ci-off-docker-hub, backlog (tooling)
- Design areas: [tooling.md](../design/tooling.md) (CI), [dependencies.md](../design/dependencies.md) (Tooling)
- Issues taken: #257, #27
- Model: none. The orchestrator writes it (owner's choice, 2026-12-16): a workflow
  change of about thirty lines, with nothing subtle in it. The review runs on the large
  model.

## Goal

No CI job pulls from Docker Hub without credentials, and cargo-deny's version is
pinned in one place.

## Acceptance checks

- [ ] `.github/workflows/ci.yml` names no image on Docker Hub and no action that builds
  one: `check`'s container is `mirror.gcr.io/library/ubuntu:26.10@sha256:29ac5e68…`
  (the same digest as before), and `deny` uses no `EmbarkStudios/cargo-deny-action`.
- [ ] The `deny` job reads the version from `CARGO_DENY_VERSION` in
  `xtask/src/check.rs`, fails if it cannot find it, downloads that release's x86_64
  musl tarball, and fails unless the tarball matches the release's `.sha256`. Then it
  runs `cargo deny --all-features check licenses bans sources`, the `deny` step's own
  command (#27).
- [ ] The `check` and `deny` jobs pass on the pull request's head commit, and their logs
  show the image pulled from mirror.gcr.io and cargo-deny 0.22.3.
- [ ] `tooling.md` (the CI table and paragraph, Flatpak's CI-image bullets, and the
  "cargo-deny's action" item under pull requests that need more than a merge) and
  `dependencies.md` (the cargo-deny and check-image rows, the list of pins Dependabot
  cannot follow, and "Ruled out") describe what the workflow does.
- [ ] `xtask/src/check.rs` says that CI reads `CARGO_DENY_VERSION` from its line.

## Out of scope

- Logging in to Docker Hub: no job pulls from it after this slice.
- The Flatpak job's image: it is on ghcr.io, not Docker Hub.
- The Android SDK pins (#26) and the rest of `tooling-pins`.

## Plan

1. `ci.yml`, `check`: change the image to
   `mirror.gcr.io/library/ubuntu:26.10@sha256:29ac5e68db830ab61b7d77c1ffdb78c73f0631de88a5d77bf4399868f64f38dd`,
   and say in the comment why it is not Docker Hub (#257).
2. `ci.yml`, `deny`: checkout, install the pinned toolchain (`rustup show
   active-toolchain || rustup toolchain install`, as `flatpak-sources` does), then a
   step that reads the version with `sed` from `xtask/src/check.rs`, downloads
   `cargo-deny-<v>-x86_64-unknown-linux-musl.tar.gz` and its `.sha256` from the GitHub
   release (`curl --fail --retry`), checks the tarball with `sha256sum --check` (the
   `.sha256` file holds the bare hash), unpacks `cargo-deny` into `~/.cargo/bin`, and
   prints `cargo deny --version`. Then
   `cargo deny --all-features check licenses bans sources`.
3. `xtask/src/check.rs`: in the constant's doc comment, say that CI's `deny` job reads
   this line, so its form must stay `const CARGO_DENY_VERSION: &str = "<v>";`.
4. Bring the docs listed under the acceptance checks into line.

## Decisions made here

- The check job's image comes from `mirror.gcr.io`, chosen over AWS ECR Public's
  `public.ecr.aws/docker/library/ubuntu` (which serves the same digest) and over
  Docker Hub with a login. Owner's choice, 2026-12-16; written into dependencies.md.
- CI installs cargo-deny's release binary, checked against the release's sha256, with no
  action, chosen over taiki-e/install-action v2.91.3, over `cargo install` with the
  cache, and over keeping cargo-deny-action with a Docker Hub login. Owner's choice,
  2026-12-16; written into dependencies.md and tooling.md.
- This slice takes #27: CI reads the version from xtask. Owner's choice, 2026-12-16.

## State

Approved by the owner, 2026-12-16: the four choices above, put to them that day, are
this plan.

## Next step

Make the workflow change (plan steps 1 to 3), then the docs (step 4).
