# 0008: Models are sized to the hardest decision in the work

- Date: 2026-12-06
- Status: Accepted

## Context

Sessions and subagents can run on models of different size and cost. Running everything
on the largest wastes it on mechanical work; running everything on a small one risks
poor design decisions that are expensive to undo. The owner asked for a norm.

One part of it was contested: what a session does when the work proves harder than its
model was sized for. The recommendation was to stop and hand the whole slice to a larger
model.

## Decision

A model is sized to the hardest decision the work contains, not to how long it is. The
rule and its details live in the Models section of `CLAUDE.md`.

When work proves harder than sized for, the session stays on its model and puts the one
hard question to a subagent on a larger model. The owner chose this over stopping and
handing off. A design decision that comes back this way still goes to the owner. When
no larger model can be reached, the session records its state and asks the owner.

## Consequences

- A delegated answer arrives without the session's full context, so the question put to
  the subagent must carry what it needs.
- A subagent can be given a named model through the subagent tool's model option. That
  was used in this slice for the review, at the same size as the session. A call from a
  smaller session up to a larger model has not been tried.
- Model names go stale. They are written once, dated, in `CLAUDE.md`, and checked by the
  hygiene pass.
- Nothing enforces the choice of model for a slice; it rests on the plan approval step.
