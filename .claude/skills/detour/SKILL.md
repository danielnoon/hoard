---
name: detour
description: Handle a detour on Hoard, meaning unplanned work that surfaces in the middle of a track, such as a bug found in passing, a missing prerequisite, or the owner asking for something else first.
---

# Detour

A detour is work the current slice did not plan for, found by the orchestrator or
returned by the implementer. The design itself is unchanged; if a decision or the
direction is changing, that is a pivot, and the `pivot` skill applies instead.

Classify the detour, then follow its branch. Say which branch you chose and why.

## In the way and small

It touches the files this slice already touches and takes minutes.

The implementer does it within the slice. Add a line to the slice file's **State**, and
carry it into the slice's close-out commit.

## Blocking, in this track's area

The slice cannot finish without it, and it belongs with what this track is building.

It becomes part of the current slice: add it to the slice file's plan and acceptance
checks, get the owner's approval of the change, commit it as `Replan slice <slug>`, and
have the implementer build it first. When that makes the slice too large to fit one
implementer, split it in the roadmap with the owner instead: the detour is then the
slice, and what was planned follows it as the next one, with its own plan.

## Blocking and its own thing

The slice cannot finish without it, and it stands on its own in another area.

1. **Park** the current slice:
   - commit work in progress on the track's branch with a message starting `wip:`;
   - rewrite **State** and **Next step** in the slice file so a fresh session could
     resume from the file alone, including why it was parked and what it is waiting for;
   - commit and push.
2. Run the detour as a track of its own from `main`, in a fresh session with the
   `run-track` skill, through to merge.
3. Resume the parked track with `run-track`, which brings `main` in; `start-slice` then
   re-validates the slice's plan against what the detour changed.

## Not blocking

The slice can finish without it.

File a GitHub issue with enough detail to act on later (what was seen, where, why it
matters) and carry on. If the owner wants it soon, add it to the roadmap instead.

## When the owner interrupts with different work

Treat it as "blocking and its own thing": park first, so nothing is left half-described,
then start the new work as its own track. Parking takes a few minutes and is what keeps
the interrupted slice resumable.
