# 0064: The agent instructions and skills are tool-neutral, in `AGENTS.md` and `.agents/skills`

- Date: 2026-12-15
- Status: Accepted

## Context

The rules every session follows lived in `CLAUDE.md`, and the skills that run tracks,
slices, detours, pivots and hygiene lived in `.claude/skills/`. Both names belong to one
agent tool, so a session in any other tool, or a future contributor using one, would not
find them. `AGENTS.md` is the name other agent tools look for.

## Decision

Owner's choice, 2026-12-15:

- The instructions live in `AGENTS.md` and the skills in `.agents/skills/`.
- `CLAUDE.md` is a symlink to `AGENTS.md`, and `.claude/skills` a symlink to
  `.agents/skills`, so Claude Code reads the same files unchanged.
- The Models section maps the sizes to each tool's models in a dated bullet per tool;
  the sizes and the rules that use them are the same for every tool.

## Consequences

- Any agent tool, or a contributor's, can work on the repository from the same rules.
- A tool that is used here gets its own bullet in the Models section. The hygiene pass
  checks the bullet of the tool it runs in, so a tool not used for a while can go stale.
- Decision records written before this one name `CLAUDE.md`; they stay as written, and
  the symlink keeps them pointing at the current rules.
- A checkout on a system without symlinks sees `CLAUDE.md` and `.claude/skills` as
  plain text files holding a path.
