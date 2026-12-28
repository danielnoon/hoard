# 0106: A scheduled agent merges Dependabot's routine updates

- Date: 2026-12-27
- Status: Accepted

## Context

Until now every pull request was merged by the owner, Dependabot's included
([decision 0018](0018-dependabot-keeps-pins-current.md)). Dependabot's first full week,
2026-12-26, brought six pull requests at once. `main` accepts only a branch that is up to
date, so each merge put the others behind, and each needed updating and a fresh CI run
before the next could go in. Two needed a generated file committed first. The owner did
all of it by hand and asked for it to be automatic.

## Decision

A cloud scheduled task, an agent on the medium model, merges Dependabot's two routine
groups each week: the `crates` group and the `gradle` group, which hold minor and patch
updates only. It merges one only when CI has passed on its head commit and the branch is
up to date with `main`, updates the next branch itself, and regenerates the licence
entries when the `licences` step asks for them.

Everything else stays the owner's merge: major updates, the Rust toolchain, UniFFI,
security updates, and the `actions` group, because a workflow's actions run beside the
signing keys. So does every pull request that is not Dependabot's. The task's limits are
in [tooling.md](../design/tooling.md#the-scheduled-merge).

## Consequences

- Routine updates reach `main` without the owner. Each republishes the Flatpak's `main`
  branch; `stable` and the signed APK still move only on a tag the owner pushes.
- CI is the only check on what the task merges. Nobody runs the apps first, so a routine
  update that breaks behaviour CI does not test is found later, on `main`.
- The task lives in the owner's Claude account, not in the repository. Its prompt must be
  kept in step with tooling.md by hand, and the hygiene pass checks that it still runs.
- The grant is narrow on purpose. A session that is not this task still merges nothing.
