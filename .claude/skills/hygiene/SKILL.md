---
name: hygiene
description: Run a hygiene pass over the Hoard repository, pruning stale branches, issues and documents and checking design files against the code. Use when a milestone's last slice has merged or the owner asks for cleanup.
---

# Hygiene

A maintenance pass that keeps the repository cheap to load into a fresh session. Do it
as a track of one slice, `hygiene-<milestone>`, so the changes are reviewed: the
session does the steps itself, with the subagents they name. Work through every step
and report the result of each.

## 1. Branches and worktrees

List every branch other than `main`, local and remote, and the worktrees. Remove those
already merged. For each unmerged one, read its slice files and report its state and
age to the owner for a keep or drop decision.

## 2. Slice files

`docs/slices/` on `main` holds no files. Any found there is a slice that merged without
closing out: move what matters into design files or issues, then delete it.

## 3. Issues

Go through every open issue. Close those that are done or overtaken, merge duplicates,
and flag any that should become slices in the next milestone.

## 4. Design drift

For each file under `docs/design/`, dispatch a read-only subagent with that one file
and the code area it describes, asking for every statement the code contradicts and
every significant behaviour the file omits. Fix the document, or file an issue when the
code is what is wrong.

Done when every design file has been compared.

## 5. Decision records

Check that the index in `docs/decisions/README.md` lists every record with its correct
status, and that no design file contradicts an accepted record.

## 6. Always-loaded text

Reread `CLAUDE.md` line by line. Delete any line that no longer changes what a session
does, restates something the repository shows on inspection, or has gone stale. Do the
same for each skill under `.claude/skills/`. Then consolidate the memory directory.

Check the model names in the Models section of `CLAUDE.md` against the models the
session's tooling offers, asking the owner when that is unclear, and update the names
and their date.

## 7. Dependencies

Compare `docs/design/dependencies.md` against the manifests. Record additions, remove
what is gone, and note anything that has since been abandoned upstream. Check the pins
Dependabot does not follow, which that file's Tooling section lists, against their
upstream versions, and bring its "Version seen" columns up to what the Dependabot pull
requests merged since the last pass have moved.

Run `cargo deny --all-features check advisories` and deal with each finding: update or
replace the crate, or add an ignore with its reason and date to `deny.toml`. It reports
what Dependabot's alerts do not: unmaintained, unsound and yanked crates. Read the
duplicate versions the `deny` step warns about, and remove those that one update would
resolve.

## 8. Roadmap

Collapse the finished milestone to a single line. With the owner, cut the next milestone
into slices, each with a one-line goal, the slices it waits for, a proposed size for its
implementer and the open issues it takes. Group the slices into tracks of four at most,
in an order that satisfies what each waits for, and give each track the tracks that
must have merged before it starts. Write down any gate a decision record puts on the
order. Leave later milestones coarse. A milestone the roadmap already has cut (M2 was,
by decision 0047) is checked against what the finished milestone built instead: its
slice lines and tracks are corrected, and the finished milestone's slices and tracks are
taken off its "after" lists and "Starts after" column.

## Report

Tell the owner what was removed, what was fixed, what drift was found, and what needs
their decision.
