# 0007: Pull requests land as merge commits

- Date: 2026-12-06
- Status: Accepted

## Context

Each slice keeps its plan and running state in `docs/slices/<slug>.md` on the slice
branch. The file is deleted before the slice merges, and `CLAUDE.md` promises that git
history keeps it. `cargo xtask check` enforces that `docs/slices/` holds no files on
`main`.

A squash merge collapses the branch into one commit. A file added and deleted within the
branch appears nowhere in that commit, and the branch is deleted after the merge, so the
slice file would survive only in GitHub's pull request view, outside the repository.

## Decision

Pull requests into `main` land as merge commits. Squash merging and rebase merging are
disabled in the repository settings.

## Consequences

- `git log --full-history -- docs/slices/<slug>.md` on `main` finds a slice file after
  its branch is gone. `--full-history` is needed because the file is absent both before
  and after the merge, so git's default history simplification skips the branch.
- `main`'s history contains each slice's individual commits. `git log --first-parent`
  shows one entry per slice.
- Commits on a slice branch are permanent, so they deserve real messages.
