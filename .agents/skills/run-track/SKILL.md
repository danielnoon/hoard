---
name: run-track
description: Run a track of slices on Hoard as its orchestrator, planning each slice with the owner, handing it to an implementer subagent, checking and reviewing the result, and opening one pull request for the track. Use to begin a track from the roadmap or to resume one.
---

# Run a track

A track is one branch, one worktree, one session and one pull request, holding the
slices the roadmap groups under it, in order. This session is the track's
**orchestrator**: it plans, checks and decides. An **implementer** subagent writes each
slice. Your context holds plans and results; the implementer's holds the code.

## 1. Find the track

- The owner named it, or it is a track of `docs/ROADMAP.md` whose "Starts after"
  tracks have all merged, in whichever milestone the roadmap has cut into tracks.
- List existing work with `git branch --list 'track/*'` and `git worktree list`.
- **If a `track/<slug>` branch already exists**, this is a resume: open its worktree and
  merge `origin/main` in. The roadmap's ticks on the branch say which slices are done; a
  file in `docs/slices/` is the slice in progress, and its **State** and **Next step**
  say where it stands. Do step 2, then re-enter step 3 at that point.
- **Otherwise**, from an up-to-date `main` with no uncommitted changes, create branch
  `track/<slug>` in its own worktree. A session that was started in a fresh worktree on
  a branch with another name renames that branch to `track/<slug>` before its first
  commit.
- **If the work is not on the roadmap**, add it as a slice of this track, or as a track
  of its own, with the owner's agreement; or file it as an issue if it is not being
  done now.

Compare the model this session runs on with the orchestrator's in the Models section of
`AGENTS.md`. When they differ, say so and let the owner choose between continuing here
and a session on the named model.

Done when you can name the track, its slices in order, and the slice to work on next.

## 2. Read for the track

`docs/design/README.md`, then the design file for each area the track's slices touch,
then any decision record those files link. This reading serves every slice of the
track; each slice's plan adds only what the slices before it built.

## 3. Each slice, in the roadmap's order

### Plan

Use the `start-slice` skill. It ends with a slice file the owner has approved.

After the track's first `Plan slice` commit, push the branch and open the track's pull
request as a **draft** (`gh pr create --draft`), from the repository's template with
only its Track section filled in. From here every push runs CI on it, which is where
this track's full check runs.

### Implement

Dispatch the implementer: a subagent on the model the slice file's `Model` line names,
in this worktree, with [`implementer-brief.md`](implementer-brief.md) filled in as its
prompt.

The implementer comes back in one of two ways:

- **With a question** the plan does not settle. Settle it: a decision that is the
  owner's goes to them through the question tool, and anything that changes the goal, an
  acceptance check or a decision of theirs is theirs. Write the answer into the slice
  file and commit it as `Replan slice <slug>`, then continue the same implementer with
  it, or a fresh one from the slice file when that one cannot be resumed.
- **With a report** that the slice is built. Go on to Check.

An implementer that returns a second time with the same problem is "harder than sized
for" in the Models section of `AGENTS.md`.

### Check

Use the `finish-slice` skill. It ends with the slice's box ticked, its slice file
deleted and a close-out commit.

### Between slices

Unplanned work appears: `detour` skill. A decision changes: `pivot` skill.

When this session has been compacted more than once, stop here: the branch holds
everything a fresh session needs to resume at step 1. Tell the owner and hand off.

A track may end early at the owner's word: go to step 4 with the slices that are done.
The rest stay unticked on the roadmap for a later run of the track.

### A slice without an implementer

A design slice is the conversation with the owner, and a hygiene pass is its skill's
steps, so you do that work yourself. Where `finish-slice` sends something to the
implementer, do that yourself too.

## 4. Pull request

`main` takes only a branch that is up to date with it: merge `origin/main` in.

Add the core's call for each endpoint this track built, and its command in the developer
client, before the pull request.

Write the draft's description from the repository's template, with one section per
slice taken from that slice's close-out commit (`gh pr edit --body-file`). Fill in "Not
verified" honestly, including each review fix that was not reviewed again.

Push, and mark the pull request ready (`gh pr ready`). That starts the CI run that also
enforces that `docs/slices/` holds no files. When every job of it has passed, put its
link under Evidence. The owner reviews the description and whichever parts of the diff
they choose; merging is the owner's call.

When the track changed what a client's window or screen shows, the description carries
**screenshots**: one of each changed view, taken from a build of the branch's head,
under the template's Screenshots heading, with a line saying how and when they were
taken. The image files stay outside the repository: the body file names each by its
local path, and `gh pr edit --body-file <file> --attach <path>`, with `--attach` once
per image, uploads it and rewrites that path (GitHub CLI 2.99.0 or later). A
screenshot shows how a view looks in this build. What only the owner's desktop or phone
can show still goes under "Not verified".

## 5. After the merge

A merged track leaves nothing of its own on the owner's disk. When the owner or another
session says the pull request merged, confirm it (`gh pr view --json state,mergedAt`),
then, in this order:

1. **Stop what this session started**: the development copy, servers, emulators, Gradle
   daemons (`./gradlew --stop`), background commands.
2. **Delete the worktree's build output**, by name: `target/`, `android/.gradle/`,
   `android/.kotlin/`, `android/build/`, `android/app/build/`, `.flatpak-builder/` and
   `flatpak/build-dir/`. Name them: `git clean -X` run in the main checkout would
   delete every session's worktree.
3. **Delete what this session made outside the worktree**: its files in the scratch
   directory, scratch libraries and servers' data, screenshots and logs, the images
   already attached to the pull request.
4. **Remove the worktree and delete the branch.** A session cannot remove the worktree
   it runs in: tell the owner the session is ready to archive, which removes it.

Done when `du -sh` of the worktree is back to the size of its source, and you have told
the owner that figure and what, if anything, you left and why.

A track that ends without a merge (closed, or handed to a fresh session) does steps 1
to 3 as well; a hand-off keeps the worktree and the branch.

If that was the last unticked slice of its milestone, use the `hygiene` skill, whether
or not another milestone's tracks are still running.
