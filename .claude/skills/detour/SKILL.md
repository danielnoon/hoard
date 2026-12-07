---
name: detour
description: Handle a detour on Hoard, meaning unplanned work that surfaces in the middle of a slice, such as a bug found in passing, a missing prerequisite, or the owner asking for something else first.
---

# Detour

A detour is work the current slice did not plan for. The design itself is unchanged; if
a decision or the direction is changing, that is a pivot, and the `pivot` skill applies
instead.

Classify the detour, then follow its branch. Say which branch you chose and why.

## In the way and small

It touches the files this slice already touches and takes minutes.

Do it here. Add a line to the slice file's **State**, and mention it in the pull
request.

## Blocking and its own thing

The slice cannot finish without it, and it stands on its own (different area, or large
enough to review separately).

1. **Park** the current slice:
   - commit work in progress on the slice branch with a message starting `wip:`;
   - rewrite **State** and **Next step** in the slice file so a fresh session could
     resume from the file alone, including why it was parked and what it is waiting for;
   - commit and push.
2. Run the detour as its own slice from `main` with the `start-slice` skill, through to
   merge with `finish-slice`. Recommend a fresh session for it.
3. Resume the parked slice with `start-slice`, which rebases it and re-validates its
   plan against what the detour changed.

## Not blocking

The slice can finish without it.

File a GitHub issue with enough detail to act on later (what was seen, where, why it
matters) and carry on. If the owner wants it soon, add it to the roadmap instead.

## When the owner interrupts with different work

Treat it as "blocking and its own thing": park first, so nothing is left half-described,
then start the new work as its own slice. Parking takes a few minutes and is what keeps
the interrupted slice resumable.
