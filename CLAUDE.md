# Hoard

A self-hosted collection manager: Rust server, shared Rust core, GNOME and Android
clients. One monorepo, MIT/Apache-2.0.

## Where truth lives

The repository is the only source of truth. A session is disposable: anything a later
session needs is written into one of these before the session ends.

| For | Read |
|---|---|
| What to work on next | `docs/ROADMAP.md` |
| The intended design of an area, before touching it | `docs/design/README.md`, then only that area's file |
| Why a design is the way it is | `docs/decisions/` |
| The slice in progress on this branch | `docs/slices/<slug>.md` |
| Domain vocabulary | The glossary in `docs/design/overview.md`; use its words in code, API and UI |

Design documents describe the present. History goes in decision records. The backlog is
GitHub issues.

## Slices

All work happens in a **slice**: one branch (`slice/<slug>`), one worktree, one session,
one pull request, small enough to fit one context comfortably.

- Beginning work on anything: use the `start-slice` skill.
- Work is complete and ready to merge: use the `finish-slice` skill.
- Something unplanned comes up mid-slice: use the `detour` skill.
- A decision or the direction changes: use the `pivot` skill, before writing more code.
- A milestone's last slice merged, or the owner asks for cleanup: use the `hygiene` skill.

A new slice gets a fresh session. When a session outgrows its slice or has been
compacted more than once, write the current state and next step into the slice file and
hand off to a fresh session.

Design discussion happens in its own session and ends in a document, not in code.

## Done means evidence

- `cargo xtask check` runs everything CI runs. Run it before claiming anything works and
  put its output in the pull request.
- State plainly what was not verified. GUI behaviour on a phone or desktop usually needs
  the owner's eyes; say so.
- Documentation changes in the same pull request as the behaviour it describes.

## Subagents

Use a subagent for wide read-only exploration, for research, and for an independent
review of a diff (give it the diff and the slice file, never your conclusion). Do small
lookups and context-dependent work yourself. Size each one by the Models section below.
A finding a later session will need is written into a document with its date.

## Models

Size the model to the **hardest decision** in the work. Length and volume do not count.

| Size | For |
|---|---|
| Extra large | Design sessions; pivots |
| Large | Slices whose difficulty is judgement or subtle correctness (data model, parser, auth, protocols, concurrency) |
| Medium | Implementation that follows an approved plan and established patterns; research and summarising documentation |
| Small | Mechanical work: renames, regenerating files, pruning; file search and exploration |

As of 2026-12-08 the models are, smallest first: Haiku, Sonnet, Opus, Fable. Extra
large is Fable. Large is Opus. Medium is Opus for a slice's session and Sonnet for a
subagent. Small is Haiku.

- **Slices:** the slice file's `Model` line names a size and the hardest decision that
  sets it, starting from the size the roadmap proposes. The owner approves it with the
  plan and chooses the model for the session that implements the slice. Each session
  that works on the slice adds the model it ran on to that line.
- **Subagents:** size each by the table, through the subagent tool's model option.
- **Reviews:** the independent review of a large or extra-large slice, or of a pivot's
  pull request, runs on the extra-large model; of a medium or small slice, on the large
  model. The slice's size sets it, whatever models its sessions ran on.
- **Harder than sized for:** after two failed attempts at the same problem, put that one
  question, with the context it needs, to a subagent on a larger model and continue with
  its answer. When the answer is a design decision, it goes to the owner as the
  recommended option, and the `pivot` skill applies if it changes a design file. When no
  larger model can be reached, or the session is already on the largest, record the
  state in the slice file and ask the owner how to proceed.

## Working with the owner

- Put decisions to the owner with the question tool, recommended option first.
- Every significant new dependency is asked about individually, with alternatives and
  freshly checked versions. Licence rules and the record of choices:
  `docs/design/dependencies.md`.
- The host is Bazzite, an immutable system. Build tooling runs in a container or the
  Flatpak SDK; nothing is installed on the host.
- wtag is prior art for lessons only (`docs/wtag-learnings.md`). Carry over no code,
  schema or structure from it.

## Overrides for installed skills

Planning and brainstorming skills that want to save a spec or plan file write it into
the slice file instead. Slice files are deleted when the slice merges; git history keeps
them.
