---
name: pivot
description: Handle a pivot on Hoard, meaning a design decision is reversed or changed, a requirement is added or dropped, or milestones are reordered. Use as soon as the change is recognized, before writing more code.
---

# Pivot

A pivot changes what the design documents say. The order is fixed: documents first,
then a sweep of everything in flight, then code. Work through every step.

## 1. Stop and state it

Park the current slice if one is in progress (the `detour` skill describes parking).
Write the change as one sentence: "X was the decision; Y is the decision now, because
Z." Confirm that sentence with the owner.

A pivot is extra-large work (the Models section of `CLAUDE.md`). When this session runs
on a smaller model, say so with the sentence and let the owner choose between continuing
here and a session on the extra-large model.

## 2. Record it

Write a decision record for the new decision (`docs/decisions/README.md` has the rules).
Set the status of any record it replaces to `Superseded by NNNN` and update the index.

## 3. Bring the documents to the new state

- Edit every affected file under `docs/design/` so it describes the design as it is now.
  Remove the old description; the decision record carries the history.
- Edit `docs/ROADMAP.md`: add, remove, reorder or re-scope slices and milestones.
- Update `docs/design/dependencies.md` and the glossary if they are affected.
- Search the repository for the old terms and names, and resolve every hit.

Done when a search for the old decision's vocabulary finds it only in decision records.

## 4. Land the documents alone

Open a pull request, from a branch of its own cut from `main`, containing only the
documentation changes. It merges before any code that depends on the new decision is
written.

## 5. Sweep everything in flight

List every item below and give each a verdict: **keep**, **rebase**, **redo** or
**drop**, with a one-line reason.

- every branch other than `main`, and the slice files on it;
- every open pull request;
- every open GitHub issue;
- every entry in the open-questions table in `docs/design/README.md`;
- code already on `main` that implements the old decision (each becomes a slice on the
  roadmap or an issue).

Show the owner the table and act on it once they agree: rewrite the slice files of
kept and rebased slices, close or relabel issues, delete dropped branches.

Done when every listed item has a verdict that has been carried out.

## 6. Resume

Continue with the `run-track` skill, in a fresh session if this one is long.
