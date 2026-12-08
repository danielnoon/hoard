# 0018: Renovate keeps the pinned versions current

- Date: 2026-12-08
- Status: Accepted

## Context

Several versions are pinned by hand: the Rust toolchain, the GitHub Actions pinned by
commit, cargo-deny (installed locally at one version, bundled in its CI action at
another), the Gradle wrapper and plugins, and the crates in `Cargo.lock`. Nothing
reported when one fell behind (issue #2, left out of `repo-scaffold` on purpose).

The hygiene pass after M0 put three ways to the owner:

- a step of the hygiene skill, run at the end of each milestone, with no new tool. This
  was the recommendation;
- Dependabot, GitHub's own, which opens a pull request per update;
- Renovate, which can group updates and run on a schedule, at the cost of a third-party
  app installed on the repository and a configuration file of its own.

## Decision

Renovate. The owner chose it over the recommendation.

It is set up by the `renovate` slice of M1, which checks its current version and
licence, writes the configuration and has the owner install the app.

## Consequences

- Updates arrive as pull requests through the protected `main`, each needing CI and the
  owner's merge. Grouping and the schedule decide how many; the `renovate` slice settles
  both with the owner.
- A third-party service gets access to the repository. It runs outside the build and
  ships nothing in Hoard, so the licence rules for dependencies do not bind it the way
  they bind a crate; the slice records its licence all the same.
- Pins that no standard file declares need their own rule: cargo-deny's version in
  `xtask`, and the SDK versions the CI workflow repeats from the Gradle file.
- Security advisories are a separate matter, covered by cargo-deny's advisories check
  (issue #1).
- The hygiene skill gains no version step. Its dependencies step still compares
  `docs/design/dependencies.md` with the manifests.
