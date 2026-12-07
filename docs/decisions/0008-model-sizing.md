# 0008: Models are sized to the hardest decision in the work

- Date: 2026-12-06
- Status: Accepted

## Context

Sessions and subagents can run on models of different size and cost. Running everything
on the largest wastes it on mechanical work; running everything on a small one risks
poor design decisions that are expensive to undo. The owner asked for a norm.

## Decision

- A model is sized to the hardest decision the work contains, not to how long it is.
  Three sizes: large for design and subtle correctness, medium for planned
  implementation, small for mechanical work.
- Each slice names its size in its slice file. The owner approves it with the plan and
  selects the model when starting the session.
- Subagents are sized by task type. The independent review of a diff runs on a model at
  least as large as its author.
- When work proves harder than its model was sized for, the session delegates that one
  question to a larger-model subagent and continues. The recommendation had been to stop
  and hand the whole slice to a larger model; the owner preferred delegation, which
  keeps the session's context and costs less.

## Consequences

- The fallback when a session cannot reach a larger model is to write its state into
  the slice file and recommend resuming on one. Whether a session can start a subagent
  on a larger model than its own has not been tested.
- A delegated answer arrives without the session's full context, so the question put to
  the subagent must carry what it needs.
- Model names go stale. They are written once, dated, in `CLAUDE.md`, and checked by the
  hygiene pass.
- Nothing enforces the choice; it rests on the plan approval step.
