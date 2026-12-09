# 0033: In a track, the model follows the role

- Date: 2026-12-08
- Status: Accepted

## Context

[Decision 0027](0027-large-work-runs-on-opus.md) gave each slice a size, ran the slice's
whole session on the model of that size, and had Fable review every large slice. With
slices run in tracks ([decision 0032](0032-slices-run-in-tracks.md)) a slice no longer
has a session: it has an orchestrator that plans and judges, an implementer and a
reviewer. The owner asked for an Opus orchestrator as a rule and Fable rarely, and a
Sonnet implementer as a rule and Opus rarely.

[Decision 0008](0008-model-sizing.md) stands: a model is sized to the hardest decision
in the work, and work that proves harder than sized for stays on its model and puts the
one hard question to a larger one. For an implementer the larger one is its
orchestrator.

## Decision

- **Orchestrator:** Opus. A track of design slices, and a pivot, run on Fable.
- **Implementer:** Sonnet, since the plan carries the judgement. Opus for the slices
  whose code is subtle even from a complete plan; on the M1 list those are `pairing`,
  `search-execution`, `trash-purge` and `event-stream`. A design slice has none.
- **Reviewer:** one size above the implementer: Opus reviews what Sonnet built, Fable
  what Opus built. The owner chose this over Opus for every review, and over keeping
  Fable for every slice the roadmap had called large.
- A slice's size on the roadmap and in its slice file is now its implementer's size.

The sizes, names and their date are in the Models section of `CLAUDE.md`.

## Consequences

- Fable is used for design, for pivots, for the review of four M1 slices, and when an
  Opus session has failed twice at one problem. Most slices never meet it.
- A slice like `item-model`, whose difficulty is its plan, is planned on Opus, built on
  Sonnet and reviewed on Opus. If its plan is wrong, nothing larger looks at it unless
  the owner asks.
- Medium no longer means two different models for a session and a subagent.
- The implementer's size is the one lever the owner has per slice: marking a slice large
  buys both an Opus implementer and a Fable review.
