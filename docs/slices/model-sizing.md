# Slice: model-sizing

- Milestone: M0
- Design areas: none (working norms: `CLAUDE.md`, `.claude/skills/`)
- Model: large. It sets a norm every later session follows. Run on: Fable

## Goal

The working norms say how to choose a model size for each slice and each subagent, and
the slice workflow records and uses that choice.

## Acceptance checks

- [ ] `CLAUDE.md` has a Models section stating: size to the hardest decision; the three
  sizes and what each is for; how subagents are sized; what to do when a slice is harder
  than its model.
- [ ] The slice template has a `Model` line, and `start-slice` tells the session to fill
  it in, show it with the plan, and say so when the running session is on a different
  model.
- [ ] `finish-slice` sizes the independent review at least as large as the author.
- [ ] `hygiene` checks that the model names in `CLAUDE.md` are still current.
- [ ] A decision record covers the choice, including the escalation rule the owner
  picked over the recommendation.
- [ ] `cargo xtask check --for-main` passes.

## Out of scope

- Assigning models to the remaining M0 slices. Each slice's own plan does that.
- Any tooling that enforces the choice. The owner selects the model when starting a
  session.

## Plan

1. Add the Models section to `CLAUDE.md` and trim the Subagents section to match.
2. Update the slice template and the `start-slice`, `finish-slice` and `hygiene` skills.
3. Write decision record 0008 and add it to the index.
4. Add the slice to the roadmap.

## Decisions made here

Answered by the owner through the question tool on 2026-12-06:

- Slice model: size to the hardest decision in the work, not its length.
- Who picks: proposed in the slice file with a reason; the owner approves it with the
  plan and selects that model when starting the session.
- Escalation: delegate the hard part to a larger-model subagent (the recommendation was
  to stop and hand off).
- Subagents: sized by task type; the independent review is at least as large as the
  author.

## State

Norm written; independent review done and its findings applied. Closing out.

## Next step

Close out with the `finish-slice` skill from step 5.
