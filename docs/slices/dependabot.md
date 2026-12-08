# Slice: dependabot

- Milestone: M1
- Design areas: [tooling.md](../design/tooling.md), [dependencies.md](../design/dependencies.md#tooling)
- Model: medium; the hardest decision is which pins Dependabot can follow and how its
  pull requests meet the protected `main`, which is research and configuration on an
  approved decision ([0018](../decisions/0018-dependabot-keeps-pins-current.md)). Run on: Opus 5.5

## Goal

Dependabot is configured to open grouped, scheduled version-update pull requests for the
toolchain pin, the actions pinned by commit, the crates and the Gradle build, and the
design files say which pins it follows and which it does not.

## Acceptance checks

- [ ] `.github/dependabot.yml` exists with an entry for each of `rust-toolchain`,
      `cargo`, `github-actions` and `gradle`, with the grouping and schedule the owner
      chose; it parses as YAML and uses only keys in Dependabot's options reference
      (read on the date the slice ran).
- [ ] `docs/design/tooling.md` has a section on Dependabot: what it watches, the
      schedule and grouping, how its pull requests meet branch protection, and how the
      Gradle wrapper's `distributionSha256Sum` is kept current.
- [ ] `docs/design/dependencies.md` says, for every pin it lists, whether Dependabot
      follows it; the pins in ordinary files are named as checked by hand.
- [ ] Decision 0018's open point about the wrapper checksum is answered in the design
      file (decision records are not edited after the fact; the answer goes where the
      present lives).
- [ ] Issue #5 has a comment saying what happened when this session put one question to
      a subagent on a larger model, and decision 0008 or `CLAUDE.md` says it where the
      owner agrees.
- [ ] The roadmap box for `dependabot` is ticked and issue #2 is closed by the pull
      request.
- [ ] Dependabot alerts and Dependabot security updates are on for `danielnoon/hoard`:
      `gh api repos/danielnoon/hoard/vulnerability-alerts` answers 204 and
      `security_and_analysis.dependabot_security_updates.status` is `enabled`.
- [ ] `cargo xtask check --for-main` passes.

## Out of scope

- cargo-deny's advisories check (issue #1), which stays its own slice.
- Auto-merging Dependabot's pull requests.
- Following the pins in ordinary files (cargo-deny's version in `xtask`, cargo-ndk, the
  JDK, the Android SDK packages, the Flatpak image): Dependabot cannot; the hygiene pass
  checks them.
- Seeing Dependabot's first pull requests: they appear only after this merges.

## Plan

1. Read Dependabot's current documentation and, where it is silent, dependabot-core's
   source, for each ecosystem. Done; findings under State.
2. Settle grouping, schedule, the crates' versioning and the repository settings with
   the owner. Done; see Decisions.
3. Issue #5: put one real question from this slice to a subagent on Fable (the large
   size) and have it report the model it runs on. The question: which Dependabot pull
   requests fail by construction because a pin is repeated somewhere Dependabot does not
   edit (the Android SDK packages in `ci.yml` beside `build.gradle.kts`, cargo-deny's
   version in `xtask` beside its action, the toolchain beside the Flatpak SDK's Rust),
   and what the configuration and the documents should do about each.
4. Write `.github/dependabot.yml`: `rust-toolchain`, `cargo` (`versioning-strategy:
   increase`), `github-actions` at `/`, `gradle` at `/android`; weekly on Monday; per
   ecosystem one group for minor and patch updates, majors left to their own pull
   requests; anything step 3 shows the configuration should carry.
5. Turn on Dependabot alerts, then Dependabot security updates, with `gh api`.
6. Update `tooling.md` (a Dependabot section) and `dependencies.md` (the Version updates
   row, which pins are followed and which are not); comment on issue #5 and update
   decision 0008's consequence and, if the owner agrees, `CLAUDE.md`.
7. Finish the slice: tick the roadmap, delete this file, run
   `cargo xtask check --for-main`, open the pull request closing issue #2.

## Decisions made here

Owner's answers, 2026-12-08, written into [tooling.md](../design/tooling.md) in step 6:

- Grouping: per ecosystem, minor and patch updates together, each major update in its
  own pull request.
- Schedule: weekly, on Monday.
- Crates: `versioning-strategy: increase`, so the manifests' requirements move too and
  major updates are proposed.
- Repository settings: Dependabot alerts on, Dependabot security updates on.

## State

Research done (2026-12-08):

- Committing `dependabot.yml` enables version updates; alerts and security updates are
  separate settings (both off as found).
- `rust-toolchain` handles an exact `channel = "1.x.y"`, rewriting only the version
  (added 2025-08-19). `github-actions` with `directory: /` reads `.github/workflows` and
  updates a commit pin with its `# vX.Y.Z` comment.
- `gradle` needs `directory: /android`. It reads `plugins {}` blocks (`id(...) version`),
  `platform("g:a:v")` and `"g:a:v@aar"`, and the `google()` repository. The wrapper is
  picked up with no configuration: Dependabot runs Gradle's `wrapper` task and rewrites
  `distributionUrl` and `distributionSha256Sum`, resolving the checksum from Gradle's
  published one for the new distribution (dependabot-core
  `gradle/lib/dependabot/gradle/update_checker/requirements_updater.rb` and
  `file_updater/wrapper/properties_reconciler.rb`), and regenerates `gradlew`,
  `gradlew.bat` and the jar.
- Grouping by `update-types` for cargo uses Cargo's own rule for 0.x versions: 0.8 to
  0.9 is major (`Dependabot::Cargo::Version.update_type`).
- Default cooldown is 3 days; `open-pull-requests-limit` defaults to 5 per ecosystem;
  Dependabot rebases its own pull requests when `main` moves. Its workflow runs get a
  read-only token and no Actions secrets, which CI does not need.

## Next step

Owner approves the plan; then step 3.
