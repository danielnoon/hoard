---
name: start-slice
description: Plan a slice of a track on Hoard, from the roadmap line to a slice file the owner has approved. Use inside the run-track skill before any slice is implemented, and when a parked slice is picked back up.
---

# Plan a slice

A slice is one plan, one implementation and one review inside a track. This skill takes
the orchestrator from the roadmap line to an approved slice file. The implementer will
build from that file alone and cannot ask the owner anything, so the file is done when
it leaves the implementer nothing to decide.

## 1. Find the slice

- It is the first unticked slice of this track in `docs/ROADMAP.md`, or the one the
  owner named.
- **If `docs/slices/<slug>.md` already exists on this branch**, this is a resume: read
  it. Without an "Approved" line it still needs step 5. With one, re-validate the plan
  against what has changed since: a change goes to the owner and is committed as
  `Replan slice <slug>`; otherwise carry on from its **Next step**.

## 2. Size it

The slice fits when its goal is one sentence, its acceptance checks can be listed now,
and one implementer can land it in one context. When it does not fit, split it in the
roadmap and confirm the split with the owner before going on.

## 3. Read what this slice adds

The track's reading comes first (`run-track`, step 2). Then read what the slices before
this one built that it stands on, and check the **Open** and **Proposed** sections of
its design files: any this slice depends on becomes a question for the owner in step 4.

List the open issues in this slice's area (`gh issue list --label 'area: <area>'`) and
read each one that names code this slice will change.

## 4. Write the slice file

Create `docs/slices/<slug>.md` from [`slice-template.md`](slice-template.md).

- **The smallest thing.** The plan builds the smallest thing that makes the roadmap line
  true. Hardening, options and generality the line does not ask for go under "Out of
  scope", each with the issue it becomes or the slice that owns it.
- **Issues taken.** An open issue in the code this slice changes, which the slice can
  close and still fit (step 2), goes on the "Issues taken" line with an acceptance
  check of its own. The owner keeps or drops each one in step 5. A backlog slice takes
  the issues its roadmap line names.
- **Checkable.** Every acceptance check is something a command or a named observation
  can show to be true or false.
- **Complete for the implementer.** The plan names the files and modules, the public
  types and function signatures other slices will call, the tests to write, and the
  existing pattern each part follows.
- **Decided.** Open and proposed design points this slice depends on are settled with
  the owner through the question tool, in one round where that is possible. Write each
  answer into its design file now, in the same commit as the slice file, and list it
  under "Decisions made here".
- **Dependencies.** Any new dependency is asked about individually (see
  `docs/design/dependencies.md`).
- **Model.** The `Model` line names the implementer's size, starting from the size the
  roadmap proposes, as the Models section of `CLAUDE.md` describes.

Commit the slice file with the message `Plan slice <slug>`. That commit, made once, is
where the slice's diff begins.

## 5. Get the plan approved

Show the owner the goal, acceptance checks, issues taken, out-of-scope list, steps and
the implementer's model. When the owner approves, write "Approved by the owner, <date>"
as the first line of **State**, with any change they asked for made, and commit.
Implementation begins from that commit. A spike or a change of a few lines may proceed
on the owner's standing go-ahead if they have given one.
