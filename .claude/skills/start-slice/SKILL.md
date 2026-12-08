---
name: start-slice
description: Start or resume a slice of work on Hoard. Use before writing any code or documents for a roadmap item, a detour, or a parked slice being picked back up.
---

# Start a slice

A slice is one branch, one worktree, one session and one pull request. This skill takes
you from "what next" to an approved slice file. Implementation starts only after the
last step.

## 1. Find the slice

- The owner named it, or it is an unticked slice in the current milestone of
  `docs/ROADMAP.md` whose "after" slices have all merged.
- List existing work with `git branch --list 'slice/*'` and `git worktree list`.
- **If a `slice/<slug>` branch already exists**, this is a resume: open its worktree,
  read `docs/slices/<slug>.md`, rebase onto `main`, and go to step 5 to re-validate the
  plan against what changed on `main`. Step 6's model check applies to a resume too.
- **If the work is not on the roadmap**, add it to the roadmap as part of this slice, or
  file it as an issue if it is not being done now.

Done when you can name one slug and say whether it is new or resumed.

## 2. Size it

The slice fits when its goal is one sentence, its acceptance checks can be listed now,
and it can land without a second session. When it does not fit, split it in the roadmap
and confirm the split with the owner before going on.

## 3. Make the workspace

From an up-to-date `main` with no uncommitted changes, create branch `slice/<slug>` in
its own worktree. A session that was started in a fresh worktree on a branch with
another name renames that branch to `slice/<slug>` before its first commit.

## 4. Read only what this slice needs

`docs/design/README.md`, then the design file for each area the slice touches, then any
decision record those files link. Check that file's **Open** and **Proposed** sections:
any that this slice depends on becomes a question for the owner in step 5.

## 5. Write the slice file

Create `docs/slices/<slug>.md` from [`slice-template.md`](slice-template.md).

- Every acceptance check is something a command or a named observation can show to be
  true or false.
- Open and proposed design points this slice depends on are settled with the owner
  through the question tool, and the answers go into the design file as part of this
  slice.
- Any new dependency is asked about individually (see `docs/design/dependencies.md`).
- The `Model` line is filled in as the Models section of `CLAUDE.md` describes.

Commit the slice file as the branch's first commit.

## 6. Get the plan approved

Show the owner the goal, acceptance checks, out-of-scope list, steps and model size.

Compare the size on the `Model` line with the model this session is running on. When
they differ, say so and let the owner choose between continuing here and restarting the
slice in a session on the named model. Either way, add the model this session runs on
to the `Model` line. When handing the slice to a new session through a tool that
accepts a model, pass the named one.

Implementation begins when the owner approves. A spike or a change of a few lines may
proceed on the owner's standing go-ahead if they have given one.

## While implementing

- Write logic test-first (parsers, queries, permission checks, protocol handling).
- Keep **State** and **Next step** in the slice file current at every natural stopping
  point, so a fresh session could continue from the file alone.
- Unplanned work appears: `detour` skill. A decision changes: `pivot` skill.
- When every acceptance check passes: `finish-slice` skill.
