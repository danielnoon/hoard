---
name: finish-slice
description: Finish a slice of work on Hoard and get it merged. Use when a slice's acceptance checks pass, before opening a pull request or saying the work is done.
---

# Finish a slice

Work through every step in order. A step is done only when its closing condition holds.

## 1. Acceptance checks

Go through each check in `docs/slices/<slug>.md`. Demonstrate it now, with the command
output or the observation, and tick it. A check that cannot be demonstrated here (it
needs a real device, or the owner's eyes) is listed for "Not verified" in step 6.

Done when every check is either ticked with evidence or listed as not verified.

## 2. The check command

Run `cargo xtask check` and keep its output. Fix what it reports and run it again until
it passes.

## 3. Documentation

For each design file named in the slice file, compare what it says with what the code
now does, and edit the file to the present state.

- A decision made or changed in this slice gets a decision record
  (`docs/decisions/README.md` has the rules and template).
- An **Open** or **Proposed** point this slice settled is rewritten as settled, and
  removed from the open-questions table in `docs/design/README.md`.
- A new or changed dependency is recorded in `docs/design/dependencies.md` with today's
  date.
- Generated files are regenerated.

Done when every design file the slice touched has been compared and matches.

## 4. Independent review

Give a fresh subagent the full diff against `main` and the slice file, on a model sized
for review by the Models section of `CLAUDE.md`. Ask it for defects, for behaviour
outside the slice's scope, and for places where code and design files disagree. Give it
no summary of your own view.

Evaluate each finding on its merits, fix the real ones, and rerun step 2.

## 5. Close out the slice file

- Tick the slice's box in `docs/ROADMAP.md`.
- File each follow-up or discovery that is not being done now as a GitHub issue.
- Delete `docs/slices/<slug>.md`. Its content worth keeping is already in the design
  files, a decision record, or an issue.
- Run `cargo xtask check --for-main`, which also enforces that `docs/slices/` holds no
  files, as CI will. Paste this run's output under Evidence.

## 6. Pull request

`main` takes only a branch that is up to date with it. Rebase onto `origin/main` first,
and when that brought anything in, run step 5's command again. Once the pull request is
open, "Update branch" does the same by merging `main` in.

Open a pull request using the repository's template. Paste the output of step 5's
`--for-main` run under Evidence. Fill in "Not verified" honestly. The owner reviews the
description and whichever parts of the diff they choose; merging is the owner's call.

## 7. After the merge

Remove the worktree and delete the branch. If that was the last unticked slice of its
milestone, use the `hygiene` skill.
