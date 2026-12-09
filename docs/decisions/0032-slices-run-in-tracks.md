# 0032: Slices run in tracks: an orchestrator plans, a subagent implements

- Date: 2026-12-08
- Status: Accepted

## Context

Until now a slice was one branch, one worktree, one session and one pull request, and
slices that were free to start ran in parallel, each in its own session. Twenty-two
branches merged that way between 2026-12-06 and 2026-12-08. What that showed:

- **Cost.** About a day into the week's allowance, half of the largest model's share and
  40% of the share across models were used (read on 2026-12-08).
- **Size.** The server slices each added 1,400 to 3,800 lines; `core-http-trait` added
  4,276. The owner judged some more complex than they were worth.
- **Collisions.** Parallel slices met in the migrations, `Cargo.lock`, the decision
  index and the roadmap. `server-skeleton` was brought up to date with `main` three
  times (a rebase and two merges) and `auth-principals` twice, each time with a full
  check.
- **Cold starts.** Every session read the same design files and learned the same
  patterns again.
- **Attention.** The owner answered plans and questions in up to four windows at once.

The owner judged the cut of the work into slices sound, and proposed grouping slices
under an orchestrator that plans each and delegates its implementation.

## Decision

Slices run in **tracks**. A track is one branch (`track/<slug>`), one worktree, one
session and one pull request, holding up to four slices in the roadmap's order. A
slice remains the unit of planning, implementation, review and the roadmap's tick.

- The track's session is its **orchestrator**: it plans each slice with the owner, hands
  it to an **implementer** subagent that builds from the slice file alone, checks and
  reviews the result itself, and opens the pull request.
- **One pull request per track**, each slice a run of commits reviewed before the next
  begins. The owner chose this over a pull request per slice, whether waited for or
  stacked.
- **The owner approves each slice's plan**, in the track's one window. The
  recommendation was a single approval for the whole track; the owner chose to keep the
  say over later slices.
- **Scope.** A plan builds the smallest thing that makes its roadmap line true. A review
  asks for defects, in one pass; a defect is fixed, and anything else becomes an issue.

Which model takes which part is [decision 0033](0033-models-by-role.md). The procedure
is the `run-track`, `start-slice` and `finish-slice` skills.

## Consequences

- An implementer cannot ask the owner anything, so a plan must leave it nothing to
  decide: interfaces, tests and decisions are named in the slice file. A thin plan now
  shows up as a returned question or as a decision made silently in code; the scope
  step of `finish-slice` and the review are what catch the second.
- A track's pull request is large, several thousand lines. The owner reviews its
  description and what they choose of the diff, as before; one bad slice now holds up
  the track's others.
- Slices inside a track no longer collide. Tracks still meet each other in the shared
  files, once per track.
- A fix made after a review is not reviewed again. The pull request says so.
- The orchestrator's context carries a whole track. It hands off after a second
  compaction; the branch holds the state.
- `git log --first-parent` on `main` now shows one entry per track, where
  [decision 0007](0007-merge-commits.md) says one per slice. A slice's own history is
  the commits between its `Plan slice` and `Close slice`.
- Work with no implementer (a design slice, a pivot, a hygiene pass) is done by its
  session, as before.
- Nothing here has run yet. The first tracks will show whether plans written for an
  implementer cost more than they save; the owner judges that after them.
