# 0054: The full check runs in CI, never on the owner's machine

- Date: 2026-12-10
- Status: Accepted

## Context

`cargo xtask check` runs everything CI runs: the lints, every test of the workspace and
the Android build. Until now each session ran it on the owner's machine: an implementer
until it passed, the orchestrator again before closing each slice, and once more with
`--for-main` before the pull request. CI then ran the same steps a further time.

On 2026-12-10 three tracks and this session were running at once on a 12-core machine.

- The load average reached about 190 once, with the disk full, and stood at 47 on
  2026-12-10. The desktop lagged whenever two checks overlapped.
- Each worktree holds its own build directory, which is what filled the disk.
- Flaky tests (issues #90, #97, #125, #138 and #160) made a failed run common, and each
  rerun was another full run.
- On 2026-12-10 the session harness crashed while a full check was running.

Every check added to the command, and every track run in parallel, makes this worse. CI
takes five to eight minutes for the same steps, on machines that are not the owner's,
and the repository is public, so its minutes cost nothing.

## Decision

The owner decided on 2026-12-10.

- **No session runs the full check locally.** `cargo xtask check`, and any
  workspace-wide build, lint or test, run in CI only.
- **Local runs are aimed.** A session runs the tests and lints of the code it is
  changing (a named test, a test file, one crate), formatters, generators, and the build
  of an app it needs to look at.
- **A track's pull request is open as a draft from its first push**, so that every push
  is checked and a slice is closed on CI's result. The owner chose this over running the
  workflow on pushes to track branches, and over one run at the track's end.
- **CI enforces the no-slice-files rule only on a ready pull request and on `main`.** A
  draft is a track with a slice still open, whose slice file is meant to exist. Marking
  the draft ready starts a run that enforces it.
- **The rule is written, not enforced by the tool.** The owner chose this over a guard
  in `cargo xtask check` that would refuse its heavy steps outside CI.

## Consequences

- A slice's check costs a push and a wait of several minutes instead of a local run. A
  mistake a local run would have caught in a minute costs a CI round trip.
- A lint failure is seen only in CI unless the implementer runs clippy on the crate it
  changed, which the implementer's brief asks for.
- A track's branch is pushed from its first slice, so it takes `main` in by merging and
  is not rebased.
- The pull request's evidence is a link to a CI run, not pasted output.
- Nothing stops a session from running the full check anyway. If it happens, the guard
  in the tool is the next step.
- A session that started before this merged keeps the old rule until it takes `main`
  in.
