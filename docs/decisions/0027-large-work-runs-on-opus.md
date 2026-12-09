# 0027: Large slices run on Opus; Fable is for design, pivots and reviewing large work

- Date: 2026-12-08
- Status: Superseded by 0033

## Context

[Decision 0008](0008-model-sizing.md) sizes a model to the hardest decision in the work
and leaves the sizes and model names to the Models section of `CLAUDE.md`. That section
had three sizes, and the largest, on Fable, covered design sessions, pivots and every
slice whose difficulty is judgement or subtle correctness. On the M1 list that was 21 of
35 slices.

On 2026-12-08, after the first five M1 slices merged, the owner said that most large
work should go to Opus, which is capable enough for it, and that Fable is better kept
for extra-large work and for reviews. Three of the first four large slices
(`query-parser`, `server-skeleton`, `core-http-trait`) had already run close to that at
the owner's choice: planned in a Fable session, implemented on Opus, reviewed on Fable.

## Decision

There are four sizes. The owner chose each point through the question tool on
2026-12-08.

- **Extra large** is design sessions and pivots, and runs on Fable. The alternatives
  were to add the few implementation slices whose result is costly to change once data
  exists (`item-model`, `auth-principals`), and to have no extra-large size at all.
- **Large** is the slices whose difficulty is judgement or subtle correctness, and runs
  on Opus.
- **Reviews:** the independent review of a large or extra-large slice runs on Fable; of
  a medium or small slice, on Opus. The recommendation was Fable for every review; the
  owner chose this instead. The slice's size sets the reviewer: the earlier rule, that a
  review is at least as large as the largest model a session of the slice ran on, is
  dropped, since it would send a medium slice planned in a Fable session to a Fable
  review. A pivot's pull request is reviewed as extra-large work.

Medium and small are unchanged, and so is what a session does when work proves harder
than sized for.

## Consequences

- Large and medium slice sessions now run on the same model. The two sizes still differ
  in the review they get and in the model a subagent of that size runs on.
- A large slice's session now has a larger model to put a question to after two failed
  attempts. Before, it was already on the largest.
- The independent review is the one routine place a large slice meets the largest
  model, so a review that is skipped or run on a smaller model removes that check.
- A pivot recognised in the middle of a slice will usually be in an Opus session. The
  `pivot` skill now has the session say so and lets the owner choose where it continues,
  as `start-slice` does for a slice.
- On the roadmap, `design-gnome` and `design-android` become extra large. Ticked slices
  keep the size they ran at.
