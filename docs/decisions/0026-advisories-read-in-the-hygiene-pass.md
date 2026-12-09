# 0026: Advisories are read in the hygiene pass, not checked on every pull request

- Date: 2026-12-08
- Status: Accepted

## Context

Issue #1 asked for cargo-deny's advisories, bans and sources checks, and noted that
advisories change without the repository changing, so a check of them can fail a pull
request that changed nothing. [Decision 0020](0020-dependabot-security-updates-on.md)
turned Dependabot alerts and security updates on and expected cargo-deny's advisories
check to gate pull requests, catching a known advisory before it merges.

In the `server-skeleton` slice the owner was given four choices: gate every pull request,
a scheduled workflow, the hygiene pass, or Dependabot alone. With five slices running in
parallel, an advisory published overnight would have failed every open pull request
until someone fixed or ignored it, and the check command would have needed the network.

Setting the check up showed what it adds to Dependabot: on 2026-12-08 it reported serde
1.0.229, already in `Cargo.lock` on `main`, as yanked. Dependabot reports neither yanked
nor unmaintained crates.

## Decision

`cargo deny check advisories` is not part of `cargo xtask check` or CI. The hygiene pass
runs it and deals with each finding (owner's choice). Known vulnerabilities reach the
owner through Dependabot's alerts and security updates. Bans and sources, which depend
only on the repository, are part of the check's `deny` step.

## Consequences

- No pull request fails for an advisory it did not introduce, and the check command
  works offline.
- A pull request can add a crate with a known advisory and merge; Dependabot reports it
  afterwards, not before.
- An unmaintained, unsound or yanked crate is noticed only at the next hygiene pass, at
  the end of a milestone.
