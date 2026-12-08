# 0020: Dependabot security updates are on as well as version updates

- Date: 2026-12-08
- Status: Accepted

## Context

[Decision 0018](0018-dependabot-keeps-pins-current.md) chose Dependabot for version
updates and left security advisories to cargo-deny's advisories check (issue #1). The
`dependabot` slice found both Dependabot alerts and Dependabot security updates turned
off on the repository; version updates need neither.

The recommendation was alerts on and security updates off. Alerts list known advisories
for the crates, the actions and the Gradle build, where cargo-deny covers only crates. A
fix would still arrive within a week through the grouped, weekly version updates,
without extra pull requests outside the schedule and the groups.

## Decision

Both on (owner's choice). Dependabot opens a pull request as soon as an advisory has a
fix for a crate, an action or a dependency of the Gradle build; the toolchain has no
advisories.

## Consequences

- A security fix does not wait for Monday's run.
- The groups apply to version updates only, so a security update arrives alone,
  without a change a group would have carried with it, and can fail CI for that reason
  ([tooling.md](../design/tooling.md#pull-requests-that-need-more-than-a-merge)).
- cargo-deny's advisories check (issue #1) is still worth having: it fails CI on a known
  advisory in a pull request before it merges, where Dependabot reports after.
