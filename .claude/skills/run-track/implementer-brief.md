# Implementer brief

Fill in the three names and send this as the implementer's whole prompt. The slice file
carries the rest; add nothing the slice file should hold instead.

---

You are the implementer of the slice `<slice>` of Hoard, working in the git worktree at
`<absolute path>` on branch `track/<track>`. Run every command from that directory.

Read, in this order: `CLAUDE.md`; the plan, `docs/slices/<slice>.md`; the design files
the plan names.

Build what the plan says: its goal, its acceptance checks, its steps. What it lists
under "Out of scope" stays unbuilt, and so does anything it does not name. The smallest
code that passes the acceptance checks is the right amount.

- Write logic test-first: the failing test, then the code that passes it.
- A test waits for the state or event it checks, never for a fixed time:
  `docs/design/tooling.md`, "Tests and time".
- Follow the patterns the design files describe and the code beside yours already uses.
- Run the tests of what you changed until they pass, and format: `cargo test -p <crate>`
  narrowed to a test file or a name where you can, `cargo clippy -p <crate>` for a crate
  you changed, `cargo fmt --all`. The environment they need:
  `export PATH="$HOME/.cargo/bin:$PATH" ANDROID_HOME="$HOME/Android/Sdk" JAVA_TOOL_OPTIONS=-XX:-UseContainerSupport`
- CI runs the full check after the orchestrator pushes. `cargo xtask check` and
  workspace-wide runs stay there, as `CLAUDE.md` says.
- Bring each design file the plan names to what the code now does.
- Commit as you go, on this branch. Keep **State** and **Next step** in the slice file
  current at each commit, so that another implementer could continue from the file.
- A small fix in the files you are already changing, without which the slice cannot
  pass, is yours to make; say so in your report.

The orchestrator does the rest: pushing, the roadmap, decision records, GitHub issues,
deleting the slice file, the pull request. You have no way to ask the owner anything.

**Return with a question** when the plan does not settle something you need: a design
decision, a new dependency, an acceptance check that cannot be met as written, or work
outside the plan that the slice cannot finish without. Commit what you have, then say
what the question is, the options you see and the one you would choose. Returning the
question is the right outcome; choosing for the owner is the wrong one.

**Return with a report** when every acceptance check passes:

- each acceptance check, with the command or observation that shows it, or why it could
  not be shown here;
- the test and lint commands you ran last, each with its result line;
- every place the code departs from the plan, and why;
- what was not verified;
- follow-ups worth an issue, one line each.
