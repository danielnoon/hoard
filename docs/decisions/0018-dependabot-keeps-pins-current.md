# 0018: Dependabot keeps the pinned versions current

- Date: 2026-12-08
- Status: Accepted

## Context

Several versions are pinned by hand: the Rust toolchain, the GitHub Actions pinned by
commit, the Gradle wrapper and plugins, the crates in `Cargo.lock`, and a few written
in ordinary files (cargo-deny's version in `xtask`; cargo-ndk, the JDK and the Android
SDK packages in the CI workflow). Nothing reported when one fell behind (issue #2).

The hygiene pass after M0 put three ways to the owner: a step of the hygiene skill with
no new tool (the recommendation), Dependabot, and Renovate. The owner wanted a bot and
first chose Renovate, on a description of Dependabot that was wrong: it said Dependabot
opens one pull request per update. Checked the same day against each project's own
documentation:

- Dependabot is part of GitHub and is configured by one `dependabot.yml`. It groups
  updates within an ecosystem (`groups`) and across ecosystems
  (`multi-ecosystem-groups`), and runs on a schedule from daily to yearly or by cron. It
  follows `cargo`, `github-actions` (a commit pin and the version comment beside it),
  `gradle` with the wrapper, and `rust-toolchain`.
- Renovate follows the same four and, through regex managers, versions in ordinary
  files. Its source is AGPL-3.0-only (45.23.2 was current). It runs as the Mend app
  installed on the repository, free of charge, or self-hosted in a workflow with a
  token.

## Decision

Dependabot, chosen by the owner once the two were described correctly. It is set up by
the `dependabot` slice of M1, which settles grouping and schedule with the owner.

## Consequences

- No third-party app gets access to the repository, and no AGPL tool is involved, even
  one that would have shipped nothing in Hoard.
- Updates arrive as pull requests through the protected `main`, each needing CI and the
  owner's merge. Grouping and the schedule decide how many.
- Dependabot cannot follow the pins written in ordinary files. The hygiene pass checks
  those by hand; `docs/design/dependencies.md` lists them.
- Whether Dependabot rewrites the wrapper's `distributionSha256Sum` was not confirmed.
  The `dependabot` slice finds out.
- Security advisories are a separate matter: cargo-deny's advisories check, once
  issue #1 turns it on.
