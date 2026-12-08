# Slice: hygiene-m0

- Milestone: M0 (close-out, after its last slice merged as pull request #23)
- Design areas: every file under [docs/design/](../design/README.md) (drift check);
  [ROADMAP.md](../ROADMAP.md); `CLAUDE.md`; `.claude/skills/`
- Model: large; the hardest decision is cutting M1 into ordered slices with the
  design gates of [decision 0016](../decisions/0016-app-design-before-app-code.md)
  intact. Run on: Fable 5.2

## Goal

The repository is cheap to load into a fresh session again: nothing stale from M0 is
left in branches, issues, design files or always-loaded text, and the roadmap names
M1's slices in order.

## Acceptance checks

- [ ] `git branch --list 'slice/*'` and `git worktree list` show no merged slice
  (this slice's own apart).
- [ ] `docs/slices/` on `main` held no file before this slice (step 2 reported).
- [ ] Every open issue has a recorded outcome: closed with a reason, or kept and
  named with the M1 slice or design slice it feeds, if any.
- [ ] Every file under `docs/design/` was compared with its code area by a read-only
  subagent; each finding is fixed in the document, filed as an issue, or reported as
  rejected with the reason.
- [ ] `docs/decisions/README.md` lists every record file with the status its file
  states, and no design file contradicts an accepted record.
- [ ] `CLAUDE.md` and each skill were reread line by line; the model names in
  `CLAUDE.md` match what the session's tooling offers and carry the date checked.
- [ ] `docs/design/dependencies.md` agrees with `Cargo.toml`, the crates' manifests,
  `Cargo.lock`, the Gradle files and the CI workflow.
- [ ] `docs/ROADMAP.md` holds M0 as one line and M1 as slices the owner approved, each
  with a one-line goal, an order and a model size; the three gates of decision 0016
  are written there; what runs in parallel is stated; M2 and later stay coarse.
- [ ] `cargo xtask check --for-main` passes with this file deleted.

## Out of scope

- Starting any M1 slice. Each gets its own session through `start-slice`.
- Fixing code that a drift finding shows to be wrong: that becomes an issue.
- Settling the open design questions the issues carry (#7, #3, #2): they go to the
  slice named for them, or to the owner in the report.

## Plan

The steps of the `hygiene` skill, in its order, each reported:

1. Branches and worktrees: confirm `slice/android-skeleton` (#17) and
   `slice/spike-android-bindings` (#16) merged and clean, then remove both.
2. Slice files on `main`.
3. Issues: all 14.
4. Design drift: one read-only subagent per design file (Sonnet: medium, reading and
   summarising), which also checks the file against the decision records.
5. Decision records index and contradictions.
6. Always-loaded text: `CLAUDE.md`, the five skills, the memory directory, model names.
7. Dependencies against the manifests.
8. Roadmap: collapse M0; put the M1 cut to the owner with the question tool; write it.

Then an independent review of the diff (Fable, the largest model on the `Model` line),
`cargo xtask check --for-main`, and the pull request through `finish-slice`.

## Decisions made here

All four put to the owner with the question tool on 2026-12-08.

- **The M1 cut:** the fine cut, 30 slices, over a coarser 21. Written into
  `docs/ROADMAP.md`.
- **M1's scope:** the server sides of combining and splitting items, rotate and crop,
  add by URL, export and import, and the wtag importer stay in M3. `docs/ROADMAP.md`.
- **Issue #3:** `main` requires an up-to-date branch. Branch protection changed;
  `docs/design/tooling.md`, the `finish-slice` skill.
- **Issue #2:** Renovate, over a step of the hygiene skill (the recommendation) and
  Dependabot. Decision 0018, `docs/design/dependencies.md`; a `renovate` slice in M1,
  the 31st.

Not asked: the plan itself. The owner's task named the skill and its steps, and the
`Model` line (large) matches the model this session runs on.

## State

Steps 1 to 8 of the skill are done; their results are in the pull request. Left: the
independent review, the check, closing out.

## Next step

`finish-slice` from its step 4.
