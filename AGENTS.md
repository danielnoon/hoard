# Hoard

A self-hosted collection manager: Rust server, shared Rust core, GNOME and Android
clients, and a Windows client that is designed and not yet built. One monorepo,
MIT/Apache-2.0.

## Where truth lives

The repository is the only source of truth. A session is disposable: anything a later
session needs is written into one of these before the session ends.

| For | Read |
|---|---|
| What to work on next | `docs/ROADMAP.md` |
| The intended design of an area, before touching it | `docs/design/README.md`, then only that area's file |
| Why a design is the way it is | `docs/decisions/` |
| The slice in progress on this track's branch | `docs/slices/<slug>.md` |
| Domain vocabulary | The glossary in `docs/design/overview.md`; use its words in code, API and UI |

Design documents describe the present. History goes in decision records. The backlog is
GitHub issues, each filed with its `area:` label.

## Tracks and slices

All work happens in a **slice**: one plan, one implementation, one review, small enough
to fit one context comfortably. Slices run in **tracks**: one branch (`track/<slug>`),
one worktree, one session and one pull request, holding the slices the roadmap groups
under it, four at most, in order.

The track's session is its **orchestrator**. It plans each slice with the owner, hands
the slice to an **implementer** subagent that writes its code and tests, checks and
reviews what comes back, and opens the track's pull request. A design slice, a pivot
and a hygiene pass have no implementer: the session does that work itself.

A slice builds the smallest thing that makes its roadmap line true. Extras the plan
does not name become GitHub issues; what the review finds in the slice's own code is
fixed before the slice closes.

- Beginning or resuming a track: use the `run-track` skill. It uses `start-slice` to
  plan each slice and `finish-slice` to check and close each one.
- Something unplanned comes up mid-track: use the `detour` skill.
- A decision or the direction changes: use the `pivot` skill, before writing more code.
- A pull request of yours merged, a track's or any other: clean up after it, by step 5
  of the `run-track` skill. Its build output is gone from the disk before the session
  is done.
- A milestone's last slice merged, or the owner asks for cleanup: use the `hygiene` skill.

A new track gets a fresh session. When an orchestrator has been compacted more than
once, it hands off to a fresh session: the slice files, the roadmap's ticks and the
commits on the track's branch hold the state.

Design discussion happens in its own session and ends in a document, not in code.

## Done means evidence

- **The full check runs in CI, never on this machine.** `cargo xtask check` and any
  workspace-wide build, lint or test run belong to the track's pull request, which is
  open as a draft from the track's first push: several sessions building at once have
  brought the owner's machine down. Push, then read the run on your head commit before
  claiming anything works.
- Locally, run what is aimed at the code you are changing: a named test, a test file,
  one crate's tests or lints, a formatter, a generator, the build of an app you need to
  see. Windows code is checked by CI's `windows` job: push, and read its run. The Windows
  virtual machine is for iterating before a push and is never evidence
  (`docs/design/tooling.md`, "The Windows virtual machine").
- A test waits for the state or event it checks, never for a fixed time. What to use in
  a sleep's place: `docs/design/tooling.md`, "Tests and time".
- State plainly what was not verified. GUI behaviour on a phone or desktop usually needs
  the owner's eyes; say so.
- Documentation changes in the same pull request as the behaviour it describes.

## Subagents

Use a subagent to implement a slice from its slice file, for wide read-only exploration,
for research, and for an independent review of a diff (give it the diff and the slice
file, never your conclusion). Do small lookups and context-dependent work yourself. Size
each one by the Models section below. A subagent's report says where to look; check what
it claims before repeating it. A finding a later session will need is written into a
document with its date.

## Models

Size the model to the **hardest decision** in the work. Length and volume do not count.

| Size | For |
|---|---|
| Extra large | Design sessions; pivots |
| Large | Planning and judging a track's slices; implementing a slice whose code is subtle even from a complete plan (concurrency, protocol state, security checks) |
| Medium | Implementation that follows an approved plan and established patterns; research and summarising documentation |
| Small | Mechanical work: renames, regenerating files, pruning; file search and exploration |

Map each size to the models your session's tooling offers:

- **Claude** (as of 2026-12-25, smallest first: Haiku, Sonnet, Opus, Fable): Small is
  Haiku, Medium is Sonnet, Large is Opus, Extra large is Fable.
- **Antigravity subagents** (as of 2026-12-14): Small is `flash_lite`, Medium is
  `flash`, Large and Extra large are `pro` (or `inherit` when the session runs on a
  matching model).

- **Orchestrator:** a track's session runs on the large model. A track of design
  slices, and a pivot, run on the extra-large model.
- **Implementer:** medium, unless the roadmap marks the slice large. The slice file's
  `Model` line names the size and the decision that sets it, and the owner approves it
  with the plan.
- **Reviewer:** one size above the implementer: the large model for a medium slice, the
  extra-large model for a large one. A design slice and a pivot's pull request are
  reviewed on the extra-large model, a hygiene pass on the large model.
- **Other subagents:** size each by the table, through the subagent tool's model option.
- **Harder than sized for:** an implementer returns the one question it cannot get
  past; the orchestrator, a size above it, answers, and the implementer continues on
  its own model with the answer. When the orchestrator's answer has failed twice at the
  same problem, put that one question, with the context it needs, to a subagent on a
  larger model and continue with its answer. When the answer is a design
  decision, it goes to the owner as the recommended option, and the `pivot` skill
  applies if it changes a design file. When no larger model can be reached, or the
  session is already on the largest, record the state in the slice file and ask the
  owner how to proceed.

## Working with the owner

- Put decisions to the owner with the question tool, recommended option first.
- Merging a pull request is the owner's. The one exception is the scheduled task that
  merges Dependabot's routine groups: `docs/design/tooling.md`, "The scheduled merge".
- Every significant new dependency is asked about individually, with alternatives and
  freshly checked versions. Licence rules and the record of choices:
  `docs/design/dependencies.md`.
- The host is Bazzite, an immutable system. Build tooling runs in a container or the
  Flatpak SDK; nothing is installed on the host.
- wtag is prior art for lessons only (`docs/wtag-learnings.md`). Carry over no code,
  schema or structure from it.

## Overrides for installed skills

Planning and brainstorming skills that want to save a spec or plan file write it into
the slice file instead. Slice files are deleted when the slice is closed; git history
keeps them.
