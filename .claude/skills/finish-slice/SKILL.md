---
name: finish-slice
description: Check, review and close a slice of a track on Hoard after its implementer reports it built. Use inside the run-track skill before starting the track's next slice or saying a slice is done.
---

# Check and close a slice

The implementer's report says where to look. It is not evidence: every step here is the
orchestrator's own observation. Work through the steps in order; a step is done only
when its closing condition holds. Write each step's result into the slice file's
**State** as it is reached, and commit, so that a fresh session could carry on from the
file: which steps are done, what is for "Not verified", whether the review has run, and
each finding still open.

Whatever goes back to the implementer is written into the slice file first, under
**Next step**, so that a fresh implementer could take it from the file alone.

## 1. Acceptance checks

Go through each check in `docs/slices/<slug>.md`. Demonstrate it now, with the command
output or the observation, and tick it. A check that cannot be demonstrated here (it
needs a real device, or the owner's eyes) is listed for "Not verified".

Done when every check is either ticked with evidence or listed as not verified.

## 2. The check, in CI

Push the branch. CI runs the full check on the track's pull request; read the run on
the commit you pushed (`gh pr checks`, then `gh run view --log-failed` for a job that
failed). It takes several minutes, so push as soon as the implementer reports and work
through steps 1, 3 and 4 while it runs.

- A failure this slice caused goes to the implementer; push again when they return.
- A failure in a test this slice cannot reach is a flaky test: rerun the failed jobs
  (`gh run rerun --failed`) and add the failure to that test's issue, or file one.

Done when every job of the run on the pushed head has passed.

## 3. Scope

List what the slice changed (`git diff --stat` from the commit before `Plan slice
<slug>`) and hold it against the plan as it now stands. Anything built that the plan
does not name is taken out again, or put to the owner when it looks worth keeping.

Done when every changed file is accounted for by the plan.

## 4. Documentation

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

## 5. Independent review

Give a fresh subagent the slice's diff (from the commit before `Plan slice <slug>`) and
the slice file, on the reviewer's model in the Models section of `CLAUDE.md`. Give it no
summary of your own view. Ask it for **defects**: behaviour that is wrong, an input or
sequence that breaks it, a place where code and design files disagree, a test that
waits a fixed time (`docs/design/tooling.md`, "Tests and time"), and anything built
outside the plan.

One pass. Sort what comes back:

- **A defect** is fixed now: send it to the implementer, then rerun step 2. The fix is
  not reviewed again; note it for "Not verified".
- **Hardening or a missing test in this slice's own code** is fixed now too, in the
  same round as the defects and under the same note. It qualifies when its fix stays
  inside the files this slice changed and needs neither a decision from the owner nor
  a change to the plan.
- **Everything else** (work in other files, a choice for the owner, another way to
  build it) becomes a GitHub issue. A finding that is mistaken is dropped with a line
  saying why.

Done when every finding is fixed, filed or dropped.

## 6. Close out

- Tick the slice's box in `docs/ROADMAP.md`.
- File each follow-up or discovery that is not being done now as a GitHub issue: added
  to an open issue that already covers it, a new one otherwise.
- Delete `docs/slices/<slug>.md`. Its content worth keeping is already in the design
  files, a decision record, or an issue.
- Commit with the subject `Close slice <slug>` and a body that holds what the pull
  request will say of this slice: its goal, what changed, the owner's decisions, how
  each acceptance check was shown to pass, what was not verified, the issues filed,
  and a `Closes #N` line for each issue the slice took. The track's pull request is
  written from these commits, so the body is complete without this conversation and
  without the slice file, and its merge closes those issues.

Done when the commit exists and `docs/slices/` holds no file for this slice.
