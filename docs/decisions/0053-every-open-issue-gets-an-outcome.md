# 0053: Every open issue gets an outcome at each hygiene pass, and slices file fewer

- Date: 2026-12-10
- Status: Accepted

## Context

A slice built the smallest thing that made its roadmap line true, and everything else
its review found that was not a defect became a GitHub issue. The hygiene pass, at a
milestone's end, closed what was done and flagged what should become slices.

On 2026-12-10, with M1's last track in review:

- 124 issues were open and 9 had ever been closed. 115 of the open ones were filed on
  2026-12-09 and 2026-12-10, three or four from each slice.
- The roadmap gave 11 of them to a named slice. The other 113 had no owner.
- None carried a label for its area, so finding the issues in one piece of code meant
  reading every title.

Nothing made an issue leave a hygiene pass with somewhere to go, so the backlog could
only grow. The owner asked for it to be pared down as part of the process.

## Decision

The owner chose all four on 2026-12-10.

- **Every open issue gets an outcome at each hygiene pass.** It is closed, given to a
  slice already on the roadmap, placed in a backlog track, or parked. Closing one as
  not worth doing, and parking one, are the owner's to decide.
- **Backlog tracks.** The pass groups issues by the code they touch and cuts the groups
  into ordinary tracks, `backlog-<slug>`, whose slices each close one group. They sit
  in the current milestone's track table and run through the `run-track` skill like any
  other track.
- **A slice's plan offers the issues in its code.** While planning, the orchestrator
  lists the open issues in the slice's area and proposes the ones the slice can close
  and still fit. The owner keeps or drops each with the plan.
- **Small review findings are fixed in the slice.** Hardening or a missing test whose
  fix stays inside the files the slice changed, and needs neither a decision from the
  owner nor a change to the plan, is fixed with the review's defects. Only work in
  other files, or work that needs a decision, is filed.

Every issue is filed with an `area:` label, which is what the planning step and the
pass search by.

## Consequences

- A milestone's last slice now includes its backlog tracks' slices, so a milestone
  finishes only when the backlog work the owner placed in it has merged. Parking is how
  the owner keeps a group out of a milestone.
- Slices take longer to close: their review round fixes more, and none of those fixes
  is reviewed again. They are listed under "Not verified" as the defects' fixes are.
- A slice that takes issues is larger than its roadmap line alone. The fit test of the
  `start-slice` skill, and the owner's approval of the plan, are what bound it.
- The count of open issues before and after each pass is in the pass's report. If it
  still grows from one pass to the next, the rules here are not enough.
- `parked` can become the place every problem is left. Each pass rereads the parked
  issues, and each one says what it waits for.
